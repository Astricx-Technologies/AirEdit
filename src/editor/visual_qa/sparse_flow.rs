//! The toolkit requires the AppKit main thread, including for detached buffers.
use crate::buffer::{Buffer, Snapshot};
use std::rc::Rc;
use std::{ffi::CString, ops::Range};

pub(super) fn check() {
    let edge = 256 * 1024 - 1;
    let buf = Buffer::new(format!("{}aaaaa", " ".repeat(edge as usize)), false);
    assert_eq!(
        buf.occurrences(0..buf.len(), "aa", 4, |_| true),
        [edge..edge + 2, edge + 2..edge + 4]
    );
    mixed_sparse_edits_round_trip_with_surrounding_keystrokes();
    backspace_and_following_typing_stay_separate();
    typing_after_undo_invalidates_redo_even_if_native_typing_joins();
    sparse_edit_during_save_preserves_selection_bookmarks_and_snapshot();
    eprintln!("PASS sparse edits, branch, bookmarks and concurrent save");
}

fn run(span: Range<usize>, s: &str) -> (Range<usize>, CString) {
    (span, CString::new(s).unwrap())
}

fn mixed_sparse_edits_round_trip_with_surrounding_keystrokes() {
    let buf = Buffer::new("A.B.C.D", true);
    buf.replace(0..0, "x");
    buf.replace(1..1, "y");
    let edits = [run(2..2, "雪"), run(4..5, ""), run(6..7, "tree")];
    buf.replace_runs(&edits, None);
    buf.replace(buf.len()..buf.len(), "!");
    assert_eq!(buf.text(), "xy雪A..tree.D!");
    for _ in 0..3 {
        buf.undo(false).unwrap();
        assert_eq!(buf.text(), "xy雪A..tree.D");
        buf.undo(false).unwrap();
        assert_eq!(buf.text(), "xyA.B.C.D");
        buf.undo(false).unwrap();
        assert_eq!(buf.text(), "A.B.C.D");
        assert!(buf.undo(false).is_none());
        buf.undo(true).unwrap();
        assert_eq!(buf.text(), "xyA.B.C.D");
        buf.undo(true).unwrap();
        assert_eq!(buf.text(), "xy雪A..tree.D");
        buf.undo(true).unwrap();
        assert_eq!(buf.text(), "xy雪A..tree.D!");
        assert!(buf.undo(true).is_none());
    }
}

fn backspace_and_following_typing_stay_separate() {
    let buf = Buffer::new("abc....de", true);
    buf.replace(2..3, "");
    buf.replace_runs(&[run(0..2, ""), run(6..8, "!")], None);
    assert_eq!(buf.text(), "....!");
    buf.undo(false).unwrap();
    assert_eq!(buf.text(), "ab....de");
    buf.undo(false).unwrap();
    assert_eq!(buf.text(), "abc....de");
    buf.replace_runs(&[run(0..1, "xy"), run(7..9, "z")], Some(9));
    buf.replace(9..9, "?");
    buf.undo(false).unwrap();
    assert_eq!(buf.text(), "xybc....z");
    buf.undo(false).unwrap();
    assert_eq!(buf.text(), "abc....de");
}

fn typing_after_undo_invalidates_redo_even_if_native_typing_joins() {
    let buf = Buffer::new("A.B", true);
    buf.replace(0..0, "x");
    buf.replace_runs(&[run(1..2, "a"), run(3..4, "b")], None);
    buf.undo(false).unwrap();
    buf.replace(1..1, "y");
    assert!(buf.undo(true).is_none());
    assert_eq!(buf.text(), "xyA.B");
    buf.undo(false).unwrap();
    assert_eq!(buf.text(), "A.B");
    buf.undo(true).unwrap();
    assert_eq!(buf.text(), "xyA.B");
    assert!(buf.undo(true).is_none());
    buf.set_text("fresh");
    assert!(buf.undo(true).is_none());
    assert!(buf.undo(false).is_none());
}

fn sparse_edit_during_save_preserves_selection_bookmarks_and_snapshot() {
    let text = format!("a\n雪\n{}\nb", "x".repeat(5 << 20));
    let buf = Rc::new(Buffer::new(text.as_str(), true));
    buf.set_bookmarks(vec![2, 3]);
    buf.select(2..5);
    let snapshot = Snapshot::new(&buf);
    buf.replace_runs(
        &[run(0..1, "ab\nc"), run(text.len() - 1..text.len(), "東京")],
        None,
    );
    assert_eq!(buf.selection(), Some(5..8));
    assert_eq!(buf.bookmarks(), [3, 4]);
    let mut saved = String::new();
    while let Some(block) = snapshot.next_block().unwrap() {
        saved.push_str(&block);
    }
    assert!(saved == text);
    buf.undo(false).unwrap();
    assert!(buf.text() == text);
    assert_eq!(buf.bookmarks(), [2, 3]);
    assert_eq!(buf.selection(), Some(2..5));
    buf.undo(true).unwrap();
    assert_eq!(buf.selection(), Some(5..8));
    assert_eq!(buf.bookmarks(), [3, 4]);
}
