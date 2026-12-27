//! A command that starts at the last keystroke must survive repeated
//! Undo/Redo. FLTK owns every action, including the parked one.
use super::Buffer;
use fltk_sys::text::{Fl_Text_Buffer, Fl_Text_Buffer_delete, Fl_Text_Buffer_new};
use std::ptr::NonNull;

unsafe extern "C" {
    fn airedit_exchange_undo(editor: *mut Fl_Text_Buffer, spare: *mut Fl_Text_Buffer) -> bool;
}

pub(super) struct Boundary(NonNull<Fl_Text_Buffer>);

impl Boundary {
    pub(super) fn park(buffer: &Buffer) -> Option<Self> {
        // SAFETY: This creates a new empty buffer on the event thread. It
        // is never attached to a widget or used for document operations.
        let mut spare = Self(NonNull::new(unsafe { Fl_Text_Buffer_new() })?);
        spare.exchange(buffer).then_some(spare)
    }

    pub(super) fn exchange(&mut self, buffer: &Buffer) -> bool {
        // SAFETY: Both allocations are alive, distinct and owned on this
        // thread. The C++ adapter checks the ABI and undo enablement.
        unsafe { airedit_exchange_undo(buffer.native.as_ptr(), self.0.as_ptr()) }
    }
}

impl Drop for Boundary {
    fn drop(&mut self) {
        // SAFETY: The toolkit destructor owns whichever action is parked.
        unsafe { Fl_Text_Buffer_delete(self.0.as_ptr()) }
    }
}
