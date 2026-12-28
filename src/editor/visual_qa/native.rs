//! Local AppKit input for the disposable visual QA instance. Events are sent
//! only to our own FLTK window, never to another app or the OS event stream.
use crate::actions::Action;
use fltk::{prelude::*, window::Window};
use objc2_app_kit::{NSBitmapImageFileType, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_foundation::{NSDictionary, NSPoint, NSString};
use std::path::Path;

use objc2::{ClassType, MainThreadOnly, runtime::NSObjectProtocol};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

// FLTK normally activates the process as it opens the display. In unattended
// runs, neither that request nor a modal may take the user's keyboard focus.
// This class exists only in developer builds with the desktop-qa feature.
objc2::define_class!(
    #[unsafe(super = NSApplication)]
    #[thread_kind = MainThreadOnly]
    struct AirEditPreviewApplication;
    impl AirEditPreviewApplication {
        #[unsafe(method(activateIgnoringOtherApps:))]
        fn ignore_activation(&self, _force: bool) {}
        #[unsafe(method(activate))]
        fn stay_in_background(&self) {}
    }
);

thread_local! {
    static BACKGROUND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

use crate::ui::popup::Anchor;
use fltk::frame::Frame;

thread_local! {
    static MENU: std::cell::RefCell<Option<(Frame, Anchor)>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn stage_menu(surface: Frame, anchor: Anchor) {
    MENU.with_borrow_mut(|menu| *menu = Some((surface, anchor)));
}

pub(super) fn attach_menu(window: &mut Window) -> Result<(), String> {
    attach_menu_at(window, (44, 31))
}

pub(super) fn attach_menu_at(window: &mut Window, pointer: (i32, i32)) -> Result<(), String> {
    check_inactive(native(window)?)?;
    if fltk::app::grab().is_some() {
        return Err("Background preview attempted to grab the pointer".into());
    }
    let (mut surface, anchor) = MENU.take().ok_or("Missing menu surface")?;
    let (x, y) = match anchor {
        Anchor::Control(x, y, w, h) => {
            // Use the same edge constraints as the live menu with the client
            // as the available display in the inactive test process.
            let row_y = y - window.y_root();
            let anchor = Anchor::Control(x - window.x_root(), row_y, w, h);
            let (left, top) =
                anchor.position((0, 0, window.w(), window.h()), surface.w(), surface.h());
            if top < row_y + h && top + surface.h() > row_y {
                return Err(format!("Menu covers its anchor row at {row_y}"));
            }
            (left, top)
        }
        Anchor::Pointer(..) => pointer,
    };
    if x < 0 || y < 0 || x + surface.w() > window.w() || y + surface.h() > window.h() {
        return Err(format!("Menu outside client viewport at {x}/{y}"));
    }
    surface.set_pos(x, y);
    window.add(&surface);
    window.redraw();
    eprintln!(
        "PASS menu rendered inside inactive client without a grab at {x}/{y} ({} x {})",
        surface.w(),
        surface.h()
    );
    Ok(())
}

pub(crate) fn background() -> bool {
    BACKGROUND.get()
}

/// Deliver requests to FLTK's actual AppKit delegate, without a system
/// association or Apple events that might reach the installed editor.
pub(crate) fn deliver_files(app: &NSApplication, files: &[std::path::PathBuf]) {
    use objc2_app_kit::NSApplicationDelegate;
    assert!(background() && !app.isActive());
    let delegate = app.delegate().expect("FLTK application delegate");
    for file in files {
        let name = NSString::from_str(file.to_str().expect("UTF-8 launch fixture"));
        assert!(
            delegate.application_openFile(app, &name),
            "AppKit rejected the file request"
        );
    }
    eprintln!("PASS AppKit accepted {} paths", files.len());
}

pub(crate) fn preview_application() -> Option<objc2::rc::Retained<NSApplication>> {
    if std::env::var("AIREDIT_QA_BACKGROUND").as_deref() != Ok("1") {
        return None;
    }
    BACKGROUND.set(true);
    // Use the inherited +sharedApplication before FLTK initializes NSApp.
    // Fail closed if an earlier initializer has already created a normal app.
    let app: objc2::rc::Retained<NSApplication> =
        unsafe { objc2::msg_send![AirEditPreviewApplication::class(), sharedApplication] };
    assert!(app.isKindOfClass(AirEditPreviewApplication::class()));
    prevent_activation(&app);
    Some(app)
}

// Unbundled applications can return to Regular both when FLTK opens
// the display and when AppKit completes launch. Check each transition
// before any client can be created. Never proceed after taking focus.
pub(crate) fn prevent_activation(app: &NSApplication) {
    assert!(!app.isActive(), "QA process unexpectedly activated");
    let policy = NSApplicationActivationPolicy::Prohibited;
    if app.activationPolicy() != policy {
        assert!(app.setActivationPolicy(policy));
    }
    assert_eq!(app.activationPolicy(), policy);
    assert!(!app.isActive());
}

pub(crate) fn isolate(window: &impl WindowExt) {
    if !background() {
        return;
    }
    let win = native(window).expect("QA window");
    win.setIgnoresMouseEvents(true);
    win.setAlphaValue(0.);
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    assert_eq!(
        app.activationPolicy(),
        NSApplicationActivationPolicy::Prohibited
    );
    assert!(!app.isActive(), "QA window unexpectedly activated");
}

pub(super) fn native(window: &impl WindowExt) -> Result<&NSWindow, String> {
    if !window.shown() || objc2::MainThreadMarker::new().is_none() {
        return Err("No visible QA window on the main thread".into());
    }
    // On Cocoa fl_xid returns the NSWindow owned by this live FLTK window.
    unsafe { window.raw_handle().cast::<NSWindow>().as_ref() }
        .ok_or_else(|| "No native QA window".into())
}

pub(super) fn key(window: &Window, text: &str, code: u16, command: bool) -> Result<(), String> {
    let modifiers = if command {
        NSEventModifierFlags::Command
    } else {
        NSEventModifierFlags::empty()
    };
    post_key(window, text, code, modifiers)
}

pub(super) fn shift_arrow(window: &Window, left: bool) -> Result<(), String> {
    let (text, code) = if left {
        ("\u{f702}", 123)
    } else {
        ("\u{f703}", 124)
    };
    post_key(window, text, code, NSEventModifierFlags::Shift)
}

// Deliver the same NSTextInputClient callbacks as an input method, to our
// own content view only. Leave the system keyboard layout and IME unchanged.
pub(super) fn input_text(window: &Window, text: &str, marked: bool) -> Result<(), String> {
    use objc2_foundation::NSRange;
    let view = native(window)?
        .contentView()
        .ok_or("Missing text input view")?;
    let string = NSString::from_str(text);
    let replace = NSRange::new(isize::MAX as usize, 0);
    // The pinned FLTK Cocoa FLView implements both NSTextInputClient selectors.
    // The range within the marked string counts UTF-16 code units, not bytes.
    unsafe {
        if marked {
            let caret = NSRange::new(text.encode_utf16().count(), 0);
            let _: () = objc2::msg_send![&*view, setMarkedText: &*string, selectedRange: caret, replacementRange: replace];
        } else {
            let _: () = objc2::msg_send![&*view, insertText: &*string, replacementRange: replace];
        }
    }
    Ok(())
}

pub(super) fn insert_cell_line(window: &impl WindowExt) -> Result<(), String> {
    post_key(window, "\r", 36, NSEventModifierFlags::Shift)
}

pub(super) fn review_return(window: &Window) -> Result<(), String> {
    review_key(window, "\r", 36, NSEventModifierFlags::empty())
}

pub(super) fn review_hunk_key(window: &Window) -> Result<(), String> {
    review_key(window, "\r", 36, NSEventModifierFlags::Shift)
}

pub(super) fn compare_key(window: &Window, right: bool, copy: bool) -> Result<(), String> {
    let (text, code) = if right {
        ("\u{f70b}", 100)
    } else {
        ("\u{f70a}", 98)
    };
    let flags = if copy {
        NSEventModifierFlags::Shift
    } else {
        NSEventModifierFlags::empty()
    };
    review_key(window, text, code, flags)
}

pub(super) fn filter_key(window: &Window, code: u16) -> Result<(), String> {
    let (text, mods) = match code {
        14 => (
            "E",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
        ),
        53 => ("\u{1b}", NSEventModifierFlags::empty()),
        36 => ("\r", NSEventModifierFlags::empty()),
        123 => ("\u{f702}", NSEventModifierFlags::Function),
        124 => ("\u{f703}", NSEventModifierFlags::Function),
        125 => ("\u{f701}", NSEventModifierFlags::Function),
        126 => ("\u{f700}", NSEventModifierFlags::Function),
        109 => ("\u{f70d}", NSEventModifierFlags::Shift),
        119 => ("\u{f72b}", NSEventModifierFlags::Function),
        _ => return Err("Unexpected sidebar key".into()),
    };
    review_key(window, text, code, mods)
}

// Desktop QA only. The inactive Cocoa window has no first-responder text
// input session. Deliver navigation keys to the actual FLTK
// handlers synchronously, without posting to the user's event queue.
pub(super) fn printable(window: &Window, ch: &str) -> Result<(), String> {
    if !background() || ch.len() != 1 || !ch.is_ascii() {
        return Err("Expected a single ASCII byte for the inactive key test".into());
    }
    review_key(window, ch, 0, NSEventModifierFlags::empty())
}

pub(super) fn history_page_key(window: &Window, older: bool) -> Result<(), String> {
    let (text, code) = if older {
        ("\u{f703}", 124)
    } else {
        ("\u{f702}", 123)
    };
    review_key(window, text, code, NSEventModifierFlags::Function)
}

pub(super) fn review_key(
    window: &Window,
    text: &str,
    code: u16,
    flags: NSEventModifierFlags,
) -> Result<(), String> {
    if !background() {
        return post_key(window, text, code, flags);
    }
    use fltk::{
        app,
        enums::{Event, Key},
    };
    check_inactive(native(window)?)?;
    let key = match code {
        14 => Key::from_char('e'),
        48 => Key::Tab,
        49 => Key::from_char(' '),
        53 => Key::Escape,
        97 => Key::F6,
        98 => Key::F7,
        100 => Key::F8,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        36 => Key::Enter,
        126 => Key::Up,
        109 => Key::F10,
        119 => Key::End,
        0 if text.len() == 1 && text.is_ascii() => Key::from_char(text.as_bytes()[0] as char),
        _ => return Err("Unexpected review key".into()),
    };
    unsafe extern "C" {
        #[link_name = "_ZN2Fl8e_keysymE"]
        static mut KEYSYM: i32;
        #[link_name = "_ZN2Fl7e_stateE"]
        static mut STATE: i32;
        #[link_name = "_ZN2Fl6e_textE"]
        static mut TEXT: *mut std::ffi::c_char;
        #[link_name = "_ZN2Fl8e_lengthE"]
        static mut LENGTH: i32;
    }
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    // SAFETY: the pinned toolkit declares these event fields in Fl.H.
    // Only this synchronous call on the toolkit thread borrows the bytes.
    // Restore all four fields before releasing the temporary C string.
    let handled = unsafe {
        let previous = (KEYSYM, STATE, TEXT, LENGTH);
        if code == 0 && text.len() == 1 {
            TEXT = bytes.as_mut_ptr().cast();
            LENGTH = 1;
        }
        KEYSYM = key.bits();
        STATE = if flags.contains(NSEventModifierFlags::Shift) {
            fltk::enums::Shortcut::Shift.bits()
        } else {
            0
        };
        if flags.contains(NSEventModifierFlags::Command) {
            STATE |= fltk::enums::Shortcut::Meta.bits();
        }
        let handled = app::handle(Event::KeyDown, window);
        (KEYSYM, STATE, TEXT, LENGTH) = previous;
        handled
    };
    handled.map_err(|e| format!("Window did not handle {key:?}: {e}"))?;
    if window.shown() {
        check_inactive(native(window)?)?;
    }
    Ok(())
}

fn post_key(
    window: &impl WindowExt,
    text: &str,
    code: u16,
    modifiers: NSEventModifierFlags,
) -> Result<(), String> {
    if background() {
        return Err("Native key events require an attended foreground check".into());
    }
    let window = native(window)?;
    let keys = NSString::from_str(text);
    // End each simulated chord with the modifiers released. Direct
    // NSTextInputClient callbacks inherit the flags of the last event.
    for (ty, modifiers) in [
        (NSEventType::KeyDown, modifiers),
        (NSEventType::KeyUp, NSEventModifierFlags::empty()),
    ] {
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ty, NSPoint::new(0.,0.), modifiers, 0., window.windowNumber(), None,
            &keys, &keys, false, code,
        ).ok_or("Cannot construct key event")?;
        window.postEvent_atStart(&event, false);
    }
    Ok(())
}

// FLTK's Cocoa driver queries the *physical* mouse when handling a
// synthetic AppKit event. Supply just the client coordinates at the window
// boundary in this isolated test process. Never warp the user's mouse.
thread_local! {
    static TEST_POINT:std::cell::Cell<Option<(i32,i32)>>=const {std::cell::Cell::new(None)};
}

// Public pointer and wheel event values from the pinned FLTK headers, C++ ABI on
// macOS. This path is exclusive to the desktop-qa test driver.
unsafe extern "C" {
    #[link_name = "_ZN2Fl3e_xE"]
    static mut EVENT_X: i32;
    #[link_name = "_ZN2Fl3e_yE"]
    static mut EVENT_Y: i32;
    #[link_name = "_ZN2Fl4e_dxE"]
    static mut EVENT_DX: i32;
    #[link_name = "_ZN2Fl4e_dyE"]
    static mut EVENT_DY: i32;
}

pub(super) fn zoom_over(window: &Window, x: i32, y: i32, dy: i32) -> bool {
    unsafe extern "C" {
        #[link_name = "_ZN2Fl7e_stateE"]
        static mut STATE: i32;
    }
    // SAFETY: use the same local synchronous event dispatch as wheel_over.
    unsafe {
        let prior = STATE;
        STATE = fltk::enums::Shortcut::Meta.bits();
        let handled = wheel_over(window, x, y, 0, dy);
        STATE = prior;
        handled
    }
}

pub(crate) fn hover_over(window: &Window, x: i32, y: i32) {
    // SAFETY: no OS pointer movement. Restore coordinates immediately.
    unsafe {
        let prior = (EVENT_X, EVENT_Y);
        (EVENT_X, EVENT_Y) = (x, y);
        window.clone().handle_event(fltk::enums::Event::Move);
        (EVENT_X, EVENT_Y) = prior;
    }
}

pub(super) fn wheel_over(window: &Window, x: i32, y: i32, dx: i32, dy: i32) -> bool {
    // SAFETY: dispatch synchronously in this process on the FLTK UI thread.
    // Restore the event state before returning to the driver.
    unsafe {
        let original = (EVENT_X, EVENT_Y, EVENT_DX, EVENT_DY);
        (EVENT_X, EVENT_Y, EVENT_DX, EVENT_DY) = (x, y, dx, dy);
        let handled = window.clone().handle_event(fltk::enums::Event::MouseWheel);
        (EVENT_X, EVENT_Y, EVENT_DX, EVENT_DY) = original;
        handled
    }
}

// A native scrollbar captures drags itself, bypassing the window callback
// that supplies our isolated coordinates. Dispatch to the actual pressed
// widget just as the driver does, without reading or moving the real mouse.
pub(super) fn drag_rail(bar: &fltk::valuator::Scrollbar, (x, y): (i32, i32)) -> Result<(), String> {
    let mut target = fltk::app::pushed().ok_or("No pressed scrollbar")?;
    if target.as_widget_ptr() != bar.as_widget_ptr() {
        return Err("Press missed the scrollbar".into());
    }
    // SAFETY: synchronous event in the QA process on the toolkit thread.
    let handled = unsafe {
        let original = (EVENT_X, EVENT_Y);
        (EVENT_X, EVENT_Y) = (x, y);
        let handled = target.handle_event(fltk::enums::Event::Drag);
        (EVENT_X, EVENT_Y) = original;
        handled
    };
    handled
        .then_some(())
        .ok_or_else(|| "Scrollbar ignored drag".into())
}

pub(crate) fn use_test_point() {
    if let Some((x, y)) = TEST_POINT.get() {
        // Same UI thread and synchronous window dispatch as Fl::handle.
        unsafe {
            EVENT_X = x;
            EVENT_Y = y;
        }
    }
}

pub(crate) fn click(window: &Window, point: (i32, i32)) -> Result<(), String> {
    click_count(window, point, 1)
}
pub(crate) fn click_count(window: &Window, (x, y): (i32, i32), count: isize) -> Result<(), String> {
    if !(0..window.width()).contains(&x) || !(0..window.height()).contains(&y) {
        return Err(format!("Pointer target outside the test window at {x}/{y}"));
    }
    let location = NSPoint::new(f64::from(x), f64::from(window.height() - y));
    let window = native(window)?;
    let preview_view = if background() {
        check_inactive(window)?;
        Some(window.contentView().ok_or("Missing content view")?)
    } else {
        None
    };
    for ty in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
        let event=NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            ty,location,NSEventModifierFlags::empty(),0.,window.windowNumber(),None,0,count,if ty==NSEventType::LeftMouseDown{1.}else{0.}
        ).ok_or("Cannot construct pointer event")?;
        TEST_POINT.set(Some((x, y)));
        // NSWindow ignores mouse events by design for unattended tests.
        // Exercise FLTK's own Cocoa responder directly without making this
        // window interactive or posting anything to the desktop.
        if let Some(view) = &preview_view {
            if ty == NSEventType::LeftMouseDown {
                view.mouseDown(&event);
            } else {
                view.mouseUp(&event);
            }
        } else {
            window.sendEvent(&event);
        }
        TEST_POINT.set(None);
    }
    Ok(())
}

pub(super) fn column_gesture(
    window: &Window,
    start: (i32, i32),
    end: Option<(i32, i32)>,
) -> Result<(), String> {
    let mut flags = NSEventModifierFlags::Option;
    if end.is_some() {
        flags |= NSEventModifierFlags::Shift;
    }
    preview_pointer(window, start, NSEventType::LeftMouseDown, 1, flags)?;
    if let Some(end) = end {
        preview_pointer(window, end, NSEventType::LeftMouseDragged, 1, flags)?;
    }
    preview_pointer(
        window,
        end.unwrap_or(start),
        NSEventType::LeftMouseUp,
        1,
        flags,
    )
}

pub(super) fn check_inactive(app_window: &NSWindow) -> Result<(), String> {
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    if app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
        || app.isActive()
        || !app_window.ignoresMouseEvents()
        || app_window.alphaValue() != 0.
    {
        return Err("Expected an inactive, invisible QA window".into());
    }
    Ok(())
}

thread_local! {
    static PAINTS: std::cell::Cell<u64> = const {std::cell::Cell::new(0)};
}

pub(crate) fn note_paint() {
    PAINTS.set(PAINTS.get() + 1);
}

pub(super) fn sample_window(stage: &str, elapsed: std::time::Duration) {
    log_peak_rss(stage);
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: read the process counters only after a successful getrusage.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0 {
        let usage = unsafe { usage.assume_init() };
        let micros = |t: libc::timeval| t.tv_sec * 1_000_000 + i64::from(t.tv_usec);
        let cpu = micros(usage.ru_utime) + micros(usage.ru_stime);
        eprintln!(
            "Client at {stage} {} us wall, {cpu} us CPU, {} paints",
            elapsed.as_micros(),
            PAINTS.get()
        );
    }
}

/// Darwin reports a process high-water mark in bytes. Record it before
/// allocating QA bitmaps or reading back full buffers for verification.
pub(in crate::editor) fn log_peak_rss(stage: &str) {
    // Compare the point-in-time reading with the high-water mark. Test
    // fixture creation alone can set a higher peak than the open view.
    let mut data = std::mem::MaybeUninit::<libc::rusage_info_v0>::uninit();
    // SAFETY: the selected flavor matches the result layout. The output
    // buffer is live for the call and read only on success.
    if unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V0,
            data.as_mut_ptr().cast(),
        )
    } == 0
    {
        let info = unsafe { data.assume_init() };
        eprintln!("Resident at {stage} {} bytes", info.ri_resident_size);
        eprintln!(
            "Physical footprint at {stage} {} bytes",
            info.ri_phys_footprint
        );
    }
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage fills the output structure on success.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0 {
        eprintln!(
            "Peak RSS at {stage} {} bytes",
            unsafe { usage.assume_init() }.ru_maxrss
        );
    }
}

pub(super) fn render(
    window: &impl WindowExt,
) -> Result<objc2::rc::Retained<objc2_app_kit::NSBitmapImageRep>, String> {
    render_region(window, None)
}

// Capture the real control and its neighbours at the window's backing scale.
pub(super) fn capture_wrap(
    window: &impl WindowExt,
    center: (i32, i32),
    path: &Path,
) -> Result<(), String> {
    let rep = render_region(window, Some(center))?;
    save_bitmap(&rep, path)
}

fn render_region(
    window: &impl WindowExt,
    center: Option<(i32, i32)>,
) -> Result<objc2::rc::Retained<objc2_app_kit::NSBitmapImageRep>, String> {
    let app_window = native(window)?;
    if background() {
        check_inactive(app_window)?;
        eprintln!("PASS inactive, invisible window");
    }
    // A QA step can render several times before AppKit drains the event pool.
    // Keep the returned bitmap alive, but release temporary images per draw.
    objc2::rc::autoreleasepool(|_| {
        let view = app_window.contentView().ok_or("Missing content view")?;
        let mut area = view.bounds();
        if let Some((x, y)) = center {
            let y = if view.isFlipped() {
                f64::from(y)
            } else {
                area.size.height - f64::from(y)
            };
            area.origin.x = f64::from(x - 150);
            area.origin.y = y - 13.;
            area.size.width = 300.;
            area.size.height = 26.;
        }
        let rep = view
            .bitmapImageRepForCachingDisplayInRect(area)
            .ok_or("Missing image representation")?;
        view.cacheDisplayInRect_toBitmapImageRep(area, &rep);
        eprintln!(
            "Backing scale {} · {} x {}",
            rep.pixelsWide() as f64 / area.size.width,
            rep.pixelsWide(),
            rep.pixelsHigh()
        );
        Ok(rep)
    })
}

pub(super) fn capture(window: &impl WindowExt, path: &Path) -> Result<(), String> {
    let rep = render(window)?;
    save_bitmap(&rep, path)
}

pub(super) fn save_bitmap(
    rep: &objc2_app_kit::NSBitmapImageRep,
    path: &Path,
) -> Result<(), String> {
    // The PNG encoder autoreleases full-size copies of the retina surface.
    // A QA sequence can outlive dozens of captures before the next pool drain.
    objc2::rc::autoreleasepool(|_| {
        let png = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        }
        .ok_or("PNG encoding failed")?;
        std::fs::write(path, png.to_vec()).map_err(|e| e.to_string())
    })
}

use super::{Editor, Instant, Run};
use fltk::app;

fn check_input(editor: &Editor, expected: &str, marked: &str) -> Result<(), String> {
    let b = &editor.document().buffer;
    let selected = b.selection().map(|r| b.range(r)).unwrap_or_default();
    if b.text() != expected
        || !selected.is_empty()
        || app::compose_state() != marked.len() as i32
        || editor.ui.editor.insert_position() != b.len()
    {
        return Err(format!(
            "Input length {} bytes, selected {} bytes, state {}, caret {}",
            b.len(),
            selected.len(),
            app::compose_state(),
            editor.ui.editor.insert_position()
        ));
    }
    Ok(())
}

fn expect_focus(name: &str) -> Result<(), String> {
    let actual = fltk::app::focus().map(|item| item.label());
    if actual.as_deref() != Some(name) {
        return Err(format!("Expected keyboard focus on {name}, got {actual:?}"));
    }
    Ok(())
}

fn check_quick_open_key(expected: &str) -> Result<(), String> {
    check_menu_key("View", "Quick Open", expected)
}

pub(super) fn menu_section(
    path: &str,
) -> Result<objc2::rc::Retained<objc2_app_kit::NSMenu>, String> {
    let mtm = objc2::MainThreadMarker::new().ok_or("No main thread")?;
    let mut menu = NSApplication::sharedApplication(mtm)
        .mainMenu()
        .ok_or("No AppKit menu")?;
    for section in path.split('/') {
        menu = menu
            .itemWithTitle(&NSString::from_str(section))
            .and_then(|entry| entry.submenu())
            .ok_or_else(|| format!("Missing native {path} menu"))?;
    }
    Ok(menu)
}

pub(super) fn check_menu_layout() -> Result<(), String> {
    use crate::actions::menu::layout::{DIVIDERS, ITEMS};
    for path in ITEMS
        .iter()
        .map(|&(path, _)| path)
        .chain(DIVIDERS.iter().copied())
    {
        let (section, label) = path.rsplit_once('/').ok_or("Invalid menu path")?;
        let menu = menu_section(section)?;
        let i = menu.indexOfItemWithTitle(&NSString::from_str(label));
        if i < 0 {
            return Err(format!("Missing native menu item {path}"));
        }
        let divider = i + 1 < menu.numberOfItems()
            && menu
                .itemAtIndex(i + 1)
                .is_some_and(|item| item.isSeparatorItem());
        if DIVIDERS.contains(&path) != divider {
            return Err(format!("Unexpected separator layout after {path}"));
        }
    }
    eprintln!(
        "PASS AppKit menu with {} commands and {} separators",
        ITEMS.len(),
        DIVIDERS.len()
    );
    Ok(())
}

pub(super) fn check_menu_key(section: &str, label: &str, expected: &str) -> Result<(), String> {
    let view = menu_section(section)?;
    let item = view
        .itemWithTitle(&NSString::from_str(label))
        .ok_or_else(|| format!("Missing native {label}"))?;
    let key = item.keyEquivalent().to_string();
    use NSEventModifierFlags as Flags;
    let mut required = Flags::empty();
    let mut actual = item.keyEquivalentModifierMask()
        & (Flags::Shift | Flags::Command | Flags::Control | Flags::Option);
    for (symbol, flag) in [
        ('⌃', Flags::Control),
        ('⌥', Flags::Option),
        ('⇧', Flags::Shift),
        ('⌘', Flags::Command),
    ] {
        if expected.contains(symbol) {
            required.insert(flag);
        }
    }
    // AppKit also represents Shift with an uppercase key equivalent.
    if key.chars().any(|c| c.is_ascii_uppercase()) {
        actual.insert(Flags::Shift);
    }
    let equivalent = match expected.trim_start_matches(['⌃', '⌥', '⇧', '⌘']) {
        "F7" => "\u{f70a}",
        "F8" => "\u{f70b}",
        other => other,
    };
    if key.to_uppercase() != equivalent || actual != required {
        return Err(format!(
            "Expected native {label} {expected}, got {key:?} modifiers {actual:?}"
        ));
    }
    eprintln!("PASS native {label} menu matches {expected}");
    Ok(())
}

pub(super) fn show_menu(editor: &Editor) {
    use crate::ui::popup::{self, Anchor, Item};
    let w = &editor.ui.window;
    let ids = [
        editor.documents[0].id,
        editor.documents[1].id,
        editor.documents[2].id,
    ];
    let sender = editor.sender;
    popup::show(
        Anchor::Control(w.x() + 70, w.y() + 16, 160, 24),
        ["Java", "JavaScript", "JSON"]
            .map(|s| Item::option(s.to_string()))
            .into(),
        None,
        &editor.ui.colors,
        move |i| {
            if let Some(id) = ids.get(i) {
                sender.send(super::Message::Tab(*id))
            }
        },
    );
}

impl Run {
    pub(super) fn git_keys(&mut self, editor: &Editor) -> Result<bool, String> {
        use super::super::accessibility::qa_label;
        let w = &editor.ui.window;
        let git = editor.pages[&editor.document().id]
            .git
            .as_ref()
            .ok_or("Missing Git view")?;
        let f6 = || review_key(w, "\u{f709}", 97, NSEventModifierFlags::Function);
        let row = || {
            git.focused_row()
                .map(|(_, label)| label)
                .ok_or_else(|| "Git row lost focus".to_owned())
        };
        match (git.history, self.review_step) {
            (true, 0) => {
                qa_label(editor, "Git history, ")?;
                review_key(w, "\u{f701}", 125, NSEventModifierFlags::Function)?;
            }
            (true, 1) => {
                if git.qa_commit() != Some(0) || !row()?.contains(", 2 of ") {
                    return Err(format!(
                        "Down should move the cursor without loading the patch, got {:?}",
                        row()
                    ));
                }
                review_key(w, "\r", 36, NSEventModifierFlags::empty())?;
            }
            (true, 2) => {
                if git.qa_commit() != Some(1) {
                    return Err("Return failed to load second commit".into());
                }
                f6()?;
            }
            (true, 3) => {
                qa_label(editor, "Changed files, ")?;
                f6()?;
            }
            (true, 4) => {
                qa_label(editor, "Diff, ")?;
                f6()?;
            }
            (true, 5) => {
                qa_label(editor, "Search history")?;
                f6()?;
            }
            (true, _) => {
                qa_label(editor, "Git history, ")?;
                eprintln!(
                    "PASS keyboard history preview, commit activation, files, diff and query"
                );
                return Ok(true);
            }
            (false, 0) => {
                qa_label(editor, &row()?)?;
                review_key(w, "\u{f72b}", 119, NSEventModifierFlags::Function)?;
            }
            (false, 1) => {
                if !git.qa_staging_guard() {
                    return Err("Stage controls still target the previously opened file".into());
                }
                if !row()?.starts_with("Unstaged, ") {
                    return Err(format!("End missed unstaged file: {:?}", row()));
                }
                f6()?;
            }
            (false, 2) => {
                qa_label(editor, "Diff, ")?;
                f6()?;
            }
            (false, 3) => {
                qa_label(editor, "Commit message")?;
                f6()?;
            }
            (false, 4) => {
                qa_label(editor, "Filter changed files")?;
                f6()?;
            }
            (false, _) => {
                qa_label(editor, "Unstaged, ")?;
                eprintln!("PASS keyboard working tree, diff and message without staging");
                return Ok(true);
            }
        }
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }

    fn pane_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        use super::super::accessibility::qa_label;
        let w = &editor.ui.window;
        let f6 = |reverse| {
            post_key(
                w,
                "\u{f709}",
                97,
                if reverse {
                    NSEventModifierFlags::Function | NSEventModifierFlags::Shift
                } else {
                    NSEventModifierFlags::Function
                },
            )
        };
        let left = || key(w, "\u{f702}", 123, false);
        let right = || key(w, "\u{f703}", 124, false);
        let check = |s| qa_label(editor, s);
        match self.review_step {
            0 => {
                check("Split left, Application.java")?;
                f6(false)?;
            }
            1 => {
                check("Split right, main.rs")?;
                f6(true)?;
            }
            2 => {
                check("Split left, Application.java")?;
                f6(true)?;
            }
            3 => {
                check("Files, Application.java, file")?;
                left()?;
            }
            4 => {
                check("Files, java, folder, expanded")?;
                left()?;
            }
            5 => {
                check("Files, java, folder, collapsed")?;
                right()?;
            }
            6 => {
                check("Files, java, folder, expanded")?;
                right()?;
            }
            7 => {
                check("Files, Application.java, file")?;
                key(w, "\u{1b}", 53, false)?;
            }
            8 => {
                check("Split left, Application.java")?;
                if editor.cursor_position() != 7 || editor.editor_buffer().selection() != Some(0..7)
                {
                    return Err("Moving focus displaced the caret or selection".into());
                }
                f6(true)?;
            }
            9 => {
                check("Files, Application.java, file")?;
                key(w, "\u{f701}", 125, false)?;
            }
            10 => {
                check("Files, CargoService.java, file")?;
                key(w, "\r", 36, false)?;
            }
            11 => {
                if !editor.pending.is_empty() {
                    return Ok(false);
                }
                if editor.document().name != "CargoService.java" || !editor.ui.editor.has_focus() {
                    return Err("Enter failed to open the focused file".into());
                }
                editor.close_split();
                editor.activate(0);
                post_key(
                    &editor.ui.window,
                    "\u{f709}",
                    97,
                    NSEventModifierFlags::Function,
                )?;
            }
            12 => {
                check("Files, Application.java, file")?;
                key(w, "\u{f701}", 125, false)?;
            }
            13 => {
                check("Files, CargoService.java, file")?;
                post_key(
                    w,
                    "\u{f70d}",
                    109,
                    NSEventModifierFlags::Function | NSEventModifierFlags::Shift,
                )?;
            }
            14 => {
                if app::grab().is_none() {
                    return Err("Shift-F10 did not open the file's menu".into());
                }
                key(w, "\u{1b}", 53, false)?;
            }
            15 => {
                check("Files, CargoService.java, file")?;
                if app::grab().is_some() {
                    return Err("Escape left menu active".into());
                }
                key(w, ",", 43, true)?;
            }
            16 => {
                if editor.settings_overlay.is_none() {
                    return Err("Settings failed from Files".into());
                }
                key(w, "\u{1b}", 53, false)?;
            }
            _ => {
                check("Files, CargoService.java, file")?;
                eprintln!(
                    "PASS file action menu and Settings returned keyboard focus to CargoService.java"
                );
                if editor.document().name != "Application.java" {
                    return Err("Arrow key opened a file".into());
                }
                eprintln!(
                    "PASS AppKit F6 and Shift-F6, split selections, folder navigation, Escape and Enter"
                );
                return Ok(true);
            }
        }
        self.review_step += 1;
        self.issued_at = Instant::now();
        Ok(false)
    }

    fn compare_input(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let Some(view) = editor
            .pages
            .get(&editor.document().id)
            .and_then(|p| p.comparison.as_ref())
        else {
            return Ok(false);
        };
        let w = &editor.ui.window;
        let mut left = view.editor(0);
        let mut right = view.editor(1);
        let [a, b] = view
            .source()
            .ids
            .map(|id| &editor.documents.iter().find(|d| d.id == id).unwrap().buffer);
        let start = 6;
        if !native(w)?.isKeyWindow() || !left.visible_r() || !right.visible_r() {
            return Ok(false);
        }
        // A scheduled tick can overtake a posted key while a comparison is
        // being recomputed. Wait for the expected mutation without reposting.
        if self.issued_at.elapsed().as_millis() < 700
            && match self.review_step {
                2 => b.text().starts_with("City: 도쿄"),
                4 => a.text().starts_with("City: 東京"),
                5 => a.text().starts_with("  City: 東京"),
                6 => b.text().starts_with("City: 교토"),
                7 => b.text().starts_with("\tCity: 교토"),
                _ => false,
            }
        {
            return Ok(false);
        }
        match self.review_step {
            0 => {
                left.take_focus().map_err(|e| e.to_string())?;
                left.set_insert_position(start);
                input_text(w, "未確定", true)?;
                if app::compose_state() == 0 || !a.text().starts_with("City: 京都") {
                    return Err(format!(
                        "Compare composition failed. State {}, focus {}, {} bytes",
                        app::compose_state(),
                        left.has_focus(),
                        a.len()
                    ));
                }
                right.take_focus().map_err(|e| e.to_string())?;
                right.set_insert_position(start);
                if app::compose_state() != 0 {
                    return Err("Composition leaked between panes".into());
                }
                b.select(start..start + "교토".len() as i32);
                input_text(w, "도", true)?;
                input_text(w, "도쿄", false)?;
            }
            1 => {
                if !b.text().starts_with("City: 도쿄") || !a.text().starts_with("City: 京都") {
                    return Err(format!(
                        "Wrong Compare input buffers ({} and {} bytes)",
                        a.len(),
                        b.len()
                    ));
                }
                key(w, "z", 6, true)?;
            }
            2 => {
                if !b.text().starts_with("City: 교토")
                    || right.insert_position() != start + "교토".len() as i32
                {
                    return Err(format!(
                        "Compare Undo changed caret or text ({} bytes, caret {})",
                        b.len(),
                        right.insert_position()
                    ));
                }
                left.take_focus().map_err(|e| e.to_string())?;
                a.select(start..start + "京都".len() as i32);
                input_text(w, "とう", true)?;
                input_text(w, "東京", false)?;
                shift_arrow(w, true)?;
                key(w, "\u{f703}", 124, false)?;
            }
            3 => {
                if !a.text().starts_with("City: 東京")
                    || left.insert_position() != start + "東京".len() as i32
                    || a.selection().is_some()
                    || !b.text().starts_with("City: 교토")
                {
                    return Err(format!(
                        "Compare marked input or arrow collapse failed ({} and {} bytes, caret {}, selection {:?})",
                        a.len(),
                        b.len(),
                        left.insert_position(),
                        a.selection()
                    ));
                }
                if view.source().before.flat().unwrap() != a.text()
                    || view.source().after.flat().unwrap() != b.text()
                {
                    return Ok(false);
                }
                eprintln!(
                    "PASS Compare composition isolation, both pane edits, Undo caret, selection collapse and rediff"
                );
                let id = view.source().ids[0];
                let rev = a.revision();
                let pos = left.insert_position();
                editor.change_indent(
                    id,
                    crate::indent::Indent::new(crate::indent::Style::Spaces, 2, 2),
                );
                if left.insert_position() != pos
                    || editor
                        .indent_target()
                        .is_none_or(|(i, _)| editor.documents[i].buffer.revision() != rev)
                {
                    return Err(
                        "Changing Compare indentation moved the cursor or changed text".into(),
                    );
                }
                left.set_insert_position(0);
                key(&editor.ui.window, "\t", 48, false)?;
            }
            4 => {
                if !a.text().starts_with("  City: 東京") || !b.text().starts_with("City: 교토")
                {
                    return Err(format!(
                        "Wrong pane received Tab ({} and {} bytes)",
                        a.len(),
                        b.len()
                    ));
                }
                post_key(w, "\u{19}", 48, NSEventModifierFlags::Shift)?;
            }
            5 => {
                if !a.text().starts_with("City: 東京") || b.indent() != Default::default() {
                    return Err(format!("Compare Shift+Tab failed at {} bytes", a.len()));
                }
                right.take_focus().map_err(|e| e.to_string())?;
                right.set_insert_position(0);
                key(w, "\t", 48, false)?;
            }
            6 => {
                if !b.text().starts_with("\tCity: 교토") {
                    return Err("Compare right tab settings lost".into());
                }
                key(w, "z", 6, true)?;
            }
            _ => {
                if !b.text().starts_with("City: 교토") {
                    return Err("Compare right Undo failed".into());
                }
                if view.source().before.flat().unwrap() != a.text()
                    || view.source().after.flat().unwrap() != b.text()
                {
                    return Ok(false);
                }
                eprintln!("PASS Compare independent tab stops, Shift+Tab and Undo");
                return Ok(true);
            }
        }
        self.issued_at = Instant::now();
        self.review_step += 1;
        Ok(false)
    }

    pub(super) fn keyboard_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        if self.state == "native-ime-fold" {
            const ORIGINAL: &str = "# Day one\n京都\n## Stops\n嵐山\n# Day two\n東京";
            let w = &editor.ui.window;
            let folded = editor.editor_buffer().len() < editor.document().buffer.len();
            if self.review_step <= 2
                && (editor.document().buffer.text() != ORIGINAL
                    || editor.selection() != Some(0..ORIGINAL.len() as i32)
                    || folded != (self.review_step < 2))
            {
                return Err(format!(
                    "Folded IME step {} selection {:?}, folded {folded}",
                    self.review_step,
                    editor.selection()
                ));
            }
            match self.review_step {
                0 => {
                    input_text(w, "きょ", true)?;
                    input_text(w, "", false)?;
                }
                1 | 2 => {
                    if self.review_step == 2 {
                        let hint = editor
                            .ui
                            .fold_guidance()
                            .ok_or("Missing fold review prompt")?;
                        super::super::accessibility::qa_label(
                            editor,
                            &format!("Travel.md. {hint}"),
                        )?;
                    }
                    input_text(w, "きょう", true)?;
                    input_text(w, "今日", false)?;
                }
                3 => {
                    check_input(editor, "今日", "")?;
                    if editor.ui.fold_guidance().is_some()
                        || editor.ui.qa_notice().contains("Fold expanded")
                    {
                        return Err("Fold review prompt remained after the edit".into());
                    }
                    eprintln!("PASS folded edit guidance cleared on commit");
                    editor.action(Action::Undo);
                }
                _ => {
                    if editor.document().buffer.text() != ORIGINAL {
                        return Err("Composed replacement could not be undone".into());
                    }
                    eprintln!("PASS folded input cancellation, review, commit and Undo");
                    return Ok(true);
                }
            }
            self.review_step += 1;
            self.issued_at = Instant::now();
            return Ok(false);
        }
        if self.state == "native-ime-compare" {
            return self.compare_input(editor);
        }
        if self.state == "native-panes" {
            return self.pane_step(editor);
        }
        let w = &editor.ui.window;
        self.issued_at = Instant::now();
        self.state = match self.state.as_str() {
            "native-popup" => {
                if editor.active!=0 || app::grab().is_some(){return Err(format!("Down and Return chose tab {} instead of the first",editor.active))}
                show_menu(editor);
                key(w,"j",38,false)?;
                key(w,"s",1,false)?;
                key(w,"o",31,false)?;
                key(w,"n",45,false)?;
                key(w,"\r",36,false)?;
                "native-popup-typed"
            }
            "native-popup-typed" => {
                if editor.active!=2 || app::grab().is_some() {return Err(format!("JSON typeahead chose tab {}",editor.active))}
                show_menu(editor);
                key(w,"\u{1b}",53,false)?;
                "native-popup-canceled"
            }
            "native-popup-canceled" => {
                if editor.active!=2 || app::grab().is_some() || !editor.ui.editor.has_focus() {return Err("Escape failed to restore picker focus".into())}
                eprintln!("PASS AppKit Down, Return, JSON prefix navigation, Escape and focus restoration");
                return Ok(true)
            }
            "native-menu" => {
                check_quick_open_key("⌘P")?;
                key(w, "\u{f701}", 125, false)?;
                key(w, "\r", 36, false)?;
                "native-remapped"
            }
            "native-remapped" => {
                use crate::actions::Action;
                let hint = Action::QuickOpen.hint(editor.ui.profile.get());
                if hint == "⌘P" {
                    return Err("Choosing a free binding did not change the shortcut".into());
                }
                check_quick_open_key(hint)?;
                editor.action(Action::Remap);
                editor.ui.palette_input.set_value("Quick Open");
                editor.refresh_palette(true);
                editor.pick_palette(0);
                key(&editor.ui.window, "\r", 36, false)?;
                "native-reset"
            }
            "native-reset" => {
                check_quick_open_key("⌘P")?;
                key(w, "p", 35, true)?;
                "native-keys"
            }
            "native-multiple" => {
                if editor.document().buffer.text() != "ab\ncd\nef" {
                    return Err(format!("Multi-cursor Backspace got {} bytes",editor.document().buffer.len()));
                }
                key(w, "z", 6, true)?;
                "native-multiple-undo"
            }
            "native-multiple-undo" => {
                if editor.document().buffer.text() != "a👩🏽‍💻b\ncक्षd\ne🇮🇳f" {
                    return Err("Multi-cursor Undo failed to restore joined characters".into());
                }
                eprintln!("PASS vertical cursors, Backspace and Undo for emoji, conjuncts and flags");
                return Ok(true);
            }
            "native-text" => {
                if editor.document().buffer.text() != "start e\u{301}क्ष " {
                    return Err(format!("Backspace split joined emoji, got {} bytes",editor.document().buffer.len()));
                }
                key(w, "\u{f702}", 123, false)?;
                key(w, "\u{f702}", 123, false)?;
                "native-left"
            }
            "native-left" => {
                if editor.ui.editor.insert_position() != "start e\u{301}".len() as i32 {
                    return Err(format!("Left did not skip the conjunct, offset {}",editor.ui.editor.insert_position()));
                }
                key(w, "\u{f728}", 117, false)?;
                "native-delete"
            }
            "native-delete" => {
                if editor.document().buffer.text() != "start e\u{301} " {
                    return Err(format!("Forward delete split Indic conjunct, got {} bytes",editor.document().buffer.len()));
                }
                key(w, "z", 6, true)?;
                "native-undo"
            }
            "native-undo" => {
                if editor.document().buffer.text() != "start e\u{301}क्ष " {
                    return Err(format!("Undo did not restore the deleted cluster, got {} bytes",editor.document().buffer.len()));
                }
                if editor.ui.editor.insert_position()!="start e\u{301}क्ष".len() as i32 {
                    return Err(format!("Undo lost caret, got {}",editor.ui.editor.insert_position()));
                }
                eprintln!("PASS AppKit Backspace, Left, Delete and Undo preserve joined emoji and Indic conjuncts");
                return Ok(true);
            }
            "native-select" => {
                let b=&editor.document().buffer;
                if b.selection().map(|r|b.range(r)).as_deref()!=Some("क्ष👩🏽‍💻") {
                    return Err(format!("Shift-Left split a grapheme or lost the anchor {:?}",b.selection()));
                }
                shift_arrow(w,false)?;
                "native-contract"
            }
            "native-contract" => {
                let b=&editor.document().buffer;
                if b.selection().map(|r|b.range(r)).as_deref()!=Some("👩🏽‍💻"){
                    return Err("Shift-Right did not contract the selection".into());
                }
                shift_arrow(w,false)?;
                shift_arrow(w,false)?;
                "native-cross"
            }
            "native-cross" => {
                let b=&editor.document().buffer;
                if b.selection().map(|r|b.range(r)).as_deref()!=Some("X"){
                    return Err("Shift-Right did not cross the anchor".into());
                }
                for _ in 0..4{shift_arrow(w,true)?;}
                "native-anchor"
            }
            "native-anchor" => {
                let b=&editor.document().buffer;
                if b.selection().map(|r|b.range(r)).as_deref()!=Some("e\u{301}क्ष👩🏽‍💻"){
                    return Err("Combined accent, conjunct and emoji selection failed".into());
                }
                key(w,"\u{f703}",124,false)?;
                "native-collapse-right"
            }
            "native-collapse-right" => {
                let end=editor.document().buffer.len()-1;
                if editor.ui.editor.insert_position()!=end || editor.document().buffer.selection().is_some() {
                    return Err(format!("Right did not collapse at the selection end {end}, got {}",editor.ui.editor.insert_position()));
                }
                key(w,"\u{f702}",123,false)?;
                shift_arrow(w,false)?;
                key(w,"\u{f702}",123,false)?;
                "native-collapse-left"
            }
            "native-collapse-left" => {
                let start=editor.document().buffer.len()-"👩🏽‍💻X".len() as i32;
                if editor.ui.editor.insert_position()!=start || editor.document().buffer.selection().is_some() {
                    return Err(format!("Left did not collapse at the selection start {start}, got {}",editor.ui.editor.insert_position()));
                }
                shift_arrow(w,false)?;
                "native-collapse-done"
            }
            "native-collapse-done" => {
                let b=&editor.document().buffer;
                if b.selection().map(|r|b.range(r)).as_deref()!=Some("👩🏽‍💻"){
                    return Err("Selection after collapse lost its anchor".into());
                }
                eprintln!("PASS Shift+arrows extend, contract, cross anchor and preserve full graphemes");
                eprintln!("PASS bare arrows collapse either selection direction at whole graphemes");
                return Ok(true)
            }
            "native-ime-multi" => {
                input_text(w, "と", true)?;
                input_text(w, "とうきょう", true)?;
                "native-ime-multi-commit"
            }
            "native-ime-multi-commit" => {
                check_input(editor,"A: \nB: \nC: ","とうきょう")?;
                input_text(w,"東京",false)?;
                "native-ime-multi-done"
            }
            "native-ime-multi-done" => {
                check_input(editor,"A: 東京\nB: 東京\nC: 東京","")?;
                key(w,"z",6,true)?;
                "native-ime-multi-undo"
            }
            "native-ime-multi-undo" => {
                check_input(editor,"A: \nB: \nC: ","")?;
                editor.action(Action::Redo);
                "native-ime-multi-redo"
            }
            "native-ime-multi-redo" => {
                check_input(editor,"A: 東京\nB: 東京\nC: 東京","")?;
                eprintln!("PASS one committed conversion at three cursors, single Undo and Redo");
                return Ok(true);
            }
            "native-ime" => {
                input_text(w, "記録 ", false)?;
                input_text(w, "に", true)?;
                "native-ime-mark"
            }
            "native-ime-mark" => {
                check_input(editor, "記録 ", "に")?;
                input_text(w, "にほん", true)?;
                "native-ime-convert"
            }
            "native-ime-convert" => {
                check_input(editor, "記録 ", "にほん")?;
                input_text(w, "日本", false)?;
                "native-ime-commit"
            }
            "native-ime-commit" => {
                check_input(editor, "記録 日本", "")?;
                editor.document().buffer.select("記録 ".len() as i32 .. editor.document().buffer.len());
                input_text(w,"어",true)?;
                input_text(w,"언",true)?;
                input_text(w,"",false)?;
                "native-ime-cancel"
            }
            "native-ime-cancel" => {
                if editor.document().buffer.text()!="記録 日本" || editor.selection()!=Some("記録 ".len() as i32..editor.document().buffer.len()) {
                    return Err(format!("Cancel changed the document or selection at {} bytes {:?} state {}",editor.document().buffer.len(), editor.selection(),app::compose_state()));
                }
                input_text(w,"어",true)?;
                input_text(w,"언",true)?;
                input_text(w,"언어",false)?;
                "native-ime-done"
            }
            "native-ime-done" => {
                check_input(editor, "記録 언어", "")?;
                key(w,"z",6,true)?;
                "native-ime-undo"
            }
            "native-ime-undo" => {
                check_input(editor, "記録 日本", "")?;
                editor.action(Action::Redo);
                "native-ime-redo"
            }
            "native-ime-redo" => {
                check_input(editor, "記録 언어", "")?;
                eprintln!("PASS AppKit marked Japanese and Korean text, replacement, cancellation, commit, Undo and Redo");
                input_text(w,"にほんご",true)?;
                "native-ime-preview"
            }
            "native-ime-preview" => {
                check_input(editor, "記録 언어", "にほんご")?;
                return Ok(true);
            }
            "native-settings" => {
                if editor.settings_overlay.is_none(){return Err("Command-comma did not open Settings".into());}
                key(w,"\u{f701}",125,false)?;
                "native-settings-nav"
            }
            "native-settings-nav" => {
                expect_focus("Editor")?;
                key(w,"\t",48,false)?;
                "native-settings-first"
            }
            "native-settings-first" => {
                expect_focus("Word wrap")?;
                key(w,"\t",48,false)?;
                "native-settings-indent"
            }
            "native-settings-indent" => {
                expect_focus("Auto indentation")?;
                key(w," ",49,false)?;
                "native-settings-toggle"
            }
            "native-settings-toggle" => {
                if editor.auto_indent==self.tested_key || editor.settings_overlay.is_none(){
                    return Err("Space did not toggle Auto indentation in place".into());
                }
                super::super::accessibility::qa_toggle(editor)?;
                post_key(w,"\t",48,NSEventModifierFlags::Shift)?;
                "native-settings-reverse"
            }
            "native-settings-reverse" => {
                expect_focus("Word wrap")?;
                for _ in 0..3 { post_key(w,"\t",48,NSEventModifierFlags::Shift)?; }
                "native-settings-last"
            }
            "native-settings-last" => {
                expect_focus("Visible whitespace")?;
                key(w,"\t",48,false)?;
                "native-settings-close"
            }
            "native-settings-close" => {
                expect_focus("Close settings")?;
                key(w, "\u{1b}", 53, false)?;
                "native-settings-return"
            }
            "native-settings-return" => {
                if editor.settings_overlay.is_some() || !editor.ui.editor.has_focus() {
                    return Err("Escape did not restore keyboard focus after Settings".into());
                }
                eprintln!("PASS Settings shortcut, section navigation, Tab, Space, Shift-Tab and Escape");
                key(w, "\u{1b}", 53, false)?;
                "native-settings-escape"
            }
            "native-settings-escape" => {
                if !editor.ui.window.shown() || !editor.ui.editor.has_focus() {
                    return Err("A second Escape closed or unfocused the editor".into());
                }
                eprintln!("PASS repeated Escape kept the editor open and focused");
                return Ok(true)
            }
            "native-keys" => {
                if !editor.ui.palette_input.has_focus() {
                    return Err("Command-P did not focus Quick Open".into());
                }
                key(w, "\u{1b}", 53, false)?;
                "native-return"
            }
            "native-return" => {
                if !editor.ui.editor.has_focus() || editor.ui.palette_input.visible_r() {
                    return Err("Escape did not restore editor focus".into());
                }
                eprintln!("PASS Command-P and Escape returned keyboard focus to the editor");
                key(w, "p", 35, true)?;
                "native-query"
            }
            "native-query" => {
                if !editor.ui.palette_input.has_focus() {
                    return Err("Could not reopen Quick Open".into());
                }
                for (text, code) in [("i", 34), ("n", 45), ("d", 2), ("e", 14), ("x", 7)] {
                    key(w, text, code, false)?;
                }
                "native-pick"
            }
            "native-pick" => {
                if editor.ui.palette_input.value() != "index" {
                    return Err("Quick Open did not receive the query".into());
                }
                key(w, "\r", 36, false)?;
                "native-opened"
            }
            "native-opened" => {
                if editor.document().name != "index.jsp" || !editor.ui.editor.has_focus() {
                    return Err(format!(
                        "Expected index.jsp and editor focus, got {} / {}",
                        editor.document().name,
                        editor.ui.editor.has_focus()
                    ));
                }
                eprintln!("PASS Command-P, type index, Return opened index.jsp with editor focus");
                return Ok(true);
            }
            _ => return Err("Unknown keyboard test".into()),
        }
        .into();
        Ok(false)
    }

    pub(crate) fn measure_key(&mut self, editor: &Editor) -> Result<bool, String> {
        match &mut self.timing {
            Some(timing) => timing.check(editor),
            None => Ok(false),
        }
    }
}

pub(super) struct Typing {
    posted: Instant,
    length: i32,
    samples: Vec<f64>,
    localized: usize,
    ligatures: bool,
    local_queue: bool,
    dispatched: std::rc::Rc<std::cell::Cell<Option<(Instant, Instant)>>>,
}

impl Typing {
    pub(super) fn start(editor: &Editor, local_queue: bool) -> Result<Self, String> {
        if local_queue != background() {
            return Err("Toolkit queue tests require an inactive window. AppKit queue tests require an attended window.".into());
        }
        let mut tracking = Self {
            posted: Instant::now(),
            length: editor.document().buffer.len(),
            samples: Vec::with_capacity(45),
            localized: 0,
            local_queue,
            dispatched: Default::default(),
            ligatures: editor.preferences.ligatures.get(),
        };
        tracking.post(editor)?;
        Ok(tracking)
    }
    fn stroke(&self) -> (&'static str, u16) {
        if self.ligatures {
            // Exercise changes to the preceding glyph when a pair forms.
            let keys = [
                ("-", 27),
                (">", 47),
                (" ", 49),
                ("=", 24),
                ("=", 24),
                (" ", 49),
            ];
            keys[self.samples.len() % keys.len()]
        } else {
            ("a", 0)
        }
    }
    fn post(&mut self, editor: &Editor) -> Result<(), String> {
        let (ch, code) = self.stroke();
        self.posted = Instant::now();
        if self.local_queue {
            let window = editor.ui.window.clone();
            // Enter the ordinary wait, dispatch, update and accessibility
            // pass. No system keyboard events or first-responder changes.
            let dispatch = self.dispatched.clone();
            fltk::app::awake_callback(move || {
                let start = Instant::now();
                if let Err(e) = printable(&window, ch) {
                    eprintln!("Local keyboard dispatch failed: {e}");
                }
                dispatch.set(Some((start, Instant::now())));
            });
            return Ok(());
        }
        key(&editor.ui.window, ch, code, false)
    }
    fn check(&mut self, editor: &Editor) -> Result<bool, String> {
        let doc = editor.document();
        let end = doc.buffer.len();
        if end == self.length {
            if self.posted.elapsed().as_secs() > 1 {
                return Err("No insertion received".into());
            }
            return Ok(false);
        }
        let damage = editor.ui.editor.damage_type();
        if damage.contains(fltk::enums::Damage::Scroll)
            && !damage.contains(fltk::enums::Damage::All)
        {
            self.localized += 1;
        }
        let window_damage = editor.ui.window.damage_type().bits();
        let before_draw = Instant::now();
        app::flush();
        let end_frame = Instant::now();
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.;
        let elapsed = ms(self.posted, end_frame);
        if let Some((start, finish)) = self.dispatched.take() {
            eprintln!(
                "frame {} wait {:.3} input {:.3} update {:.3} flush {:.3} total {elapsed:.3} window {window_damage}",
                self.samples.len() + 1,
                ms(self.posted, start),
                ms(start, finish),
                ms(finish, before_draw),
                ms(before_draw, end_frame)
            );
        }
        if end != self.length + 1
            || doc.buffer.range(end - 1..end) != self.stroke().0
            || editor.ui.editor.insert_position() != end
        {
            return Err("Queued key did not append exactly one character".into());
        }
        self.length = end;
        self.samples.push(elapsed);
        if self.samples.len() < 45 {
            self.post(editor)?;
            return Ok(false);
        }
        Run::check_repaint(editor, "typing")?;
        if self.localized == 0 {
            return Err("All keyboard events required full widget redraws".into());
        }
        eprintln!("PASS {}/45 localized edits", self.localized);
        let times = &mut self.samples[5..];
        times.sort_by(f64::total_cmp);
        eprintln!(
            "PASS {} queue through editor flush, 40 samples, median {:.3} ms, p95 {:.3} ms",
            if self.local_queue {
                "Toolkit"
            } else {
                "AppKit"
            },
            times[20],
            times[37]
        );
        Ok(true)
    }
}

impl Run {
    pub(super) fn editing_step(&mut self, editor: &mut Editor) -> Result<bool, String> {
        let check = |expected: &str| {
            let actual = editor.document().buffer.text();
            if actual == expected {
                Ok(())
            } else {
                Err(format!(
                    "Editing step {} expected {} bytes, found {} bytes",
                    self.review_step,
                    expected.len(),
                    actual.len()
                ))
            }
        };
        let suite = "if name == '#':  # allow a literal hash";
        let markup = "  <h1>किताब</h1>\n  <p>雪</p>";
        let json = "{\"a\":[1]}";
        match self.review_step {
            0 => {
                if !editor.auto_indent {
                    editor.action(Action::ToggleIndent);
                }
                if !editor.pair_brackets {
                    editor.action(Action::TogglePairing);
                }
                editor.open_draft("example.py".into(), suite);
                editor.move_cursor(suite.len() as i32);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            1 => {
                check(&format!("{suite}\n    "))?;
                key(&editor.ui.window, "z", 6, true)?;
            }
            2 => {
                check(suite)?;
                editor.open_draft("blocks.rs".into(), "{ }\n    []");
                editor.set_multicursor(vec![1..1, 9..9], None);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            3 => {
                check("{\n     }\n    [\n        \n    ]")?;
                key(&editor.ui.window, "z", 6, true)?;
            }
            4 => {
                check("{ }\n    []")?;
                editor.open_draft("labels.js".into(), "नमस्ते 雪");
                let n = editor.document().buffer.len();
                editor.set_multicursor(vec![0..n - 4, n - 3..n], None);
                key(&editor.ui.window, "`", 50, false)?;
            }
            5 => {
                check("`नमस्ते` `雪`")?;
                let old = editor.cursor_position();
                if old != editor.document().buffer.len() - 1 {
                    return Err("Wrapped text lost primary caret".into());
                }
                key(&editor.ui.window, "`", 50, false)?;
            }
            6 => {
                check("`नमस्ते` `雪`")?;
                if editor.cursor_position() != editor.document().buffer.len() {
                    return Err("Closing character did not advance".into());
                }
                key(&editor.ui.window, "z", 6, true)?;
            }
            7 => {
                check("नमस्ते 雪")?;
                eprintln!(
                    "PASS AppKit Python suite, per-caret indentation, Unicode wrapping, skip and undo"
                );
                editor.open_draft("page.html".into(), markup);
                editor.select(0..markup.len() as i32);
                key(&editor.ui.window, "/", 44, true)?;
            }
            8 => {
                check("  <!-- <h1>किताब</h1>\n  <p>雪</p> -->")?;
                key(&editor.ui.window, "/", 44, true)?;
            }
            9 => {
                check(markup)?;
                editor.open_draft("sample.rs".into(), "&");
                editor.move_cursor(1);
                key(&editor.ui.window, "'", 39, false)?;
            }
            10 => {
                check("&'")?;
                editor.action(Action::TogglePairing);
                key(&editor.ui.window, "[", 33, false)?;
            }
            11 => {
                check("&'[")?;
                eprintln!("PASS AppKit Toggle Comment, Rust lifetime and disabled pairing");
                editor.open_draft("records.json".into(), &format!("Before {json} after"));
                editor.select(7..7 + json.len() as i32);
                editor.command_palette();
                editor.ui.palette_input.set_value("format");
                editor.refresh_palette(true);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            12 => {
                if editor.tool_running {
                    return Ok(false);
                }
                check("Before {\n  \"a\": [\n    1\n  ]\n} after")?;
                key(&editor.ui.window, "z", 6, true)?;
            }
            13 => {
                check(&format!("Before {json} after"))?;
                editor.open_draft("value.json".into(), json);
                editor.action(Action::FormatSelection);
                if editor.tool_running {
                    return Err("Empty selection formatted whole document".into());
                }
                editor.select(1..2);
                editor.action(Action::FormatDocument);
            }
            14 => {
                if editor.tool_running {
                    return Ok(false);
                }
                check("{\n  \"a\": [\n    1\n  ]\n}")?;
                eprintln!("PASS local format scope, empty selection guard and undo");
                editor.open_draft("query.sql".into(), "select city from orders");
                editor.command_palette();
                editor.ui.palette_input.set_value("format");
                editor.refresh_palette(true);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            15 => {
                if editor.tool_running {
                    return Ok(false);
                }
                let sql = "select city from orders";
                let crate::tools::Output::Replace(expected) =
                    crate::tools::transform(crate::tools::Tool::SqlFormat, sql)?
                else {
                    return Err("No expected SQL".into());
                };
                if expected == sql {
                    return Err("SQL fixture did not need formatting".into());
                }
                check(&expected)?;
                eprintln!("PASS Return on format follows selection and language");
                editor.open_draft("spaces.rs".into(), "fn main() {}\n雪\nlast");
                editor.move_cursor(11);
                editor.select(0..17);
                app::flush();
                click(&editor.ui.window, editor.ui.qa_indent_button())?;
            }
            16 => {
                if !editor.ui.palette_input.visible_r() {
                    return Err("Status bar did not open the indentation picker".into());
                }
                editor.ui.palette_input.set_value("Spaces: 2");
                editor.refresh_palette(true);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            17 => {
                let doc = editor.document();
                if doc.buffer.indent()
                    != crate::indent::Indent::new(crate::indent::Style::Spaces, 2, 2)
                    || editor.cursor_position() != 11
                    || editor.selection() != Some(0..17)
                    || doc.buffer.revision() != 0
                    || !editor.ui.editor.has_focus()
                {
                    return Err(format!(
                        "Reflow disturbed text, caret, focus or selection {:?}, {} {:?} {} {}",
                        doc.buffer.indent(),
                        editor.cursor_position(),
                        editor.selection(),
                        doc.buffer.revision(),
                        editor.ui.editor.has_focus()
                    ));
                }
                key(&editor.ui.window, "\t", 48, false)?;
            }
            18 => {
                check("  fn main() {}\n  雪\nlast")?;
                if editor.selection() != Some(0..21) {
                    return Err(format!("Selection shifted {:?}", editor.selection()));
                }
                post_key(&editor.ui.window, "\u{19}", 48, NSEventModifierFlags::Shift)?;
            }
            19 => {
                check("fn main() {}\n雪\nlast")?;
                if editor.selection() != Some(0..17) {
                    return Err("Outdent lost selection".into());
                }
                key(&editor.ui.window, "z", 6, true)?;
            }
            20 => {
                check("  fn main() {}\n  雪\nlast")?;
                editor.unselect();
                editor.move_cursor(13);
                key(&editor.ui.window, "\r", 36, false)?;
            }
            21 => {
                check("  fn main() {\n    \n  }\n  雪\nlast")?;
                let snapshot = serde_json::to_vec(&editor.document().snapshot()).unwrap();
                let restored = crate::document::Document::recover(
                    129,
                    serde_json::from_slice(&snapshot).unwrap(),
                )
                .map_err(|e| e.to_string())?;
                if restored.buffer.indent() != editor.document().buffer.indent()
                    || restored.buffer.text() != editor.document().buffer.text()
                {
                    return Err("Draft restoration lost indentation or text".into());
                }
                editor.set_multicursor(vec![1..1, 7..7], None);
                key(&editor.ui.window, "\t", 48, false)?;
            }
            22 => {
                check("   fn ma in() {\n    \n  }\n  雪\nlast")?;
                post_key(&editor.ui.window, "\u{19}", 48, NSEventModifierFlags::Shift)?;
            }
            23 => {
                check("  fn ma in() {\n    \n  }\n  雪\nlast")?;
                eprintln!(
                    "PASS status picker, tab stops, row selection, recovery, multiple cursors and undo"
                );
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = dir.path().join("nested.rs");
                std::fs::write(
                    dir.path().join(".editorconfig"),
                    "root = true\n[*.rs]\nindent_style=space\nindent_size=2\ntab_width=8\n",
                )
                .map_err(|e| e.to_string())?;
                std::fs::write(
                    &path,
                    format!("\tlet a = \"{}\";\n", "x".repeat(230)).repeat(220),
                )
                .map_err(|e| e.to_string())?;
                self.scratch = Some(dir);
                editor.open(path);
            }
            24 => {
                if !editor.pending.is_empty() {
                    return Ok(false);
                }
                if editor.document().name != "nested.rs"
                    || editor.document().dirty()
                    || editor.document().buffer.indent()
                        != crate::indent::Indent::new(crate::indent::Style::Spaces, 2, 8)
                {
                    return Err("Loading a clean file did not apply its EditorConfig".into());
                }
                let pos = editor.document().buffer.start_of_line(85) + 64;
                editor.move_cursor(pos);
                editor.select(pos..pos + 6);
                editor.document().buffer.set_bookmarks(vec![4, 63, 140]);
                app::flush();
                crate::motion::scroll_to(&mut editor.ui.editor, 81, 128);
            }
            25 => {
                let pos = editor.document().buffer.start_of_line(85) + 64;
                let y = editor.ui.editor.get_absolute_top_line_number();
                let x = crate::appearance::text_scrollbars(&editor.ui.editor).unwrap()[0].value();
                editor.change_indent(
                    editor.document().id,
                    crate::indent::Indent::new(crate::indent::Style::Tabs, 4, 4),
                );
                app::flush();
                let after = editor.ui.editor.get_absolute_top_line_number();
                let across =
                    crate::appearance::text_scrollbars(&editor.ui.editor).unwrap()[0].value();
                if y != after
                    || x != across
                    || y < 60
                    || x < 20.
                    || editor.document().dirty()
                    || editor.document().buffer.revision() != 0
                    || editor.document().buffer.bookmarks() != [4, 63, 140]
                    || editor.cursor_position() != pos
                    || editor.selection() != Some(pos..pos + 6)
                {
                    return Err(format!(
                        "Changing tab stops moved the viewport ({x}, {y}) to ({across}, {after}) or changed a clean document"
                    ));
                }
                eprintln!(
                    "PASS EditorConfig open, independent step and width, scroll, bookmarks and clean state"
                );
                return Ok(true);
            }
            _ => unreachable!(),
        }
        self.review_step += 1;
        Ok(false)
    }
}

// Target only this invisible client's content view. The menu host is inert,
// so tests select by displayed label then exercise the normal action callback.
thread_local! {
    static NEXT_ITEM: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

pub(super) fn select_menu_item(name: &'static str) {
    NEXT_ITEM.set(Some(name));
}

pub(crate) fn take_menu_item() -> Option<&'static str> {
    NEXT_ITEM.take()
}

pub(super) fn control_click(window: &Window, point: (i32, i32)) -> Result<(), String> {
    for ty in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
        preview_pointer(window, point, ty, 1, NSEventModifierFlags::Control)?;
    }
    Ok(())
}

// Start near an edge of the grip, then reverse direction within a
// single event burst. The last coordinates arrive only on release.
pub(super) fn resize_gesture(
    window: &Window,
    left: &fltk::text::TextEditor,
    compare: bool,
    dx: i32,
) -> Result<(), String> {
    let x = left.x() + left.w() + if compare { 6 } else { 2 };
    let y = if compare {
        left.y() - 16
    } else {
        left.y() + left.h() / 2
    };
    let count = if dx == 0 { 2 } else { 1 };
    client_pointer(window, (x, y), NSEventType::LeftMouseDown, count)?;
    if dx != 0 {
        for shift in [-dx / 3, dx / 4, dx / 2] {
            client_pointer(window, (x + shift, y), NSEventType::LeftMouseDragged, 1)?;
        }
    }
    client_pointer(window, (x + dx, y), NSEventType::LeftMouseUp, count)
}

pub(super) fn client_pointer(
    window: &Window,
    point: (i32, i32),
    ty: NSEventType,
    clicks: isize,
) -> Result<(), String> {
    preview_pointer(window, point, ty, clicks, NSEventModifierFlags::empty())
}

fn preview_pointer(
    window: &Window,
    (x, y): (i32, i32),
    ty: NSEventType,
    clicks: isize,
    flags: NSEventModifierFlags,
) -> Result<(), String> {
    if !(0..window.w()).contains(&x) || !(0..window.h()).contains(&y) {
        return Err("Pointer outside test client".into());
    }
    let point = NSPoint::new(f64::from(x), f64::from(window.h() - y));
    let win = native(window)?;
    check_inactive(win)?;
    let view = win.contentView().ok_or("Missing inactive client")?;
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        ty, point, flags, 0., win.windowNumber(), None, 0, clicks, 1.
    ).ok_or("Cannot construct test event")?;
    TEST_POINT.set(Some((x, y)));
    match ty {
        NSEventType::LeftMouseDragged => view.mouseDragged(&event),
        NSEventType::LeftMouseDown => view.mouseDown(&event),
        NSEventType::LeftMouseUp => view.mouseUp(&event),
        _ => unreachable!(),
    }
    TEST_POINT.set(None);
    Ok(())
}
