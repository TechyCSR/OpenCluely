use crate::platform::traits::{StealthConfig, StealthOverlay, StealthStatus};
use core_graphics::event::CGEvent;
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSColor, NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior,
    NSWindowSharingType, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use tauri::WebviewWindow;

const NS_FLOATING_WINDOW_LEVEL: isize = 3;
const NS_POP_UP_MENU_WINDOW_LEVEL: isize = 101;
const MAIN_THREAD_TIMEOUT: Duration = Duration::from_millis(800);

#[link(name = "System")]
unsafe extern "C" {
    fn pthread_main_np() -> std::ffi::c_int;
}

fn is_main_thread() -> bool {
    unsafe { pthread_main_np() != 0 }
}

/// Runs a main-thread AppKit operation synchronously with deadlock and timeout guards.
fn run_on_main_sync<F, T>(window: &WebviewWindow, f: F) -> Result<T, String>
where
    F: FnOnce(MainThreadMarker) -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    if is_main_thread() {
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "failed resolving MainThreadMarker on main thread".to_string())?;
        return f(mtm);
    }

    let (tx, rx) = mpsc::sync_channel::<Result<T, String>>(1);
    window
        .run_on_main_thread(move || {
            let res = match MainThreadMarker::new() {
                Some(mtm) => f(mtm),
                None => {
                    Err("failed resolving MainThreadMarker in main-thread dispatch".to_string())
                }
            };
            let _ = tx.send(res);
        })
        .map_err(|e| format!("failed dispatching onto macOS main thread: {e}"))?;

    match rx.recv_timeout(MAIN_THREAD_TIMEOUT) {
        Ok(res) => res,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err("timed out waiting for macOS main thread".to_string())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("macOS main-thread dispatch channel closed".to_string())
        }
    }
}

fn primary_screen_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(1080.0)
}

fn ns_window_from_tauri(window: &WebviewWindow) -> Result<*mut c_void, String> {
    window
        .ns_window()
        .map_err(|e| format!("failed resolving NSWindow handle: {e}"))
}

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

        run_on_main_sync(window, move |mtm| {
            let ptr = ns_window_from_tauri(&win_clone)?;
            let visible = !ptr.is_null() && unsafe { (&*(ptr.cast::<NSWindow>())).isVisible() };
            apply_ns_window_properties(mtm, &win_clone, &config_clone, allow_focus, visible)
        })
        .map_err(|e| format!("macOS stealth apply failed for `{label}`: {e}"))?;

        Ok(StealthStatus {
            capture_excluded: config.exclude_from_capture,
            non_activating: config.non_activating && !allow_focus,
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

fn apply_ns_window_properties(
    mtm: MainThreadMarker,
    window: &WebviewWindow,
    config: &StealthConfig,
    allow_focus: bool,
    visible: bool,
) -> Result<(), String> {
    let ptr = ns_window_from_tauri(window)?;
    if ptr.is_null() {
        return Err("NSWindow handle is null".to_string());
    }

    let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };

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
    let sharing = if config.exclude_from_capture {
        NSWindowSharingType(0)
    } else {
        NSWindowSharingType(1)
    };
    ns_window.setSharingType(sharing);

    let alpha = if config.opaque_mode {
        1.0
    } else {
        f64::from(config.opacity.clamp(0.25, 1.0))
    };
    ns_window.setAlphaValue(alpha);

    ns_window.setIgnoresMouseEvents(!visible || (config.click_through && !allow_focus));
    ns_window.setHidesOnDeactivate(false);

    let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::IgnoresCycle;
    ns_window.setCollectionBehavior(behavior);

    let level = if !visible {
        0
    } else if window.label() == "snipper" {
        NS_POP_UP_MENU_WINDOW_LEVEL
    } else {
        NS_FLOATING_WINDOW_LEVEL
    };
    ns_window.setLevel(level);

    let focusable = allow_focus || !config.non_activating;
    let _ = window.set_focusable(focusable);

    // If locking focus away from a currently active key window, deactivate OpenCluely cleanly so
    // the user's IDE or browser immediately regains focus while overlays remain visible.
    if !focusable && ns_window.isKeyWindow() {
        NSApplication::sharedApplication(mtm).deactivate();
    }

    Ok(())
}

pub fn set_window_focusable_style_macos(
    window: &WebviewWindow,
    focusable: bool,
) -> Result<(), String> {
    let win_clone = window.clone();
    run_on_main_sync(window, move |mtm| {
        let _ = win_clone.set_focusable(focusable);
        if !focusable
            && let Ok(ptr) = ns_window_from_tauri(&win_clone)
            && !ptr.is_null()
        {
            let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
            if ns_window.isKeyWindow() {
                NSApplication::sharedApplication(mtm).deactivate();
            }
        }
        Ok(())
    })
}

pub fn focus_window_synced_macos(window: &WebviewWindow) -> Result<(), String> {
    let win_clone = window.clone();
    run_on_main_sync(window, move |mtm| {
        let ptr = ns_window_from_tauri(&win_clone)?;
        if ptr.is_null() {
            return Err("NSWindow pointer is null".to_string());
        }
        let _ = win_clone.set_focusable(true);
        let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
        ns_window.setIgnoresMouseEvents(false);
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        ns_window.makeKeyAndOrderFront(None);
        Ok(())
    })
}

pub fn show_window_no_activate_macos(
    window: &WebviewWindow,
    topmost: bool,
    config: &StealthConfig,
    allow_focus: bool,
) -> Result<(), String> {
    let win_clone = window.clone();
    let cfg = config.clone();
    run_on_main_sync(window, move |mtm| {
        apply_ns_window_properties(mtm, &win_clone, &cfg, allow_focus, true)?;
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
        } else {
            ns_window.setLevel(0);
        }
        ns_window.orderFrontRegardless();
        Ok(())
    })
}

pub fn show_window_focused_macos(
    window: &WebviewWindow,
    config: &StealthConfig,
) -> Result<(), String> {
    let win_clone = window.clone();
    let cfg = config.clone();
    run_on_main_sync(window, move |mtm| {
        apply_ns_window_properties(mtm, &win_clone, &cfg, true, true)?;
        let ptr = ns_window_from_tauri(&win_clone)?;
        if !ptr.is_null() {
            let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
            ns_window.makeKeyAndOrderFront(None);
        }
        Ok(())
    })
}

pub fn hide_window_instant_macos(window: &WebviewWindow) -> Result<(), String> {
    let win_clone = window.clone();
    run_on_main_sync(window, move |mtm| {
        let ptr = ns_window_from_tauri(&win_clone)?;
        if !ptr.is_null() {
            let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
            let was_key = ns_window.isKeyWindow();
            ns_window.setIgnoresMouseEvents(true);
            ns_window.setLevel(0);
            ns_window.orderOut(None);
            if was_key {
                NSApplication::sharedApplication(mtm).deactivate();
            }
        }
        Ok(())
    })
}

/// Atomically moves and resizes an overlay window using global **logical** top-left display coordinates.
/// Single `setFrame_display` call avoids AppKit bottom-left anchor drift and mixed-DPI scaling bugs.
pub fn set_window_rect_logical_no_activate_macos(
    window: &WebviewWindow,
    lx: f64,
    ly: f64,
    lw: f64,
    lh: f64,
) -> Result<(), String> {
    let win_clone = window.clone();
    run_on_main_sync(window, move |mtm| {
        let ptr = ns_window_from_tauri(&win_clone)?;
        if ptr.is_null() {
            return Err("NSWindow pointer is null".to_string());
        }
        let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
        let primary_h = primary_screen_height(mtm);
        let safe_w = lw.max(1.0);
        let safe_h = lh.max(1.0);
        let appkit_y = primary_h - (ly + safe_h);
        let rect = NSRect::new(NSPoint::new(lx, appkit_y), NSSize::new(safe_w, safe_h));
        ns_window.setFrame_display(rect, true);
        Ok(())
    })
}

/// Reads current global **logical** top-left bounds `(lx, ly, lw, lh)` directly from `NSWindow.frame`.
pub fn window_logical_rect_macos(window: &WebviewWindow) -> Option<(f64, f64, f64, f64)> {
    let win_clone = window.clone();
    run_on_main_sync(window, move |mtm| {
        let ptr = ns_window_from_tauri(&win_clone)?;
        if ptr.is_null() {
            return Err("NSWindow pointer is null".to_string());
        }
        let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
        let f = ns_window.frame();
        let primary_h = primary_screen_height(mtm);
        let ly = primary_h - (f.origin.y + f.size.height);
        Ok((f.origin.x, ly, f.size.width, f.size.height))
    })
    .ok()
}

/// Hardware-backed Quartz cursor drag loop so frameless HUD windows drag cleanly without `currentEvent` or focus stealing.
pub fn begin_window_drag_macos(window: &WebviewWindow) -> Result<(), String> {
    let Some((start_cx, start_cy)) = cursor_position_macos() else {
        return window.start_dragging().map_err(|e| e.to_string());
    };
    let Some((start_lx, start_ly, _lw, _lh)) = window_logical_rect_macos(window) else {
        return window.start_dragging().map_err(|e| e.to_string());
    };
    if !is_mouse_button_down_macos() {
        return Ok(());
    }

    let win_clone = window.clone();
    thread::spawn(move || {
        let mut last_dx = 0i32;
        let mut last_dy = 0i32;
        while is_mouse_button_down_macos() {
            if let Some((cx, cy)) = cursor_position_macos() {
                let dx = cx - start_cx;
                let dy = cy - start_cy;
                if dx != last_dx || dy != last_dy {
                    last_dx = dx;
                    last_dy = dy;
                    let nx = start_lx + f64::from(dx);
                    let ny = start_ly + f64::from(dy);
                    let w = win_clone.clone();
                    let _ = win_clone.run_on_main_thread(move || {
                        if let Some(mtm) = MainThreadMarker::new()
                            && let Ok(ptr) = ns_window_from_tauri(&w)
                            && !ptr.is_null()
                        {
                            let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
                            let primary_h = primary_screen_height(mtm);
                            ns_window.setFrameTopLeftPoint(NSPoint::new(nx, primary_h - ny));
                        }
                    });
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
    });
    Ok(())
}

pub fn cursor_position_macos() -> Option<(i32, i32)> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let event = CGEvent::new(source).ok()?;
    let pt = event.location();
    Some((pt.x.round() as i32, pt.y.round() as i32))
}

pub fn is_mouse_button_down_macos() -> bool {
    NSEvent::pressedMouseButtons() != 0
}

pub fn cursor_inside_window_macos(window: &WebviewWindow) -> bool {
    let Some((cx, cy)) = cursor_position_macos() else {
        return false;
    };
    let Some((lx, ly, lw, lh)) = window_logical_rect_macos(window) else {
        return false;
    };
    f64::from(cx) >= lx && f64::from(cx) < lx + lw && f64::from(cy) >= ly && f64::from(cy) < ly + lh
}

pub fn frontmost_pid_macos() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

pub fn is_window_actually_visible_macos(window: &WebviewWindow) -> bool {
    let win_clone = window.clone();
    run_on_main_sync(window, move |_mtm| {
        let ptr = ns_window_from_tauri(&win_clone)?;
        if ptr.is_null() {
            return Ok(false);
        }
        let ns_window: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
        Ok(ns_window.isVisible())
    })
    .unwrap_or_else(|_| window.is_visible().unwrap_or(false))
}

pub fn yield_app_focus_macos(window: &WebviewWindow) {
    let _ = run_on_main_sync(window, |mtm| {
        NSApplication::sharedApplication(mtm).deactivate();
        Ok(())
    });
}
