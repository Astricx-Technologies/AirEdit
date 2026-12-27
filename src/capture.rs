//! Optional system shortcut. No listener is created until the user opts in.
use crate::actions::Message;
use fltk::app;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};

pub(crate) const OPENING_HINT: &str = "Opening Scratchpad… · Esc to cancel";
pub(crate) const RETURN_HINT: &str = "Scratchpad · Esc to save and return";

pub const KEYS: [char; 3] = ['N', 'J', 'M'];
pub(crate) fn chord(key: char) -> Result<HotKey, String> {
    let code = match key {
        'N' => Code::KeyN,
        'J' => Code::KeyJ,
        'M' => Code::KeyM,
        _ => return Err("Unknown capture key.".into()),
    };
    let primary = if cfg!(target_os = "macos") {
        Modifiers::SUPER
    } else {
        Modifiers::CONTROL | Modifiers::SHIFT
    };
    Ok(HotKey::new(Some(primary | Modifiers::ALT), code))
}
pub fn label(key: char) -> &'static str {
    static LABELS: std::sync::LazyLock<[String; KEYS.len()]> = std::sync::LazyLock::new(|| {
        KEYS.map(|letter| {
            if cfg!(target_os = "macos") {
                format!("⌥⌘{letter}")
            } else {
                format!("Ctrl+Alt+Shift+{letter}")
            }
        })
    });
    KEYS.iter()
        .position(|k| *k == key)
        .map_or("", |index| LABELS[index].as_str())
}

#[derive(Default)]
pub struct Capture {
    manager: Option<GlobalHotKeyManager>,
    pub key: Option<char>,
    // A key occupied at startup remains the saved preference until
    // the user changes it. Only a successfully registered key can fire.
    pub unavailable: Option<char>,
    pub previous_tab: Option<u64>,
    // No target until the actual primary note has been loaded and focused.
    pub target: Option<u64>,
    pub generation: u64,
    pub previous_app: Option<platform::Target>,
}
impl Capture {
    pub fn preferred(&self) -> Option<char> {
        self.key.or(self.unavailable)
    }
    pub fn configure(
        &mut self,
        sender: app::Sender<Message>,
        key: Option<char>,
    ) -> Result<(), String> {
        if self.key == key {
            self.unavailable = None;
            return Ok(());
        }
        let next = key.map(chord).transpose()?;
        if self.manager.is_none() {
            let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() == HotKeyState::Pressed {
                    sender.send(Message::Capture(event.id()))
                }
            }));
            self.manager = Some(manager);
        }
        let m = self.manager.as_ref().unwrap();
        if let Some(h) = next {
            m.register(h)
                .map_err(|e| format!("Shortcut unavailable. {e}"))?
        }
        if let Some(old) = self.key
            && let Err(e) = m.unregister(chord(old)?)
        {
            if let Some(h) = next {
                let _ = m.unregister(h);
            }
            return Err(e.to_string());
        }
        self.key = key;
        self.unavailable = None;
        Ok(())
    }
    pub fn matches(&self, id: u32) -> bool {
        self.key
            .and_then(|c| chord(c).ok())
            .is_some_and(|h| h.id() == id)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(manager) = &self.manager
            && let Some(key) = self.key
            && let Ok(h) = chord(key)
        {
            let _ = manager.unregister(h);
        }
    }
}
#[cfg(target_os = "macos")]
pub mod platform {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
    pub type Target = objc2::rc::Retained<NSRunningApplication>;
    pub fn remember() -> Option<Target> {
        #[cfg(feature = "desktop-qa")]
        if crate::editor::visual_qa::native::background() {
            return None;
        }
        NSWorkspace::sharedWorkspace().frontmostApplication()
    }
    pub fn is_editor(target: &Target, _window: &fltk::window::Window) -> bool {
        target == &NSRunningApplication::currentApplication()
    }
    pub fn activate() {
        NSRunningApplication::currentApplication()
            .activateWithOptions(NSApplicationActivationOptions::empty());
    }
    pub fn restore(target: Target, _window: &fltk::window::Window) -> bool {
        // A save can finish after the user has already switched applications.
        !NSRunningApplication::currentApplication().isActive()
            || target.activateWithOptions(NSApplicationActivationOptions::empty())
    }
}
#[cfg(windows)]
pub mod platform {
    pub type Target = isize;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> Target;
        fn SetForegroundWindow(w: Target) -> i32;
    }
    pub fn remember() -> Option<Target> {
        let w = unsafe { GetForegroundWindow() };
        (w != 0).then_some(w)
    }
    pub fn is_editor(w: &Target, window: &fltk::window::Window) -> bool {
        use fltk::prelude::WindowExt;
        window.shown() && *w == window.raw_handle() as Target
    }
    pub fn restore(w: Target, window: &fltk::window::Window) -> bool {
        if !remember().is_some_and(|id| is_editor(&id, window)) {
            return true;
        }
        unsafe { SetForegroundWindow(w) != 0 }
    }
}
#[cfg(target_os = "linux")]
pub mod platform {
    use fltk::prelude::WindowExt;
    use x11rb::{connection::Connection, protocol::xproto::*};

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Target {
        Managed(Window, Atom),
        Direct(Window),
    }

    // XGetInputFocus can return a child widget inside another application.
    // Ask the window manager for the top-level client it can actually raise.
    fn current(c: &impl Connection, root: Window) -> Option<Target> {
        let atom = c
            .intern_atom(true, b"_NET_ACTIVE_WINDOW")
            .ok()?
            .reply()
            .ok()?
            .atom;
        if atom != x11rb::NONE {
            let prop = c
                .get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
                .ok()?
                .reply()
                .ok()?;
            if let Some(id) = prop.value32().and_then(|mut values| values.next()) {
                return (id > 1).then_some(Target::Managed(id, atom));
            }
        }
        let id = c.get_input_focus().ok()?.reply().ok()?.focus;
        (id > 1).then_some(Target::Direct(id))
    }

    pub fn remember() -> Option<Target> {
        let (c, screen) = x11rb::connect(None).ok()?;
        current(&c, c.setup().roots[screen].root)
    }

    pub fn is_editor(target: &Target, window: &fltk::window::Window) -> bool {
        let (Target::Managed(w, _) | Target::Direct(w)) = target;
        window.shown() && *w == window.raw_handle() as Window
    }

    pub fn restore(target: Target, window: &fltk::window::Window) -> bool {
        if !window.shown() {
            return true;
        }
        let Ok((c, screen)) = x11rb::connect(None) else {
            return false;
        };
        let root = c.setup().roots[screen].root;
        // Never reclaim focus if the user moved elsewhere during autosave.
        if !current(&c, root).is_some_and(|id| is_editor(&id, window)) {
            return true;
        }
        let (w, atom) = match target {
            Target::Managed(w, atom) => (w, atom),
            // No EWMH support. Keep the direct focus path for bare X servers.
            Target::Direct(w) => {
                return c
                    .set_input_focus(InputFocus::PARENT, w, x11rb::CURRENT_TIME)
                    .is_ok_and(|request| request.check().is_ok());
            }
        };
        let owner = window.raw_handle() as Window;
        if w == owner {
            return true;
        }
        if !c
            .get_window_attributes(w)
            .is_ok_and(|request| request.reply().is_ok())
        {
            return false;
        }
        // The linked FLTK X11 backend maintains this timestamp for the
        // last user event. Use the application source indicated by EWMH §3.8.
        unsafe extern "C" {
            static mut fl_event_time: std::ffi::c_ulong;
        }
        // SAFETY: FLTK's X11 events and this callback run on the UI thread.
        let time = unsafe { fl_event_time as u32 };
        let event = ClientMessageEvent::new(32, w, atom, [1, time, owner, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        c.send_event(false, root, mask, event)
            .is_ok_and(|request| request.check().is_ok())
    }
}

#[test]
fn limited_chords_avoid_text_only_bindings() {
    assert!(chord('Q').is_err());
    assert_ne!(chord('N').unwrap().id(), chord('J').unwrap().id());
}
