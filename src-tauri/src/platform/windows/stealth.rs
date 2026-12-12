use crate::platform::traits::{StealthConfig, StealthOverlay, StealthStatus};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;
use tauri::WebviewWindow;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, HTCLIENT, HWND_TOPMOST, IDC_ARROW, IsWindowVisible,
    LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, SM_SWAPBUTTON, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
    SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WM_DISPLAYCHANGE, WM_DWMCOMPOSITIONCHANGED, WM_MOUSEACTIVATE, WM_NCDESTROY,
    WM_SETCURSOR, WM_SETTINGCHANGE, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

const SUBCLASS_ID: usize = 0x0C10_E11A;
const DRAG_POLL_INTERVAL_MS: u64 = 12;
const MAX_DRAG_TICKS: u32 = 5_000;

static NON_ACTIVATING_LOCK: AtomicBool = AtomicBool::new(true);
static CURSOR_LOCK: AtomicBool = AtomicBool::new(true);
static FOCUS_UNLOCKED: AtomicBool = AtomicBool::new(false);
/// True while at least one overlay must stay out of captures. Drives the
/// re-assert path after DWM restarts, display changes and driver resets.
static AFFINITY_LOCK: AtomicBool = AtomicBool::new(false);
static DRAG_GENERATION: AtomicU64 = AtomicU64::new(0);
static SUBCLASSED_HWNDS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

fn subclass_registry() -> &'static Mutex<HashSet<usize>> {
    SUBCLASSED_HWNDS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn set_runtime_focus_unlock(unlocked: bool) {
    FOCUS_UNLOCKED.store(unlocked, Ordering::Release);
}

fn hwnd_has_noactivate(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    (ex & (WS_EX_NOACTIVATE.0 as isize)) != 0
}

/// Computes updated top-left physical window origin from initial rects and current cursor delta.
pub fn compute_drag_origin(
    window_origin: (i32, i32),
    start_cursor: (i32, i32),
    current_cursor: (i32, i32),
) -> (i32, i32) {
    let dx = current_cursor.0.saturating_sub(start_cursor.0);
    let dy = current_cursor.1.saturating_sub(start_cursor.1);
    (
        window_origin.0.saturating_add(dx),
        window_origin.1.saturating_add(dy),
    )
}

fn primary_mouse_vkey(buttons_swapped: bool) -> i32 {
    if buttons_swapped {
        VK_RBUTTON.0 as i32
    } else {
        VK_LBUTTON.0 as i32
    }
}

fn is_primary_button_down(vkey: i32) -> bool {
    (unsafe { GetAsyncKeyState(vkey) } as u16 & 0x8000) != 0
}

pub fn any_mouse_button_down() -> bool {
    is_primary_button_down(VK_LBUTTON.0 as i32) || is_primary_button_down(VK_RBUTTON.0 as i32)
}

pub fn foreground_hwnd_raw() -> usize {
    unsafe { GetForegroundWindow().0 as usize }
}

pub fn is_window_visible_raw(hwnd_raw: usize) -> bool {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

pub fn cursor_inside_window_raw(hwnd_raw: usize) -> bool {
    let hwnd = HWND(hwnd_raw as *mut _);
    let mut rect = RECT::default();
    let mut pt = POINT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err()
        || unsafe { GetCursorPos(&mut pt) }.is_err()
    {
        return false;
    }
    pt.x >= rect.left && pt.x < rect.right && pt.y >= rect.top && pt.y < rect.bottom
}

pub fn cursor_monitor_origin_raw() -> Option<(i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return None;
    }
    let hmon: HMONITOR = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        Some((info.rcMonitor.left, info.rcMonitor.top))
    } else {
        None
    }
}

pub fn cursor_position_raw() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

/// Executes a Win32 window mutation on the owning GUI thread without self-deadlock.
pub fn run_on_owning_thread<F, T>(window: &WebviewWindow, op: F) -> Result<T, String>
where
    F: FnOnce(&WebviewWindow) -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    let hwnd = to_win32_hwnd(window)?;
    let owner_tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let current_tid = unsafe { GetCurrentThreadId() };
    if owner_tid == 0 || owner_tid == current_tid {
        return op(window);
    }

    let label = window.label().to_string();
    let win_clone = window.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    window
        .run_on_main_thread(move || {
            let _ = tx.send(op(&win_clone));
        })
        .map_err(|e| {
            format!("failed dispatching UI operation for `{label}` to main thread: {e}")
        })?;

    rx.recv_timeout(Duration::from_millis(800))
        .map_err(|_| format!("main thread window operation for `{label}` timed out after 800ms"))?
}

fn step_window_drag(
    hwnd_raw: usize,
    window_origin: (i32, i32),
    start_cursor: (i32, i32),
    last_origin: (i32, i32),
) -> Option<(i32, i32)> {
    let hwnd = HWND(hwnd_raw as *mut _);
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return None;
    }
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return Some(last_origin);
    }
    let next = compute_drag_origin(window_origin, start_cursor, (cursor.x, cursor.y));
    if next == last_origin {
        return Some(last_origin);
    }
    let moved = unsafe {
        SetWindowPos(
            hwnd,
            None,
            next.0,
            next.1,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    };
    moved.is_ok().then_some(next)
}

async fn track_window_drag_loop(
    hwnd_raw: usize,
    generation: u64,
    vkey: i32,
    window_origin: (i32, i32),
    start_cursor: (i32, i32),
) {
    let mut last_origin = window_origin;
    for _ in 0..MAX_DRAG_TICKS {
        if DRAG_GENERATION.load(Ordering::Acquire) != generation || !is_primary_button_down(vkey) {
            break;
        }
        let Some(next) = step_window_drag(hwnd_raw, window_origin, start_cursor, last_origin)
        else {
            break;
        };
        last_origin = next;
        tokio::time::sleep(Duration::from_millis(DRAG_POLL_INTERVAL_MS)).await;
    }
}

/// Starts smooth cursor-tracked window drag without stealing foreground activation or modal-blocking the UI loop.
pub fn begin_window_drag_windows(window: &WebviewWindow) -> Result<(), String> {
    let hwnd = to_win32_hwnd(window)?;
    let mut start_cursor = POINT::default();
    unsafe { GetCursorPos(&mut start_cursor) }.map_err(|e| format!("GetCursorPos failed: {e}"))?;
    let mut start_rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut start_rect) }
        .map_err(|e| format!("GetWindowRect failed: {e}"))?;

    let vkey = primary_mouse_vkey(unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0);
    if !is_primary_button_down(vkey) {
        return Ok(());
    }

    let generation = DRAG_GENERATION
        .fetch_add(1, Ordering::SeqCst)
        .saturating_add(1);
    let hwnd_raw = hwnd.0 as usize;
    let window_origin = (start_rect.left, start_rect.top);
    let start_pt = (start_cursor.x, start_cursor.y);

    tauri::async_runtime::spawn(async move {
        track_window_drag_loop(hwnd_raw, generation, vkey, window_origin, start_pt).await;
    });
    Ok(())
}

/// Pure bitflag transformation tested across glass, opaque, click-through, and focus modes.
pub fn compute_ex_style_bits(
    current_ex_style: isize,
    config: &StealthConfig,
    focus_unlocked: bool,
) -> isize {
    let mut style = current_ex_style;

    // Never appear in Alt+Tab or taskbar switchers.
    style |= WS_EX_TOOLWINDOW.0 as isize;
    style &= !(WS_EX_APPWINDOW.0 as isize);

    if config.non_activating && !focus_unlocked {
        style |= WS_EX_NOACTIVATE.0 as isize;
    } else {
        style &= !(WS_EX_NOACTIVATE.0 as isize);
    }

    if config.click_through {
        // WS_EX_TRANSPARENT hit-testing requires WS_EX_LAYERED on Windows top-level overlays.
        style |= (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
    } else {
        // Never leave un-attributed WS_EX_LAYERED on DWM-transparent WebView2 windows.
        style &= !((WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize);
    }

    style
}

unsafe extern "system" fn overlay_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => {
            if NON_ACTIVATING_LOCK.load(Ordering::Acquire) && hwnd_has_noactivate(hwnd) {
                return LRESULT(MA_NOACTIVATE as isize);
            }
        }
        WM_SETCURSOR => {
            if CURSOR_LOCK.load(Ordering::Acquire) && hwnd_has_noactivate(hwnd) {
                let hit_test = (lparam.0 & 0xFFFF) as u32;
                if hit_test == HTCLIENT
                    && let Ok(arrow) = unsafe { LoadCursorW(None, IDC_ARROW) }
                {
                    unsafe {
                        let _ = SetCursor(Some(arrow));
                    }
                    return LRESULT(1);
                }
            }
        }
        WM_DWMCOMPOSITIONCHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            // A DWM restart, a monitor change or a driver reset can drop display
            // affinity while the overlay stays visible. Re-apply it immediately.
            if AFFINITY_LOCK.load(Ordering::Acquire) {
                unsafe {
                    let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                }
            }
        }
        WM_NCDESTROY => {
            if let Ok(mut set) = subclass_registry().lock() {
                set.remove(&(hwnd.0 as usize));
            }
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(overlay_subclass_proc), SUBCLASS_ID);
            }
        }
        _ => {}
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn to_win32_hwnd(window: &WebviewWindow) -> Result<HWND, String> {
    let raw = window
        .hwnd()
        .map_err(|e| format!("failed resolving HWND: {e}"))?;
    Ok(HWND(raw.0))
}

fn ensure_subclass_installed(hwnd: HWND) {
    let key = hwnd.0 as usize;
    let Ok(mut set) = subclass_registry().lock() else {
        return;
    };
    if set.contains(&key) {
        return;
    }
    let ok = unsafe { SetWindowSubclass(hwnd, Some(overlay_subclass_proc), SUBCLASS_ID, 0) };
    if ok.as_bool() {
        set.insert(key);
    }
}

pub fn show_window_no_activate(window: &WebviewWindow, topmost: bool) -> Result<(), String> {
    run_on_owning_thread(window, move |win| {
        let hwnd = to_win32_hwnd(win)?;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let z_insert = if topmost { Some(HWND_TOPMOST) } else { None };
            let flags = if topmost {
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER
            } else {
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
            };
            SetWindowPos(hwnd, z_insert, 0, 0, 0, 0, flags)
                .map_err(|e| format!("SetWindowPos show failed: {e}"))?;
        }
        Ok(())
    })
}

pub fn hide_window_instant(window: &WebviewWindow) -> Result<(), String> {
    run_on_owning_thread(window, |win| {
        let hwnd = to_win32_hwnd(win)?;
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        let _ = win.hide();
        Ok(())
    })
}

/// Re-applies capture exclusion to a live overlay. Cheap enough for a short
/// timer; covers driver resets that do not send a window message.
pub fn reassert_affinity(window: &WebviewWindow) -> Result<(), String> {
    if !AFFINITY_LOCK.load(Ordering::Acquire) {
        return Ok(());
    }
    run_on_owning_thread(window, |win| {
        let hwnd = to_win32_hwnd(win)?;
        unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }
            .map_err(|e| format!("display affinity re-assert failed: {e}"))
    })
}

pub fn show_window_focused_synced(
    window: &WebviewWindow,
    config: &StealthConfig,
) -> Result<(), String> {
    let cfg = config.clone();
    run_on_owning_thread(window, move |win| {
        let _ = win.set_focusable(true);
        let hwnd = to_win32_hwnd(win)?;
        unsafe {
            // Apply display affinity & clear WS_EX_NOACTIVATE *before* showing so no initial frame leaks.
            let affinity = if cfg.exclude_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let _ = SetWindowDisplayAffinity(hwnd, affinity);
            let current_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let mut local_cfg = cfg.clone();
            local_cfg.click_through = false;
            let next_ex = compute_ex_style_bits(current_ex, &local_cfg, true);
            if next_ex != current_ex {
                let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
            }
            let _ = win.show();
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
            );
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = win.set_focus();
        Ok(())
    })
}

pub fn focus_window_synced(window: &WebviewWindow) -> Result<(), String> {
    run_on_owning_thread(window, |win| {
        let _ = win.set_focus();
        let hwnd = to_win32_hwnd(win)?;
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(())
    })
}

pub fn set_window_focusable_style(window: &WebviewWindow, focusable: bool) -> Result<(), String> {
    run_on_owning_thread(window, move |win| {
        let hwnd = to_win32_hwnd(win)?;
        let current_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        let next_ex = if focusable {
            current_ex & !(WS_EX_NOACTIVATE.0 as isize)
        } else {
            current_ex | (WS_EX_NOACTIVATE.0 as isize)
        };
        if next_ex != current_ex {
            unsafe {
                let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        Ok(())
    })
}

pub fn set_window_rect_no_activate(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    run_on_owning_thread(window, move |win| {
        let hwnd = to_win32_hwnd(win)?;
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
            .map_err(|e| format!("SetWindowPos move/resize failed: {e}"))?;
        }
        Ok(())
    })
}

/// Real Win32 stealth enforcement: capture exclusion, non-activating clicks, cursor lock, opaque toggle.
#[derive(Default)]
pub struct WindowsStealth;

impl WindowsStealth {
    pub fn apply_with_focus_state(
        &self,
        window: &WebviewWindow,
        config: &StealthConfig,
        allow_focus: bool,
    ) -> Result<StealthStatus, String> {
        let cfg = config.clone();
        run_on_owning_thread(window, move |win| {
            let hwnd = to_win32_hwnd(win)?;

            NON_ACTIVATING_LOCK.store(cfg.non_activating, Ordering::Release);
            CURSOR_LOCK.store(cfg.lock_cursor, Ordering::Release);
            AFFINITY_LOCK.store(cfg.exclude_from_capture, Ordering::Release);
            ensure_subclass_installed(hwnd);

            let affinity = if cfg.exclude_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let affinity_ok = unsafe { SetWindowDisplayAffinity(hwnd, affinity).is_ok() };

            let current_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            let next_ex = compute_ex_style_bits(current_ex, &cfg, allow_focus);
            if next_ex != current_ex {
                unsafe {
                    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
                    if (next_ex & (WS_EX_LAYERED.0 as isize)) != 0 {
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                    }
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }

            let summary = if affinity_ok && cfg.exclude_from_capture {
                if cfg.opaque_mode {
                    "Hidden from screen share · Solid view".to_string()
                } else {
                    "Hidden from screen share · Glass view".to_string()
                }
            } else if !cfg.exclude_from_capture {
                "Visible in screen share (hiding disabled)".to_string()
            } else {
                "Screen-share hiding unsupported on this display driver".to_string()
            };

            Ok(StealthStatus {
                capture_excluded: affinity_ok && cfg.exclude_from_capture,
                non_activating: cfg.non_activating && !allow_focus,
                layered_stripped: !cfg.click_through,
                summary,
            })
        })
    }
}

impl StealthOverlay for WindowsStealth {
    fn capabilities(&self) -> StealthStatus {
        StealthStatus {
            capture_excluded: true,
            non_activating: true,
            layered_stripped: true,
            summary: "Hidden from screen share · Never steals focus".to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_ex_style_sets_noactivate_and_toolwindow_without_unattributed_layered() {
        let cfg = StealthConfig::default();
        let next = compute_ex_style_bits((WS_EX_APPWINDOW | WS_EX_LAYERED).0 as isize, &cfg, false);
        assert_ne!(next & (WS_EX_TOOLWINDOW.0 as isize), 0);
        assert_eq!(next & (WS_EX_APPWINDOW.0 as isize), 0);
        assert_ne!(next & (WS_EX_NOACTIVATE.0 as isize), 0);
        assert_eq!(next & (WS_EX_LAYERED.0 as isize), 0);
        assert_eq!(next & (WS_EX_TRANSPARENT.0 as isize), 0);
    }

    #[test]
    fn click_through_enables_transparent_layered_and_focus_unlock_drops_noactivate() {
        let cfg = StealthConfig {
            opaque_mode: true,
            click_through: true,
            ..Default::default()
        };

        let initial = WS_EX_NOACTIVATE.0 as isize;
        let next = compute_ex_style_bits(initial, &cfg, true);

        assert_ne!(next & (WS_EX_LAYERED.0 as isize), 0);
        assert_eq!(next & (WS_EX_NOACTIVATE.0 as isize), 0);
        assert_ne!(next & (WS_EX_TRANSPARENT.0 as isize), 0);
    }

    #[test]
    fn compute_drag_origin_applies_signed_cursor_deltas() {
        assert_eq!(
            compute_drag_origin((500, 20), (620, 40), (700, 15)),
            (580, -5)
        );
        assert_eq!(
            compute_drag_origin((-1200, 100), (-800, 150), (-950, 220)),
            (-1350, 170)
        );
    }

    #[test]
    fn primary_mouse_vkey_respects_swap_setting() {
        assert_eq!(primary_mouse_vkey(false), VK_LBUTTON.0 as i32);
        assert_eq!(primary_mouse_vkey(true), VK_RBUTTON.0 as i32);
    }
}
