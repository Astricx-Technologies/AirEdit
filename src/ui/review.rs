use super::*;
use crate::merge::Choice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Banner {
    Changed { merge: bool },
    Missing,
    Conflicts(usize, usize),
    Ready,
    CopyOnly,
    Stale,
    Incomplete,
}

impl Banner {
    pub fn choices(self) -> &'static [Choice] {
        use Choice::*;
        match self {
            Self::Changed { merge: true } => &[SaveCopy, Compare, Review],
            Self::Changed { merge: false } => &[SaveCopy, Compare],
            Self::Missing => &[SaveCopy],
            Self::Conflicts(_, 1) => &[Current, Original, Disk, Both],
            Self::Conflicts(_, _) => &[Previous, Next, Current, Original, Disk, Both],
            Self::Ready => &[SaveCopy, Apply],
            Self::Stale => &[SaveCopy, Retry, Restart],
            Self::Incomplete | Self::CopyOnly => &[SaveCopy],
        }
    }

    fn title(self, compact: bool) -> String {
        match self {
            Self::Changed { .. } => "File changed on disk".into(),
            Self::Missing => "File removed on disk".into(),
            Self::Conflicts(at, count) if compact => format!("{at}/{count}"),
            Self::Conflicts(at, count) => format!("Conflict {at} of {count}"),
            Self::Stale if compact => "Could not apply  ·  Edits kept".into(),
            Self::Stale => {
                "Could not apply   ·   Start a new review or save a separate copy".into()
            }
            Self::CopyOnly if compact => "Save the review as a copy".into(),
            Self::CopyOnly => {
                "Original tab unavailable for changes   ·   Save the review as a copy".into()
            }
            Self::Ready if compact => "Merge ready".into(),
            Self::Ready => "Merge ready   ·   Applying updates the open tab only".into(),
            Self::Incomplete if compact => "Check conflict markers".into(),
            Self::Incomplete => {
                "Incomplete review   ·   Check conflict markers or undo the last edit".into()
            }
        }
    }
}

impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Previous => "Previous conflict",
            Self::Next => "Next conflict",
            Self::Current => "Keep current",
            Self::Original => "Use original",
            Self::Disk => "Use disk",
            Self::Both => "Keep both",
            Self::Review => "Review changes",
            Self::Retry => "Retry",
            Self::Restart => "New Review",
            Self::Apply => "Apply to tab",
            Self::Compare => "Compare",
            Self::SaveCopy => "Save As…",
        }
    }
    pub fn icon(self) -> Control {
        match self {
            Self::Previous => Control::Up,
            Self::Next => Control::Down,
            Self::Current => Control::Document,
            Self::Original => Control::History,
            Self::Disk | Self::SaveCopy => Control::Save,
            Self::Both => Control::Plus,
            Self::Review | Self::Compare | Self::Restart => Control::Compare,
            Self::Retry => Control::History,
            Self::Apply => Control::Check,
        }
    }
    fn width(self) -> i32 {
        match self {
            Self::Previous | Self::Next => 26,
            Self::Current => 114,
            Self::Original => 110,
            Self::Disk => 92,
            Self::Both => 101,
            Self::Review => 134,
            Self::Retry => 87,
            Self::Restart => 122,
            Self::Apply => 114,
            Self::Compare => 94,
            Self::SaveCopy => 95,
        }
    }
}

pub(super) struct Bar {
    id: Rc<Cell<u64>>,
    mode: Option<Banner>,
    panel: Frame,
    heading: Frame,
    controls: Vec<(Choice, Button)>,
}

impl Bar {
    pub fn new(colors: &Colors, sender: Sender<Message>) -> Self {
        use Choice::*;
        let mut panel = panel(colors, true, false);
        panel.hide();
        let mut heading = label("");
        heading.set_label_font(Font::HelveticaBold);
        heading.hide();
        let id = Rc::new(Cell::new(0));
        let controls = [
            Previous, Next, Current, Original, Disk, Both, SaveCopy, Compare, Review, Apply, Retry,
            Restart,
        ]
        .into_iter()
        .map(|choice| {
            let label = choice.label();
            let icon_only = matches!(choice, Previous | Next);
            let look = match choice {
                Previous | Next => ButtonLook::Quiet,
                Review | Apply | Restart => ButtonLook::Primary,
                _ => ButtonLook::Outline,
            };
            let mut button = appearance::button(
                if icon_only { "" } else { label },
                Some(choice.icon()),
                look,
                colors,
            );
            button.hide();
            let tip = match choice {
                Both => "Keep current text followed by the disk version",
                Restart => {
                    "Review the latest edits and disk file in a new tab. Keep this draft open."
                }
                Retry => "Try applying this draft again if the original and disk still match.",
                Apply => "Update the open tab. The file on disk stays unchanged until Save.",
                Original => "Restore this section to its original content",
                _ => label,
            };
            name_icon_button(&mut button, label, tip);
            let source = id.clone();
            button.set_callback(move |_| sender.send(Message::Resolve(source.get(), choice)));
            (choice, button)
        })
        .collect();
        Self {
            id,
            mode: None,
            panel,
            heading,
            controls,
        }
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32, visible: bool, p: Palette) -> i32 {
        let mode = self.mode.filter(|_| visible);
        set_visible(&mut self.panel, mode.is_some());
        set_visible(&mut self.heading, mode.is_some());
        // Only the four resolution actions have useful shorter names.
        // Shrinking every control also cropped Save As… and Compare.
        let compact = w < 610 && matches!(mode, Some(Banner::Conflicts(..)));
        let mut right = x + w - 10;
        for (choice, button) in self.controls.iter_mut().rev() {
            let shown = mode.is_some_and(|m| m.choices().contains(choice));
            set_visible(button, shown);
            if !shown {
                continue;
            }
            let label = match (*choice, compact) {
                (Choice::Current, true) => "Current",
                (Choice::Original, true) => "Original",
                (Choice::Disk, true) => "Disk",
                (Choice::Both, true) => "Both",
                _ => choice.label(),
            };
            if button.label() != label {
                button.set_label(label);
            }
            let w = if choice.width() == 26 {
                26
            } else {
                d::set_font(Font::Helvetica, 13);
                let preferred = choice.width() - if compact { 21 } else { 0 };
                preferred.max(d::width(label).ceil() as i32 + 38)
            };
            right -= w;
            button.resize(right, y + 6, w, 26);
            right -= 5;
        }
        let Some(mode) = mode else { return 0 };
        self.panel.resize(x, y, w, 38);
        self.heading.set_label_color(p.ink);
        self.heading.resize(x + 11, y, (right - x - 16).max(1), 37);
        let title = self.title(mode);
        if self.heading.label() != title {
            self.heading.set_label(&title);
        }
        38
    }

    fn title(&self, mode: Banner) -> String {
        d::set_font(self.heading.label_font(), self.heading.label_size());
        let title = mode.title(false);
        if d::width(&title).ceil() as i32 + 6 <= self.heading.w() {
            title
        } else {
            mode.title(true)
        }
    }
}

impl Ui {
    pub fn review_banner(&mut self, id: u64, mode: Option<Banner>) {
        self.review_bar.id.set(id);
        if self.review_bar.mode == mode {
            return;
        }
        if let (Some(Banner::Conflicts(_, old)), Some(Banner::Conflicts(_, new))) =
            (self.review_bar.mode, mode)
            && old == new
        {
            self.review_bar.mode = mode;
            if let Some(banner) = mode {
                let title = self.review_bar.title(banner);
                self.review_bar.heading.set_label(&title);
            }
            return;
        }
        self.review_bar.mode = mode;
        self.layout();
        self.window.redraw();
    }
    pub fn review_mode(&self) -> Option<Banner> {
        self.review_bar.mode
    }

    pub(crate) fn qa_review_labels(&self) -> Result<(), String> {
        let bar = &self.review_bar;
        if !bar.panel.visible() || !(596..610).contains(&bar.panel.w()) {
            return Err(format!(
                "Expected review alongside Files, got {} pt",
                bar.panel.w()
            ));
        }
        d::set_font(bar.heading.label_font(), bar.heading.label_size());
        if d::width(&bar.heading.label()) > f64::from(bar.heading.w()) {
            return Err(format!("Cropped review heading {}", bar.heading.label()));
        }
        let mut next = bar.heading.x() + bar.heading.w();
        d::set_font(Font::Helvetica, 13);
        let mut widths = vec![];
        for (choice, button) in &bar.controls {
            if !button.visible() {
                continue;
            }
            if button.x() < next
                || button.x() + button.w() > bar.panel.x() + bar.panel.w()
                || (!matches!(choice, Choice::Previous | Choice::Next)
                    && d::width(&button.label()).ceil() as i32 + 38 > button.w())
            {
                return Err(format!("Cropped review action {}", button.label()));
            }
            next = button.x() + button.w();
            widths.push(button.w());
        }
        eprintln!(
            "PASS compact review title and actions fit {:?} {:?}",
            bar.heading.label(),
            widths
        );
        Ok(())
    }

    pub(crate) fn qa_resolve(&mut self, choice: Choice) -> bool {
        // A background AppKit test hides the top-level window. Still require
        // the control to be shown and dispatch a real click to the content view.
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        let hidden_window =
            crate::editor::visual_qa::native::background() && !self.window.visible();
        #[cfg(not(all(target_os = "macos", feature = "desktop-qa")))]
        let hidden_window = false;
        if let Some((_, button)) = self.review_bar.controls.iter_mut().find(|(item, button)| {
            *item == choice
                && button.active_r()
                && (button.visible_r() || (hidden_window && button.visible()))
        }) {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            {
                let point = (
                    button.x() + button.width() / 2,
                    button.y() + button.height() / 2,
                );
                return crate::editor::visual_qa::native::click(&self.window, point)
                    .inspect_err(|err| eprintln!("Click failed {err}"))
                    .is_ok();
            }
            #[cfg(not(all(target_os = "macos", feature = "desktop-qa")))]
            {
                button.do_callback();
                return true;
            }
        }
        false
    }
}
