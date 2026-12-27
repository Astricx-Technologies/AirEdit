// FLTK surfaces must run on the UI thread. Also exercised by the print harness on macOS.
use std::ffi::{CString, c_char, c_void};
use std::path::Path;

unsafe extern "C" {
    fn airedit_render_pdf(
        path: *const c_char,
        pages: i32,
        context: *const c_void,
        scale: extern "C" fn(i32, i32) -> f32,
        draw: extern "C" fn(*const c_void, i32) -> i32,
    ) -> i32;
}

extern "C" fn scale(w: i32, h: i32) -> f32 {
    super::page_scale(w, h).unwrap_or(0.)
}

extern "C" fn draw(context: *const c_void, page: i32) -> i32 {
    // SAFETY: airedit_render_pdf is synchronous. The vector lives until it returns.
    let lines = unsafe { &*context.cast::<Vec<String>>() };
    i32::from(std::panic::catch_unwind(|| super::draw_page(lines, page as usize)).is_err())
}

pub(crate) fn render(path: &Path, text: &str, tabs: usize) -> Result<usize, &'static str> {
    let path = path
        .to_str()
        .ok_or("A Unicode temporary folder is required.")?;
    // The pinned GDI driver has room for only 256 UTF-16 units.
    if cfg!(windows) && path.encode_utf16().count() >= 256 {
        return Err("The temporary path is too long. Use Print to save a PDF.");
    }
    let path = CString::new(path).map_err(|_| "Invalid temporary file path.")?;
    let lines = super::measured(text, tabs)?;
    let pages = lines.len().div_ceil(super::LINES);
    // SAFETY: path and lines remain live, and callbacks cannot unwind across the ABI.
    match unsafe {
        airedit_render_pdf(
            path.as_ptr(),
            pages as i32,
            (&raw const lines).cast(),
            scale,
            draw,
        )
    } {
        0 => Ok(pages),
        1 => Err("PDF service unavailable. Try saving as PDF from Print."),
        _ => Err("Could not render the PDF."),
    }
}
