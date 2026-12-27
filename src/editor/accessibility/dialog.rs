//! The modal event loop suspends the editor's accessibility updates. Keep
//! each dialog's focus separate so dismissing it cannot replace editor text.
use super::*;
use fltk::{input::Input, window::Window};
use objc2_app_kit::NSAccessibilityStaticTextRole;

pub(crate) struct Dialog<'a> {
    bridge: Bridge,
    title: &'a str,
    detail: &'a str,
    field: Option<&'a Input>,
    private: bool,
}

impl<'a> Dialog<'a> {
    pub(crate) fn new(
        title: &'a str,
        detail: &'a str,
        field: Option<&'a Input>,
        private: bool,
    ) -> Self {
        Self {
            bridge: Bridge::default(),
            title,
            detail,
            field,
            private,
        }
    }

    pub(crate) fn update(&mut self, window: &Window) {
        let workspace = NSWorkspace::sharedWorkspace();
        let enabled = workspace.isVoiceOverEnabled() || workspace.isSwitchControlEnabled();
        #[cfg(feature = "desktop-qa")]
        let enabled = enabled || super::super::visual_qa::native::background();
        if !enabled && self.bridge.control.is_none() {
            return;
        }
        // SAFETY: FLTK owns the live Cocoa window on this UI thread.
        let Some(view) = (unsafe { window.raw_handle().cast::<NSWindow>().as_ref() })
            .and_then(|w| w.contentView())
        else {
            return;
        };
        let Some(focus) = app::focus().filter(|item| enabled && item.inside(window)) else {
            self.bridge.reset(&view);
            return;
        };
        if let Some(input) = self.field.filter(|input| input.has_focus()) {
            if self.private {
                self.bridge.private(&view);
            } else {
                self.bridge
                    .field(&view, input, format!("{}, {}", self.title, self.detail));
            }
            return;
        }
        let id = focus.as_widget_ptr() as usize;
        if self.bridge.control.as_ref().is_some_and(|key| key.0 == id) {
            return;
        }
        let label = if self.private {
            self.title.to_owned()
        } else {
            format!("{}, {}", self.title, self.detail)
        };
        let action = focus.label();
        if !action.is_empty() {
            self.bridge
                .button(&view, (id, format!("{action}, {label}")));
        } else {
            self.bridge.reset(&view);
            view.setAccessibilityElement(true);
            view.setAccessibilityRole(Some(unsafe { NSAccessibilityStaticTextRole }));
            view.setAccessibilityLabel(Some(&NSString::from_str(&label)));
            self.bridge.control = Some((id, String::new()));
            unsafe {
                NSAccessibilityPostNotification(
                    &view,
                    NSAccessibilityFocusedUIElementChangedNotification,
                )
            };
        }
    }
}
