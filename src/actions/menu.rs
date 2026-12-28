//! The macOS application menu can intercept key equivalents before the
//! focused widget. Deliver pane commands synchronously to that widget so
//! any queued edit already has a page, revision and target when focus moves.
pub(crate) mod layout;

use super::{Action, CompareCommand::*, Message};
use fltk::{app, enums::Event, prelude::*};

// Private FLTK events, sent directly on the UI thread. No global event
// state, raw widget handles or native keystrokes are retained or changed.
const FIRST: i32 = 0x4100;
const LOCAL: [Action; 9] = [
    Action::Compare(Previous),
    Action::Compare(Next),
    Action::Compare(CopyLeft),
    Action::Compare(CopyRight),
    Action::Compare(Swap),
    Action::Compare(Rescan),
    Action::Compare(IgnoreWhitespace),
    Action::Undo,
    Action::Redo,
];

pub(crate) fn action(event: Event) -> Option<Action> {
    LOCAL
        .get(event.bits().wrapping_sub(FIRST) as usize)
        .copied()
}

pub(crate) fn dispatch(command: Action, sender: app::Sender<Message>) -> bool {
    let Some(index) = LOCAL.iter().position(|a| *a == command) else {
        return false;
    };
    #[cfg(indexed_binding)]
    if matches!(command, Action::Undo | Action::Redo) {
        unsafe extern "C" {
            fn airedit_menu_field_history(redo: bool) -> bool;
        }
        // SAFETY: the menu callback runs on the toolkit thread. The adapter
        // checks Fl::focus() and never retains the control across callbacks.
        if unsafe { airedit_menu_field_history(command == Action::Redo) } {
            return true;
        }
    }
    let event = Event::from_i32(FIRST + index as i32);
    if app::focus().is_some_and(|mut w| w.handle_event(event)) {
        return true;
    }
    if matches!(command, Action::Compare(_)) {
        sender.send(Message::InputNotice("Focus a comparison pane first."));
        return true;
    }
    false
}

#[test]
fn appkit_events_are_unique_and_disjoint_from_toolkit_keys() {
    assert!(action(Event::KeyDown).is_none());
    assert!(action(Event::Shortcut).is_none());
    for (i, command) in LOCAL.iter().enumerate() {
        assert!(!LOCAL[..i].contains(command));
        assert!(action(Event::from_i32(FIRST + i as i32)) == Some(*command));
    }
}
