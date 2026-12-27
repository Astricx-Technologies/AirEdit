//! The old per-file allowance remains available to every small document.
//! Only extra, large review bases compete for a fixed application budget.
//! Acquiring a slot precedes the copy so opening a set of large files cannot
//! allocate a second set of buffers. Workers borrow the same immutable text.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(crate) const SMALL: usize = 2 << 20;
const SHARED: usize = 48 << 20;
static USED: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Saved {
    text: Arc<String>,
    charge: usize,
}

impl Saved {
    pub(crate) fn capture(text: &str) -> Option<Self> {
        Self::new(text.len(), || Arc::new(text.to_owned()))
    }

    pub(crate) fn from_string(mut text: String) -> Option<Self> {
        Self::new(text.len(), || {
            // Decoders may reserve several times the actual text length.
            // Do not retain that spare capacity for the life of the tab.
            text.shrink_to_fit();
            Arc::new(text)
        })
    }

    fn new(bytes: usize, copy: impl FnOnce() -> Arc<String>) -> Option<Self> {
        if bytes > super::MERGE_BASE_BYTES {
            return None;
        }
        let charge = if bytes > SMALL { bytes } else { 0 };
        if charge > 0 && USED.fetch_add(charge, Ordering::Relaxed) > SHARED - charge {
            USED.fetch_sub(charge, Ordering::Relaxed);
            return None;
        }
        Some(Self {
            text: copy(),
            charge,
        })
    }

    pub(super) fn restore(text: Arc<String>) -> Self {
        // Existing checkpoints already own the bytes. Honor previously
        // captured bases, even if the current budget has since been reduced.
        let charge = if text.len() > SMALL { text.len() } else { 0 };
        if charge > 0 {
            USED.fetch_add(charge, Ordering::Relaxed);
        }
        Self { text, charge }
    }

    pub(crate) fn shared(&self) -> Arc<String> {
        Arc::clone(&self.text)
    }

    pub(crate) fn as_str(&self) -> &str {
        self.text.as_str()
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        if self.charge > 0 {
            USED.fetch_sub(self.charge, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_before_copy_and_release_on_close() {
        // Exercise budgeting with stand-in strings, without allocating 48 MiB.
        let mut slots = Vec::new();
        for _ in 0..3 {
            slots.push(Saved::new(16 << 20, Arc::default).unwrap());
        }
        assert!(Saved::new(SMALL + 1, || panic!("unbudgeted copy")).is_none());
        assert!(Saved::new(SMALL, Arc::default).is_some());
        slots.pop();
        assert!(Saved::new(16 << 20, Arc::default).is_some());
        drop(slots);
        let full = Saved::new(super::super::MERGE_BASE_BYTES, Arc::default).unwrap();
        assert!(Saved::new(16 << 20, Arc::default).is_some());
        assert!(Saved::new((16 << 20) + 1, || panic!("over budget")).is_none());
        drop(full);
        assert!(
            Saved::new(super::super::MERGE_BASE_BYTES + 1, || panic!(
                "oversized copy"
            ))
            .is_none()
        );
    }
}
