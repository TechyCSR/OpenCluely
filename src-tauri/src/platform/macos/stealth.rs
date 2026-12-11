use crate::platform::traits::{StealthConfig, StealthOverlay, StealthStatus};
use core_graphics::event::{CGEvent, CGMouseButton};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2_app_kit::{NSColor, NSWindow, NSWindowCollectionBehavior, NSWindowSharingType};
use std::ffi::c_void;
use tauri::WebviewWindow;

const NS_FLOATING_WINDOW_LEVEL: isize = 3;
const NS_POP_UP_MENU_WINDOW_LEVEL: isize = 101;

/// Native AppKit stealth controller (`NSWindowSharingNone`, non-activating overlay levels, Spaces behavior).
#[derive(Default)]
pub struct MacosStealth;

impl MacosStealth {
    pub fn apply_with_focus_state(
        &self,
        window: &WebviewWindow,
        config: &StealthConfig,
        allow_focus: bool,
    ) -> Result<StealthStatus, String> {
        let label = window.label().to_string();
        let config_clone = config.clone();
        let win_clone = window.clone();

        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        window
            .run_on_main_thread(move || {
                let res = apply_ns_window_properties(&win_clone, &config_clone, allow_focus);
                let _ = tx.send(res);
            })
            .map_err(|e| format!("failed dispatching stealth update on macOS main thread: {e}"))?;

        match rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("macOS stealth apply failed for `{label}`: {e}")),
            Err(_) => return Err(format!("macOS stealth channel dropped for `{label}`")),
        }

        let _ = window.set_focusable(allow_focus || !config.non_activating);

        Ok(StealthStatus {
            capture_excluded: config.exclude_from_capture,
            non_activating: config.non_activating,
            layered_stripped: false,
            summary: if config.exclude_from_capture {
                "macOS NSWindowSharingNone + floating overlay active".to_string()
            } else {
                "Visible on screen share (debug/override mode)".to_string()
            },
        })
    }
}

impl StealthOverlay for MacosStealth {
    fn capabilities(&self) -> StealthStatus {
        StealthStatus {
            capture_excluded: true,
            non_activating: true,
            layered_stripped: false,
            summary: "macOS NSWindowSharingNone + non-activating floating overlay".to_string(),
        }
    }

    fn apply(
        &self,
        window: &WebviewWindow,
        config: &StealthConfig,
    ) -> Result<StealthStatus, String> {
        self.apply_with_focus_state(window, config, false)
    }
}

fn ns_window_from_tauri(window: &WebviewWindow) -> Result<*mut c_void, String> {
    window
        .ns_window()
        .map_err(|e| format!("failed resolving NSWindow handle: {e}"))
}

fn apply_ns_window_properties(
    window: &WebviewWindow,
    config: &StealthConfig,
    allow_focus: bool,
) -> Result<(), String> {
    let ptr = ns_window_from_tauri(window)?;
    if ptr.is_null() {
        return Err("NSWindow handle is null".to_string());
    }

    let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };

    // Transparent frosted surface backing cleanly with macOSPrivateApi.
    ns_window.setOpaque(false);
    ns_window.setHasShadow(false);
    if config.opaque_mode {
        let dark_solid = NSColor::colorWithSRGBRed_green_blue_alpha(0.055, 0.067, 0.09, 1.0);
        ns_window.setBackgroundColor(Some(&dark_solid));
    } else {
        let clear = NSColor::clearColor();
        ns_window.setBackgroundColor(Some(&clear));
    }

    // NSWindowSharingNone (0) excludes the overlay from Zoom, Meet, Teams, Discord, and OBS capture.
    // NSWindowSharingReadOnly (1) allows capture when the user explicitly toggles visibility on.
    let sharing = if config.exclude_from_capture {
        NSWindowSharingType(0)
    } else {
        NSWindowSharingType(1)
    };
    unsafe { ns_window.setSharingType(sharing) };

    let alpha = if config.opaque_mode {
        1.0
    } else {
        f64::from(config.opacity.clamp(0.25, 1.0))
    };
    ns_window.setAlphaValue(alpha);

    ns_window.setIgnoresMouseEvents(config.click_through && !allow_focus);
    ns_window.setHidesOnDeactivate(false);

    // Join all Mission Control Spaces, stay visible over full-screen apps, and skip Cmd+` window cycling.
    let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::IgnoresCycle;
    ns_window.setCollectionBehavior(behavior);

    let level = if window.label() == "snipper" {
        NS_POP_UP_MENU_WINDOW_LEVEL
    } else {
        NS_FLOATING_WINDOW_LEVEL
    };
    ns_window.setLevel(level);

    Ok(())
}

pub fn show_window_no_activate_macos(window: &WebviewWindow, topmost: bool) -> Result<(), String> {
    let win_clone = window.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    window
        .run_on_main_thread(move || {
            let res = (|| {
                let ptr = ns_window_from_tauri(&win_clone)?;
                if ptr.is_null() {
                    return Err("NSWindow pointer is null".to_string());
                }
                let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
                if topmost {
                    let level = if win_clone.label() == "snipper" {
                        NS_POP_UP_MENU_WINDOW_LEVEL
                    } else {
                        NS_FLOATING_WINDOW_LEVEL
                    };
                    ns_window.setLevel(level);
                }
                ns_window.orderFrontRegardless();
                Ok(())
            })();
            let _ = tx.send(res);
        })
        .map_err(|e| format!("failed dispatching show_no_activate on macOS main thread: {e}"))?;

    rx.recv()
        .map_err(|_| "macOS show channel closed".to_string())?
}

pub fn show_window_focused_macos(
    window: &WebviewWindow,
    config: &StealthConfig,
) -> Result<(), String> {
    let _ = MacosStealth.apply_with_focus_state(window, config, true);
    let _ = window.show();
    window.set_focus().map_err(|e| e.to_string())
}

pub fn hide_window_instant_macos(window: &WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

pub fn cursor_position_macos() -> Option<(i32, i32)> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let event = CGEvent::new(source).ok()?;
    let pt = event.location();
    Some((pt.x.round() as i32, pt.y.round() as i32))
}

pub fn is_mouse_button_down_macos() -> bool {
    CGEventSource::button_state(
        CGEventSourceStateID::CombinedSessionState,
        CGMouseButton::Left,
    ) || CGEventSource::button_state(
        CGEventSourceStateID::CombinedSessionState,
        CGMouseButton::Right,
    )
}

pub fn is_window_actually_visible_macos(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false)
}
