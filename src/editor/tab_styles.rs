//! Keep only parser output for a few recently viewed tabs. Search,
//! caret, bracket and selection colors are applied by the current view.
use std::collections::VecDeque;

type Parsed = (u64, String, u64, Vec<u8>);
const TABS: usize = 8;
const BYTES: usize = 512 * 1024;

#[derive(Default)]
pub(super) struct Recent(VecDeque<Parsed>);

impl Recent {
    pub(super) fn forget(&mut self, id: u64) {
        self.0.retain(|entry| entry.0 != id);
    }

    // Only accept worker results. A style map rebased during typing can
    // have the latest revision even when parsing has not finished.
    pub(super) fn remember(&mut self, parsed: &Parsed) {
        self.forget(parsed.0);
        let n = parsed.3.len();
        if n == 0 || n > crate::syntax::MAX_STYLED_BYTES {
            return;
        }
        let mut used = self.0.iter().map(|entry| entry.3.len()).sum::<usize>();
        while self.0.len() >= TABS || used + n > BYTES {
            used -= self.0.pop_front().unwrap().3.len();
        }
        self.0.push_back(parsed.clone());
    }

    // Reload preserves the tab ID but increments its buffer revision.
    pub(super) fn lookup(
        &mut self,
        id: u64,
        lang: &str,
        revision: u64,
        len: usize,
    ) -> Option<Parsed> {
        let slot = self.0.iter().position(|entry| entry.0 == id)?;
        let item = self.0.remove(slot)?;
        if item.1 != lang || item.2 != revision || item.3.len() != len {
            return None;
        }
        self.0.push_back(item);
        self.0.back().cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_unmodified_tabs_restore_independent_styles() {
        let mut recent = Recent::default();
        let parsed = (1, "Java".into(), 2, vec![b'B'; 10]);
        for args in [("Java", 3, 10), ("Rust", 2, 10), ("Java", 2, 9)] {
            recent.remember(&parsed);
            assert!(recent.lookup(2, "Java", 2, 10).is_none());
            let mut first = recent.lookup(1, "Java", 2, 10).unwrap();
            first.3[0] = b'Z';
            assert_eq!(recent.lookup(1, "Java", 2, 10).unwrap(), parsed);
            assert!(recent.lookup(1, args.0, args.1, args.2).is_none());
            assert!(recent.0.is_empty());
        }
        recent.remember(&parsed);
        recent.forget(1);
        assert!(recent.0.is_empty());
    }

    #[test]
    fn recent_colors_limit_both_tabs_and_bytes() {
        let mut recent = Recent::default();
        for i in 0..TABS as u64 {
            recent.remember(&(i, "Java".into(), 0, vec![b'A']));
        }
        assert!(recent.lookup(0, "Java", 0, 1).is_some());
        recent.remember(&(50, "Java".into(), 0, vec![b'A']));
        assert!(recent.lookup(1, "Java", 0, 1).is_none());
        assert_eq!(recent.0.len(), TABS);
        for i in 0..3 {
            recent.remember(&(i, "Java".into(), 0, vec![b'A'; BYTES / 2]));
        }
        assert_eq!(recent.0.len(), 2);
        assert!(recent.lookup(0, "Java", 0, BYTES / 2).is_none());
    }
}
