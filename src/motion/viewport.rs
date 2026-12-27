use fltk::{prelude::*, text::TextEditor};

#[cfg(indexed_binding)]
use fltk_sys::text::Fl_Text_Editor;
#[cfg(indexed_binding)]
unsafe extern "C" {
    fn airedit_install_rails(editor: *mut Fl_Text_Editor);
}
#[cfg(native_viewport)]
unsafe extern "C" {
    fn airedit_viewport(prototype: *mut Fl_Text_Editor) -> *mut Fl_Text_Editor;
    #[cfg(pixel_scroll)]
    fn airedit_viewport_offset(editor: *mut Fl_Text_Editor) -> i32;
    fn airedit_viewport_pan(editor: *mut Fl_Text_Editor, top: i32, horizontal: i32) -> bool;
    fn airedit_viewport_request(editor: *mut Fl_Text_Editor, row: i32, points: i32);
}

/// Construct on the FLTK thread, just like an ordinary TextEditor.
pub(crate) fn editor() -> TextEditor {
    let view = new_editor();
    #[cfg(indexed_binding)]
    // SAFETY: only during construction, before any code can retain child
    // pointers, attach a buffer or bind a callback to either scrollbar.
    unsafe {
        airedit_install_rails(view.as_widget_ptr().cast());
    }
    view
}

fn new_editor() -> TextEditor {
    let standard = || TextEditor::new(0, 0, 0, 0, None);
    #[cfg(native_viewport)]
    {
        // SAFETY: the native factory creates a Widget_Derived<Fl_Text_Editor>
        // using the installed cfltk headers. The prototype only supplies the
        // pinned binding's static destructor callback, once per process.
        unsafe {
            let mut ptr = airedit_viewport(std::ptr::null_mut());
            if ptr.is_null() {
                let prototype = standard();
                ptr = airedit_viewport(prototype.as_widget_ptr().cast());
                if ptr.is_null() {
                    return prototype;
                }
                TextEditor::delete(prototype);
            }
            let mut editor = TextEditor::from_widget_ptr(ptr.cast());
            editor.assume_derived();
            editor
        }
    }
    #[cfg(not(native_viewport))]
    standard()
}

pub(super) fn precise_offset(_editor: &TextEditor) -> Option<i32> {
    #[cfg(pixel_scroll)]
    {
        // SAFETY: the widget is live on the UI thread. Foreign editors
        // return -1 and continue to use the whole-row implementation.
        let offset = unsafe { airedit_viewport_offset(_editor.as_widget_ptr().cast()) };
        (offset >= 0).then_some(offset)
    }
    #[cfg(not(pixel_scroll))]
    None
}

pub(crate) fn offset(editor: &TextEditor) -> i32 {
    precise_offset(editor).unwrap_or(0)
}

pub(crate) fn reset_viewport(editor: &TextEditor) {
    // Top rows are one-based. Zero restores the unmodified layout
    // synchronously before either the indexed or the public buffer setter.
    request_offset(editor, 0, 0);
}

#[cfg(native_viewport)]
pub(super) fn pan(editor: &TextEditor, top: i32, horizontal: i32) -> bool {
    // SAFETY: active widget on the UI thread. The adapter checks layout,
    // attachment, and the scrollbar requested by the current gesture.
    unsafe { airedit_viewport_pan(editor.as_widget_ptr().cast(), top, horizontal) }
}

pub(crate) fn request_offset(_editor: &TextEditor, _row: i32, _points: i32) {
    #[cfg(native_viewport)]
    // SAFETY: only adjust the viewport of a live editor, on its UI thread.
    unsafe {
        airedit_viewport_request(_editor.as_widget_ptr().cast(), _row, _points);
    }
}
