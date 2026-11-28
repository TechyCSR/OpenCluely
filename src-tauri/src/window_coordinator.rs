use crate::config::settings::AppSettings;
use crate::platform;
use crate::platform::traits::{StealthConfig, StealthStatus};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracing::warn;

#[cfg(target_os = "windows")]
use crate::platform::windows::stealth::{
    WindowsStealth, begin_window_drag_windows, hide_window_instant, set_runtime_focus_unlock,
    set_window_rect_no_activate, show_window_no_activate,
};

pub const ALL_OVERLAY_LABELS: [&str; 5] = ["pill", "answer", "snipper", "settings", "onboarding"];
pub const PILL_WIDTH_LOGICAL: i32 = 560;
pub const PILL_HEIGHT_COLLAPSED: i32 = 48;
pub const PILL_HEIGHT_POPOVER: i32 = 340;
pub const TOP_MARGIN_LOGICAL: i32 = 14;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HudVisibilitySnapshot {
    pub hud_visible: bool,
    pub answer_open: bool,
    pub settings_open: bool,
    pub snipper_open: bool,
    pub onboarding_open: bool,
    pub focus_unlocked: bool,
}

#[derive(Debug)]
struct CoordinatorState {
    hud_visible: bool,
    answer_open: bool,
    settings_open: bool,
    snipper_open: bool,
    onboarding_open: bool,
    focus_unlocked: bool,
    settings_centered: bool,
    pill_origin: Option<(i32, i32)>,
}

impl Default for CoordinatorState {
    fn default() -> Self {
        Self {
            hud_visible: true,
            answer_open: false,
            settings_open: false,
            snipper_open: false,
            onboarding_open: false,
            focus_unlocked: false,
            settings_centered: false,
            pill_origin: None,
        }
    }
}

/// Owns unified visibility, positioning, and stealth state across all HUD windows atomically.
#[derive(Default)]
pub struct WindowCoordinator {
    state: Mutex<CoordinatorState>,
}

impl WindowCoordinator {
    pub fn snapshot(&self) -> HudVisibilitySnapshot {
        let guard = self.state.lock().expect("window coordinator lock poisoned");
        HudVisibilitySnapshot {
            hud_visible: guard.hud_visible,
            answer_open: guard.answer_open,
            settings_open: guard.settings_open,
            snipper_open: guard.snipper_open,
            onboarding_open: guard.onboarding_open,
            focus_unlocked: guard.focus_unlocked,
        }
    }

    pub fn initialize_hud(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
    ) -> Result<StealthStatus, String> {
        let mut last_status = platform::current_stealth_status();

        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label) {
                let allow_focus = label == "settings" || label == "onboarding";
                last_status = apply_window_stealth_state(&win, &settings.stealth, allow_focus)?;
            }
        }

        if let Some(pill) = app.get_webview_window("pill") {
            let (x, y) = self.position_pill_top_center(&pill, PILL_HEIGHT_COLLAPSED)?;
            if let Ok(mut guard) = self.state.lock() {
                guard.pill_origin = Some((x, y));
                guard.hud_visible = true;
            }
            show_no_activate(&pill, true)?;
        }

        if !settings.onboarding_completed
            && let Some(onboarding) = app.get_webview_window("onboarding")
        {
            if let Ok(mut guard) = self.state.lock() {
                guard.onboarding_open = true;
                guard.focus_unlocked = true;
            }
            set_focus_unlock_flag(true);
            let _ = onboarding.center();
            let _ = onboarding.show();
            let _ = onboarding.set_focus();
        }

        Ok(last_status)
    }

    pub fn apply_stealth_to_all(
        &self,
        app: &AppHandle,
        config: &StealthConfig,
    ) -> Result<StealthStatus, String> {
        let unlocked = self.snapshot().focus_unlocked;
        let mut latest = platform::current_stealth_status();
        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label) {
                let window_focus_allowed =
                    label == "settings" || label == "onboarding" || (unlocked && label == "answer");
                latest = apply_window_stealth_state(&win, config, window_focus_allowed)?;
            }
        }
        let _ = app.emit("hud:stealth-changed", &latest);
        Ok(latest)
    }

    pub fn toggle_all_visibility(&self, app: &AppHandle) -> Result<HudVisibilitySnapshot, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "coordinator lock poisoned".to_string())?;
        let next_visible = !guard.hud_visible;
        guard.hud_visible = next_visible;

        if !next_visible {
            guard.focus_unlocked = false;
            set_focus_unlock_flag(false);
            for label in ALL_OVERLAY_LABELS {
                if let Some(win) = app.get_webview_window(label) {
                    hide_instant(&win)?;
                }
            }
        } else {
            if let Some(pill) = app.get_webview_window("pill") {
                show_no_activate(&pill, true)?;
            }
            if guard.answer_open
                && let Some(answer) = app.get_webview_window("answer")
            {
                show_no_activate(&answer, true)?;
            }
            if guard.settings_open
                && let Some(settings) = app.get_webview_window("settings")
            {
                show_no_activate(&settings, true)?;
            }
            if guard.onboarding_open
                && let Some(onboarding) = app.get_webview_window("onboarding")
            {
                show_no_activate(&onboarding, true)?;
            }
        }

        let snap = HudVisibilitySnapshot {
            hud_visible: guard.hud_visible,
            answer_open: guard.answer_open,
            settings_open: guard.settings_open,
            snipper_open: guard.snipper_open,
            onboarding_open: guard.onboarding_open,
            focus_unlocked: guard.focus_unlocked,
        };
        drop(guard);

        let _ = app.emit("hud:visibility-changed", &snap);
        Ok(snap)
    }

    pub fn panic_wipe(&self, app: &AppHandle) -> Result<HudVisibilitySnapshot, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "coordinator lock poisoned".to_string())?;
        guard.hud_visible = false;
        guard.answer_open = false;
        guard.settings_open = false;
        guard.snipper_open = false;
        guard.focus_unlocked = false;
        set_focus_unlock_flag(false);

        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label)
                && let Err(err) = hide_instant(&win)
            {
                warn!(window = %label, error = %err, "panic hide warning");
            }
        }

        let snap = HudVisibilitySnapshot {
            hud_visible: false,
            answer_open: false,
            settings_open: false,
            snipper_open: false,
            onboarding_open: guard.onboarding_open,
            focus_unlocked: false,
        };
        drop(guard);

        let _ = app.emit("hud:panic-wipe", ());
        let _ = app.emit("hud:visibility-changed", &snap);
        Ok(snap)
    }

    pub fn set_pill_popover(&self, app: &AppHandle, expanded: bool) -> Result<(), String> {
        let pill = app
            .get_webview_window("pill")
            .ok_or_else(|| "pill window unavailable".to_string())?;
        let target_h = if expanded {
            PILL_HEIGHT_POPOVER
        } else {
            PILL_HEIGHT_COLLAPSED
        };
        let (x, y) = self.position_pill_top_center(&pill, target_h)?;
        if let Ok(mut guard) = self.state.lock() {
            guard.pill_origin = Some((x, y));
        }
        Ok(())
    }

    pub fn open_answer_deck(&self, app: &AppHandle, gap_px: u32) -> Result<(), String> {
        let pill = app
            .get_webview_window("pill")
            .ok_or_else(|| "pill window unavailable".to_string())?;
        let answer = app
            .get_webview_window("answer")
            .ok_or_else(|| "answer window unavailable".to_string())?;

        let scale = pill.scale_factor().unwrap_or(1.0);
        let pill_pos = pill.outer_position().map_err(|e| e.to_string())?;
        let gap_physical = (f64::from(gap_px) * scale).round() as i32;
        let collapsed_h_physical = (f64::from(PILL_HEIGHT_COLLAPSED) * scale).round() as i32;
        let width_physical = (f64::from(PILL_WIDTH_LOGICAL) * scale).round() as i32;
        let answer_h_physical = (460.0 * scale).round() as i32;

        let target_x = pill_pos.x;
        let target_y = pill_pos.y + collapsed_h_physical + gap_physical;

        set_rect_no_activate(
            &answer,
            target_x,
            target_y,
            width_physical,
            answer_h_physical,
        )?;
        show_no_activate(&answer, true)?;

        if let Ok(mut guard) = self.state.lock() {
            guard.hud_visible = true;
            guard.answer_open = true;
        }
        Ok(())
    }

    pub fn close_answer_deck(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(answer) = app.get_webview_window("answer") {
            hide_instant(&answer)?;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.answer_open = false;
            guard.focus_unlocked = false;
            set_focus_unlock_flag(false);
        }
        Ok(())
    }

    pub fn open_snipper(&self, app: &AppHandle) -> Result<(), String> {
        let snipper = app
            .get_webview_window("snipper")
            .ok_or_else(|| "snipper window unavailable".to_string())?;
        let monitor = app
            .get_webview_window("pill")
            .and_then(|p| p.current_monitor().ok().flatten())
            .or_else(|| snipper.primary_monitor().ok().flatten());
        if let Some(m) = monitor {
            let pos = m.position();
            let size = m.size();
            set_rect_no_activate(
                &snipper,
                pos.x,
                pos.y,
                size.width as i32,
                size.height as i32,
            )?;
        }
        self.set_window_visible(app, "snipper", true, false)
    }

    pub fn close_snipper(&self, app: &AppHandle) -> Result<(), String> {
        self.set_window_visible(app, "snipper", false, false)
    }

    pub fn set_window_visible(
        &self,
        app: &AppHandle,
        label: &str,
        visible: bool,
        focus: bool,
    ) -> Result<(), String> {
        let win = app
            .get_webview_window(label)
            .ok_or_else(|| format!("window `{label}` not found"))?;
        if visible {
            if label == "onboarding" {
                let _ = win.center();
            } else if label == "settings" {
                let should_center = self
                    .state
                    .lock()
                    .map(|mut g| {
                        let first = !g.settings_centered;
                        g.settings_centered = true;
                        first
                    })
                    .unwrap_or(false);
                if should_center {
                    let _ = win.center();
                }
            }
            if focus {
                set_focus_unlock_flag(true);
                let _ = win.show();
                let _ = win.set_focus();
            } else {
                show_no_activate(&win, true)?;
            }
        } else {
            hide_instant(&win)?;
            if focus || label == "settings" || label == "onboarding" {
                set_focus_unlock_flag(false);
            }
        }
        if let Ok(mut guard) = self.state.lock() {
            match label {
                "answer" => guard.answer_open = visible,
                "settings" => guard.settings_open = visible,
                "snipper" => guard.snipper_open = visible,
                "onboarding" => guard.onboarding_open = visible,
                _ => {}
            }
            guard.focus_unlocked = visible && focus;
        }
        Ok(())
    }

    pub fn set_input_focus_unlock(
        &self,
        app: &AppHandle,
        label: &str,
        settings: &AppSettings,
        unlocked: bool,
    ) -> Result<StealthStatus, String> {
        set_focus_unlock_flag(unlocked);
        if let Ok(mut guard) = self.state.lock() {
            guard.focus_unlocked = unlocked;
        }
        let win = app
            .get_webview_window(label)
            .ok_or_else(|| format!("window `{label}` not found"))?;
        let status = apply_window_stealth_state(&win, &settings.stealth, unlocked)?;
        if unlocked {
            let _ = win.set_focus();
        }
        Ok(status)
    }

    pub fn begin_window_drag(&self, window: &WebviewWindow) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        {
            begin_window_drag_windows(window)
        }
        #[cfg(not(target_os = "windows"))]
        {
            window.start_dragging().map_err(|e| e.to_string())
        }
    }

    fn position_pill_top_center(
        &self,
        pill: &WebviewWindow,
        logical_h: i32,
    ) -> Result<(i32, i32), String> {
        let monitor = pill
            .current_monitor()
            .map_err(|e| e.to_string())?
            .or_else(|| pill.primary_monitor().ok().flatten());

        let (mon_x, mon_y, mon_w, scale) = if let Some(m) = monitor {
            let pos = m.position();
            let size = m.size();
            (pos.x, pos.y, size.width as i32, m.scale_factor())
        } else {
            (0, 0, 1920, 1.0)
        };

        let physical_w = (f64::from(PILL_WIDTH_LOGICAL) * scale).round() as i32;
        let physical_h = (f64::from(logical_h) * scale).round() as i32;
        let top_offset = (f64::from(TOP_MARGIN_LOGICAL) * scale).round() as i32;

        // Preserve user horizontal drag once placed, keeping top anchor consistent.
        let current_x = pill
            .outer_position()
            .map(|p| p.x)
            .ok()
            .filter(|_| self.state.lock().ok().and_then(|g| g.pill_origin).is_some());

        let x = current_x.unwrap_or_else(|| mon_x + (mon_w - physical_w) / 2);
        let y = pill
            .outer_position()
            .map(|p| p.y)
            .ok()
            .filter(|_| self.state.lock().ok().and_then(|g| g.pill_origin).is_some())
            .unwrap_or(mon_y + top_offset);

        set_rect_no_activate(pill, x, y, physical_w, physical_h)?;
        Ok((x, y))
    }
}

fn apply_window_stealth_state(
    window: &WebviewWindow,
    config: &StealthConfig,
    allow_focus: bool,
) -> Result<StealthStatus, String> {
    #[cfg(target_os = "windows")]
    {
        WindowsStealth.apply_with_focus_state(window, config, allow_focus)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = allow_focus;
        platform::apply_window_stealth(window, config)
    }
}

fn show_no_activate(window: &WebviewWindow, topmost: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        show_window_no_activate(window, topmost)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = topmost;
        window.show().map_err(|e| e.to_string())
    }
}

fn hide_instant(window: &WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        hide_window_instant(window)
    }
    #[cfg(not(target_os = "windows"))]
    {
        window.hide().map_err(|e| e.to_string())
    }
}

fn set_rect_no_activate(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        set_window_rect_no_activate(window, x, y, w, h)
    }
    #[cfg(not(target_os = "windows"))]
    {
        use tauri::{PhysicalPosition, PhysicalSize};
        window
            .set_position(PhysicalPosition::new(x, y))
            .map_err(|e| e.to_string())?;
        window
            .set_size(PhysicalSize::new(w as u32, h as u32))
            .map_err(|e| e.to_string())
    }
}

fn set_focus_unlock_flag(unlocked: bool) {
    #[cfg(target_os = "windows")]
    {
        set_runtime_focus_unlock(unlocked);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = unlocked;
    }
}
