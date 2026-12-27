//! Keep the Cocoa marked string local to its pane. A conversion can produce
//! many temporary spellings. Only insertText should reach the document,
//! undo buffer, syntax parser, checkpoints and other edit observers.
use super::*;
use crate::buffer::Buffer;

// Cocoa has a single active text input client per UI thread. Keeping the
// pending candidate here lets buffer swaps clear it even when focus stays
// on the same editor widget (e.g. changing tabs).
thread_local! {
    static INPUT: RefCell<Option<Marked>> = const { RefCell::new(None) };
}

struct Marked {
    pane: usize,
    attachment: usize,
    anchor: Anchor,
    text: String,
}

#[derive(PartialEq, Eq)]
enum Anchor {
    // A partial multi-cursor commit is queued and can legitimately move
    // the primary caret before the next candidate arrives.
    Multiple,
    Single(i32, Option<(i32, i32)>),
}

fn anchor(widget: &TextEditor, multiple: bool) -> Anchor {
    if multiple {
        Anchor::Multiple
    } else {
        Anchor::Single(
            widget.insert_position(),
            widget.buffer().and_then(|b| b.selection_position()),
        )
    }
}

impl Marked {
    fn accepts(&self, pane: usize, buffer: usize, anchor: Anchor, replaced: usize) -> bool {
        self.pane == pane
            && self.attachment == buffer
            && self.anchor == anchor
            && self.text.len() == replaced
    }
}

fn belongs(mark: &Marked, widget: &TextEditor) -> bool {
    mark.pane == widget.as_widget_ptr() as usize && mark.attachment == Buffer::attachment(widget)
}

pub(crate) fn cancel(widget: &TextEditor) -> bool {
    let removed = INPUT.with_borrow_mut(|active| active.take_if(|mark| belongs(mark, widget)));
    if removed.is_some() {
        app::compose_reset();
        return true;
    }
    false
}

// FLTK combines insertText followed by setMarkedText into one event.
// The length only covers the new candidate at the end of the UTF-8 string.
fn split_event(text: &str, marked: usize) -> Option<(&str, &str)> {
    text.split_at_checked(text.len().checked_sub(marked)?)
}

pub(crate) fn handle(
    widget: &mut TextEditor,
    event: Event,
    multiple: Option<Sender<Message>>,
) -> bool {
    handle_guarded(widget, event, multiple, |_| false)
}

pub(super) fn handle_guarded(
    widget: &mut TextEditor,
    event: Event,
    multiple: Option<Sender<Message>>,
    review: impl FnOnce(&TextEditor) -> bool,
) -> bool {
    if matches!(
        event,
        Event::Unfocus | Event::Hide | Event::Push | Event::Paste
    ) {
        if cancel(widget) {
            widget.redraw();
        }
        return false;
    }
    if event != Event::KeyDown || !widget.has_buffer() {
        return false;
    }
    // Only Cocoa has this compose driver. Ordinary keys have two zero
    // counts and still take the normal toolkit path.
    let Some(previous) = app::compose() else {
        return false;
    };
    let marked = app::compose_state();
    let old = INPUT.take();
    if previous == 0 && marked == 0 {
        if old.is_some() {
            widget.redraw();
        }
        return false;
    }
    widget.redraw();
    if previous > 0
        && old.as_ref().is_none_or(|old| {
            !old.accepts(
                widget.as_widget_ptr() as usize,
                Buffer::attachment(widget),
                anchor(widget, multiple.is_some()),
                previous as usize,
            )
        })
    {
        // No provisional bytes were inserted at the new caret.
        app::compose_reset();
        return true;
    }
    // Cocoa leaves e_text pointing to the previous candidate for an
    // empty cancellation event. Only e_length is authoritative.
    if app::event_length() == 0 {
        return true;
    }
    let text = app::event_text();
    let Some((commit, candidate)) = split_event(&text, marked as usize) else {
        app::compose_reset();
        return true;
    };
    if !commit.is_empty() {
        if let Some(sender) = multiple {
            sender.send(Message::MultiEdit(
                Buffer::attachment(widget),
                crate::multicursor::Edit::Insert(commit.into(), 0),
            ));
        } else if review(widget) {
            // Only a commit can replace folded text. Marked text and
            // cancellation leave the selection and projection untouched.
            app::compose_reset();
            return true;
        } else {
            Buffer::commit_input(widget, commit);
        }
    }
    if !candidate.is_empty() {
        INPUT.set(Some(Marked {
            pane: widget.as_widget_ptr() as usize,
            attachment: Buffer::attachment(widget),
            anchor: anchor(widget, multiple.is_some()),
            text: candidate.into(),
        }));
        widget.show_insert_position();
    }
    true
}

pub(crate) fn draw(widget: &TextEditor, p: Palette, text_top: i32) {
    INPUT.with_borrow(|state| {
        let Some(mark) = state.as_ref() else {
            return;
        };
        if app::compose_state() == 0 || !widget.has_focus() || !belongs(mark, widget) {
            return;
        }
        let (x, y) = widget.position_to_xy(widget.insert_position());
        let y = y + text_top;
        let left = widget.x() + widget.linenumber_width();
        let right = widget.x() + widget.w() - 12;
        if x < left || right <= left || y < widget.y() || y >= widget.y() + widget.h() {
            return;
        }
        d::set_font(widget.text_font(), widget.text_size());
        let height = d::height();
        let width = d::width(&mark.text).ceil() as i32 + 4;
        let start = x.min(right - width);
        d::push_clip(left, widget.y(), right - left, widget.h());
        d::set_draw_color(p.paper);
        d::draw_rectf(start, y, width, height);
        d::set_draw_color(p.focus);
        d::draw_rectf(start, y, width, height - 1);
        d::set_draw_color(p.ink);
        d::draw_text(&mark.text, start + 2, y + height - d::descent());
        d::set_draw_color(p.accent);
        d::draw_rectf(start, y + height - 1, width, 1);
        d::pop_clip();
    });
}

#[test]
fn a_pending_conversion_cannot_overwrite_a_new_selection_at_the_same_caret() {
    let original = || Anchor::Single(8, Some((2, 8)));
    let previous = Marked {
        pane: 1,
        attachment: 5,
        anchor: original(),
        text: "京都".into(),
    };
    assert!(previous.accepts(1, 5, original(), 6));
    assert!(!previous.accepts(1, 5, Anchor::Single(8, Some((3, 8))), 6));
    assert!(!previous.accepts(1, 5, Anchor::Single(8, None), 6));
    assert!(!previous.accepts(1, 5, Anchor::Multiple, 6));
    assert!(!previous.accepts(2, 5, original(), 6));
    assert!(!previous.accepts(1, 6, original(), 6));
    assert!(!previous.accepts(1, 5, original(), 2));
}

#[test]
fn split_committed_text_from_following_mark() {
    assert_eq!(split_event("한ㄱ", "ㄱ".len()), Some(("한", "ㄱ")));
    assert_eq!(split_event("東きょ", "きょ".len()), Some(("東", "きょ")));
    assert_eq!(split_event("क्ष", 0), Some(("क्ष", "")));
    assert_eq!(split_event("に", 1), None);
    assert_eq!(split_event("", 1), None);
}
