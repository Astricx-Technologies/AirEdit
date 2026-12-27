// A worker owns this font. The same face shapes both wrapping and output.
use std::ffi::{CString, c_char, c_void};
use std::path::Path;

unsafe extern "C" {
    fn airedit_pdf_font(name: *const c_char, size: i32) -> *const c_void;
    fn airedit_pdf_release(font: *const c_void);
    fn airedit_pdf_width(font: *const c_void, text: *const u8, len: usize) -> f64;
    fn airedit_pdf_draw(
        font: *const c_void,
        path: *const c_char,
        rows: *const *const c_char,
        count: i32,
        per_page: i32,
    ) -> bool;
}

struct Face(*const c_void);
impl Drop for Face {
    fn drop(&mut self) {
        // SAFETY: A Face owns exactly one retained Core Text reference.
        unsafe { airedit_pdf_release(self.0) };
    }
}

pub(crate) fn render(
    path: &Path,
    text: &str,
    tabs: usize,
    name: &str,
) -> Result<usize, &'static str> {
    let path = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| "Invalid temporary file path.")?;
    let name = CString::new(name).map_err(|_| "Invalid font name.")?;
    // SAFETY: name is terminated, and the font is checked before use.
    let ptr = unsafe { airedit_pdf_font(name.as_ptr(), super::CODE_SIZE) };
    if ptr.is_null() {
        return Err("The selected font is unavailable.");
    }
    let font = Face(ptr);
    let rows = super::layout(text, tabs, |s| {
        // SAFETY: The UTF-8 slice and retained font outlive this measurement.
        unsafe { airedit_pdf_width(font.0, s.as_ptr(), s.len()) }
    })?
    .into_iter()
    .map(CString::new)
    .collect::<Result<Vec<_>, _>>()
    .map_err(|_| "Cannot export embedded null characters.")?;
    let ptrs: Vec<_> = rows.iter().map(|s| s.as_ptr()).collect();
    // SAFETY: All C strings, the pointer array and the font remain live until
    // drawing returns. layout() caps rows at 30,000 and per_page is nonzero.
    if unsafe {
        airedit_pdf_draw(
            font.0,
            path.as_ptr(),
            ptrs.as_ptr(),
            ptrs.len() as i32,
            super::LINES as i32,
        )
    } {
        Ok(rows.len().div_ceil(super::LINES))
    } else {
        Err("Could not render the PDF.")
    }
}
