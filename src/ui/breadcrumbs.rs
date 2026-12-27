//! One lightweight path strip. Layout and hit testing use the same bounds.
//! The file system targets never come from parsing the displayed text.
use super::*;
use std::path::{Path, PathBuf};

const SEP: &str = "  /  ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Path,
    Ancestor(usize), // zero is the file
}

struct Part {
    target: Target,
    label: String,
    x: i32,
    width: i32,
}

fn layout(path: &Path, depth: usize, available: i32, measure: impl Fn(&str) -> f64) -> Vec<Part> {
    if available < 1 {
        return vec![];
    }
    let width = |text: &str| measure(text).ceil() as i32;
    let gap = width(SEP);
    let more = width("…") + gap;
    let filename = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let room = if depth > 0 && available >= more + 90 {
        available - more
    } else {
        available
    };
    let label = compact_name(&filename, f64::from((room - 2).max(1)), &measure);
    let mut used = width(&label) + 2;
    let mut parts = vec![Part {
        target: Target::Ancestor(0),
        width: used,
        label,
        x: 0,
    }];
    // Preserve complete, nearest folders. Reserve space for the path picker
    // whenever there are additional parents beyond the one being fitted.
    for (i, name) in path.iter().rev().skip(1).take(depth).enumerate() {
        let name = name.to_string_lossy();
        let w = width(&name);
        let reserve = if i + 1 < depth { more } else { 0 };
        if used + w + gap + reserve > available {
            if used + more <= available {
                parts.push(Part {
                    target: Target::Path,
                    width: more - gap,
                    label: "…".into(),
                    x: 0,
                });
            }
            break;
        }
        used += w + gap;
        parts.push(Part {
            target: Target::Ancestor(i + 1),
            width: w,
            label: name.into_owned(),
            x: 0,
        });
    }
    parts.reverse();
    let mut x = 0;
    for part in &mut parts {
        part.x = x;
        x += part.width + gap;
    }
    parts
}

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    depth: usize,
    width: i32,
    parts: Vec<Part>,
    hover: Option<Target>,
    pressed: Option<Target>,
}

impl State {
    fn hit(&self, x: i32) -> Option<Target> {
        self.parts
            .iter()
            .find(|p| (p.x - 3..p.x + p.width + 3).contains(&x))
            .map(|p| p.target)
    }

    fn action(&self, target: Target, context: bool) -> Option<Message> {
        let (x, y) = (app::event_x_root(), app::event_y_root());
        let Target::Ancestor(up) = target else {
            return Some(Message::Do(Action::BrowsePath));
        };
        let path = self.path.as_deref()?.ancestors().nth(up)?.to_owned();
        Some(if up == 0 {
            Message::FileMenu(path, x, y)
        } else if context {
            Message::FolderMenu(path, x, y)
        } else {
            Message::BrowseFolder(path)
        })
    }
}

pub(super) struct Bar {
    pub(super) field: Frame,
    state: Rc<RefCell<State>>,
}

impl Bar {
    pub(super) fn new(sender: Sender<Message>, colors: &Colors) -> Self {
        let mut field = label("");
        field.super_draw(false);
        let state = Rc::new(RefCell::new(State::default()));
        let display = state.clone();
        let colors = colors.clone();
        field.draw(move |w| {
            let mut bar = display.borrow_mut();
            let (x, y, width, h) = (w.x(), w.y(), w.w(), w.h());
            if width <= 0 {
                return;
            }
            let p = colors.get();
            d::set_draw_color(p.paper);
            d::draw_rectf(x, y, width, h);
            d::set_font(w.label_font(), w.label_size());
            if bar.width != width {
                bar.parts = bar
                    .path
                    .as_deref()
                    .map_or_else(Vec::new, |path| layout(path, bar.depth, width, d::width));
                bar.width = width;
                bar.hover = None;
                bar.pressed = None;
            }
            d::push_clip(x, y, width, h);
            for (i, part) in bar.parts.iter().enumerate() {
                let left = x + part.x;
                if i > 0 {
                    let start = x + bar.parts[i - 1].x + bar.parts[i - 1].width;
                    d::set_draw_color(p.muted);
                    d::draw_text2(SEP, start, y, left - start, h, w.align());
                }
                let hover = bar.hover == Some(part.target)
                    && app::belowmouse::<Frame>()
                        .is_some_and(|b| b.as_widget_ptr() == w.as_widget_ptr());
                if hover {
                    d::set_draw_color(p.focus);
                    appearance::fill_rounded(left - 3, y + 3, part.width + 6, h - 6, 5);
                }
                d::set_draw_color(if hover || part.target == Target::Ancestor(0) {
                    p.ink
                } else {
                    p.muted
                });
                d::draw_text2(&part.label, left, y, part.width + 2, h, w.align());
            }
            d::pop_clip();
        });
        let input = state.clone();
        field.handle(move |w, event| {
            #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
            if matches!(event, Event::Drag | Event::Released) {
                crate::editor::visual_qa::native::use_test_point();
            }
            let mut bar = input.borrow_mut();
            let hit = if bar.width == w.w() && app::event_inside_widget(w) {
                bar.hit(app::event_x() - w.x())
            } else {
                None
            };
            match event {
                Event::Enter | Event::Move | Event::Drag | Event::Leave | Event::Hide => {
                    let next = if matches!(event, Event::Leave | Event::Hide) {
                        None
                    } else {
                        hit
                    };
                    if event == Event::Hide {
                        bar.pressed = None;
                    }
                    if bar.hover != next {
                        bar.hover = next;
                        w.redraw();
                    }
                    true
                }
                Event::Push => {
                    bar.pressed = None;
                    let Some(target) = hit else { return false };
                    if popup::is_context(event) {
                        if let Some(message) = bar.action(target, true) {
                            sender.send(message);
                        }
                    } else if app::event_mouse_button() == app::MouseButton::Left {
                        bar.pressed = Some(target);
                    } else {
                        return false;
                    }
                    true
                }
                Event::Released => {
                    if let Some(target) = bar.pressed.take()
                        && Some(target) == hit
                        && app::event_is_click()
                        && let Some(message) = bar.action(target, false)
                    {
                        sender.send(message);
                    }
                    bar.hover = None;
                    w.redraw();
                    true
                }
                _ => false,
            }
        });
        Self { field, state }
    }

    pub(super) fn set(&mut self, path: Option<PathBuf>, root: Option<&Path>, profile: Profile) {
        let depth = path
            .as_deref()
            .zip(root)
            .and_then(|(p, r)| p.strip_prefix(r).ok())
            .map_or(0, |rel| rel.iter().count().saturating_sub(1));
        {
            let mut bar = self.state.borrow_mut();
            if bar.path == path && bar.depth == depth {
                return;
            }
            *bar = State {
                path,
                depth,
                ..State::default()
            };
        }
        self.update_hint(profile);
        self.field.redraw();
    }

    pub(super) fn update_hint(&mut self, profile: Profile) {
        let bar = self.state.borrow();
        let mut text = bar
            .path
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if bar.depth > 0 {
            text.push('\n');
            text.push_str(&Action::BrowsePath.tooltip("Browse Current Path", profile));
        }
        self.field.set_tooltip(&text);
    }

    #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
    pub(super) fn point(&self, name: &str) -> Option<(i32, i32)> {
        let field = &self.field;
        let bar = self.state.borrow();
        let part = bar.parts.iter().find(|part| part.label == name)?;
        Some((
            field.x() + part.x + part.width / 2,
            field.y() + field.h() / 2,
        ))
    }

    pub(super) fn has_path(&self) -> bool {
        self.state.borrow().path.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_paths_keep_whole_names_and_exact_parent_targets() {
        let path = Path::new("project/src/long module/日本語/src/api.rs");
        let measure = |s: &str| 7.0 * s.chars().count() as f64;
        let parts = layout(path, 4, 160, measure);
        assert_eq!(
            parts.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
            ["…", "src", "api.rs"]
        );
        let bar = State {
            parts,
            ..State::default()
        };
        assert_eq!(bar.hit(0), Some(Target::Path));
        assert_eq!(bar.hit(24), None);
        assert_eq!(bar.hit(45), Some(Target::Ancestor(1)));
        assert_eq!(bar.hit(111), Some(Target::Ancestor(0)));
        assert_eq!(bar.hit(158), None);
        let full = layout(path, 4, 600, measure);
        assert_eq!(full[0].target, Target::Ancestor(4));
        assert_eq!(full[0].label, "src");
        assert_eq!(full[2].label, "日本語");
        assert_eq!(full[3].target, Target::Ancestor(1));
        assert_eq!(layout(path, 0, 600, measure).len(), 1);
        assert!(layout(path, 4, 0, measure).is_empty());
    }
}
