//! Window-local history. Never poll the system clipboard or serialize entries.
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

pub const MAX_BYTES: usize = 64 * 1024;
const LIMIT: usize = 20;

#[derive(Default)]
pub struct History {
    automatic: Rc<Cell<bool>>,
    items: RefCell<VecDeque<String>>,
}

impl History {
    pub fn setting(&self) -> Rc<Cell<bool>> {
        self.automatic.clone()
    }

    pub fn toggle(&self) -> bool {
        let enabled = !self.automatic.get();
        self.automatic.set(enabled);
        if !enabled {
            self.clear();
        }
        enabled
    }

    pub fn clear(&self) {
        self.items.borrow_mut().clear();
    }

    // Read only the editor's selected bytes. Check both the consent switch
    // and the size before allocating any extra text on the copy path.
    pub fn capture(&self, bytes: usize, read: impl FnOnce() -> String) {
        if self.automatic.get() && (1..=MAX_BYTES).contains(&bytes) {
            self.remember(read());
        }
    }

    pub fn remember(&self, text: String) {
        if text.is_empty() || text.len() > MAX_BYTES || text.contains('\0') {
            return;
        }
        let mut items = self.items.borrow_mut();
        if items.front() != Some(&text) {
            items.retain(|item| *item != text);
            items.push_front(text);
            items.truncate(LIMIT);
        }
    }

    pub fn get(&self, index: usize) -> Option<String> {
        self.items.borrow().get(index).cloned()
    }

    pub fn previews(&self) -> Vec<String> {
        self.items
            .borrow()
            .iter()
            .map(|text| {
                let mut chars = text.chars();
                let mut label: String = chars
                    .by_ref()
                    .take(80)
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                if chars.next().is_some() {
                    label.push('…');
                }
                if label.trim().is_empty() {
                    format!("Whitespace · {} bytes", text.len())
                } else {
                    label
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_is_per_window_and_checked_before_reading() {
        let history = History::default();
        let switch = history.setting();
        history.capture(5, || panic!("history starts off"));
        history.remember("explicit".into());
        assert!(history.toggle() && switch.get());
        History::default().capture(5, || panic!("second window"));
        history.capture(MAX_BYTES + 1, || panic!("oversized"));
        history.capture(0, || panic!("empty"));
        history.capture(MAX_BYTES, || "a".repeat(MAX_BYTES));
        assert_eq!(history.get(0).unwrap().len(), MAX_BYTES);
        assert_eq!(history.get(1).as_deref(), Some("explicit"));
        assert!(!history.toggle() && !switch.get());
        assert!(history.previews().is_empty());
        assert!(history.toggle());
        assert!(history.get(0).is_none());
    }

    #[test]
    fn duplicates_move_to_the_top_and_labels_never_replace_original_text() {
        let h = History::default();
        for i in 0..=LIMIT {
            h.remember(i.to_string());
        }
        assert_eq!(h.get(LIMIT - 1).as_deref(), Some("1"));
        assert!(h.get(LIMIT).is_none());
        h.remember("1".into());
        assert_eq!(h.get(1).as_deref(), Some("20"));
        assert_eq!(h.get(LIMIT - 1).as_deref(), Some("2"));
        h.remember("東京\n👋".into());
        h.remember("\n\t".into());
        assert_eq!(h.previews()[0], "Whitespace · 2 bytes");
        assert_eq!(h.previews()[1], "東京 👋");
        assert_eq!(h.get(1).as_deref(), Some("東京\n👋"));
        h.clear();
        assert!(h.get(0).is_none());
    }
}
