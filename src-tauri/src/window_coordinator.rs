use crate::config::settings::AppSettings;
use crate::platform;
use crate::platform::traits::{StealthConfig, StealthStatus};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tracing::warn;

#[cfg(target_os = "windows")]
use crate::platform::windows::stealth::{
    WindowsStealth, any_mouse_button_down, begin_window_drag_windows, cursor_inside_window_raw,
    cursor_position_raw, focus_window_synced, foreground_hwnd_raw, hide_window_instant,
    is_window_visible_raw, set_runtime_focus_unlock, set_window_focusable_style,
    set_window_rect_no_activate, show_window_focused_synced, show_window_no_activate,
};

#[cfg(target_os = "macos")]
use crate::platform::macos::stealth::{
    MacosStealth, begin_window_drag_macos, cursor_inside_window_macos, cursor_position_macos,
    focus_window_synced_macos, frontmost_pid_macos, hide_window_instant_macos,
    is_mouse_button_down_macos, is_window_actually_visible_macos, set_window_focusable_style_macos,
    set_window_rect_logical_no_activate_macos, show_window_focused_macos,
    show_window_no_activate_macos, window_logical_rect_macos,
};

pub const ALL_OVERLAY_LABELS: [&str; 5] = ["pill", "answer", "snipper", "settings", "onboarding"];
pub const PILL_WIDTH_LOGICAL: i32 = 560;
pub const PILL_HEIGHT_COLLAPSED: i32 = 48;
pub const PILL_HEIGHT_BANNER: i32 = 88;
pub const PILL_HEIGHT_POPOVER: i32 = 236;
pub const TOP_MARGIN_LOGICAL: i32 = 14;

static POPOVER_WATCH_GEN: AtomicU64 = AtomicU64::new(0);
static PILL_BANNER_OPEN: AtomicBool = AtomicBool::new(false);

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
    pill_popover_open: bool,
    pill_banner_open: bool,
    stealth_config: StealthConfig,
}

impl CoordinatorState {
    /// Returns true when a background answer may show the deck now. While the HUD is hidden
    /// it only marks the deck open, so the deck comes back with the next Show.
    fn deck_may_show_now(&mut self) -> bool {
        if self.hud_visible {
            return true;
        }
        self.answer_open = true;
        false
    }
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
            pill_popover_open: false,
            pill_banner_open: false,
            stealth_config: StealthConfig::default(),
        }
    }
}

/// Returns true only when OS-level HWND flags or affinity need updating across windows.
pub fn stealth_hw_changed(prev: &StealthConfig, next: &StealthConfig) -> bool {
    prev.exclude_from_capture != next.exclude_from_capture
        || prev.non_activating != next.non_activating
        || prev.opaque_mode != next.opaque_mode
        || prev.click_through != next.click_through
        || prev.lock_cursor != next.lock_cursor
}

fn per_window_stealth_config(label: &str, config: &StealthConfig) -> StealthConfig {
    let mut cfg = config.clone();
    // Interactive windows (`settings`, `onboarding`, `snipper`) must never become click-through.
    if label != "pill" && label != "answer" {
        cfg.click_through = false;
    }
    cfg
}

/// Owns unified visibility, positioning, and stealth state across all HUD windows atomically.
#[derive(Default)]
pub struct WindowCoordinator {
    state: Mutex<CoordinatorState>,
}

impl WindowCoordinator {
    pub fn snapshot(&self) -> HudVisibilitySnapshot {
        self.state.lock().map_or_else(
            |_| HudVisibilitySnapshot {
                hud_visible: true,
                answer_open: false,
                settings_open: false,
                snipper_open: false,
                onboarding_open: false,
                focus_unlocked: false,
            },
            |guard| HudVisibilitySnapshot {
                hud_visible: guard.hud_visible,
                answer_open: guard.answer_open,
                settings_open: guard.settings_open,
                snipper_open: guard.snipper_open,
                onboarding_open: guard.onboarding_open,
                focus_unlocked: guard.focus_unlocked,
            },
        )
    }

    fn emit_visibility(&self, app: &AppHandle) {
        let snap = self.snapshot();
        let _ = app.emit("hud:visibility-changed", &snap);
    }

    pub fn is_window_actually_visible(&self, app: &AppHandle, label: &str) -> bool {
        let Some(win) = app.get_webview_window(label) else {
            return false;
        };
        #[cfg(target_os = "windows")]
        {
            win.hwnd()
                .ok()
                .map(|raw| is_window_visible_raw(raw.0 as usize))
                .unwrap_or_else(|| win.is_visible().unwrap_or(false))
        }
        #[cfg(target_os = "macos")]
        {
            is_window_actually_visible_macos(&win)
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            win.is_visible().unwrap_or(false)
        }
    }

    pub fn initialize_hud(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
    ) -> Result<StealthStatus, String> {
        if let Ok(mut guard) = self.state.lock() {
            guard.stealth_config = settings.stealth.clone();
        }
        let mut pill_status: Option<StealthStatus> = None;

        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label) {
                let allow_focus = label == "settings" || label == "onboarding";
                let per_win = per_window_stealth_config(label, &settings.stealth);
                let st = apply_window_stealth_state(&win, &per_win, allow_focus)?;
                if label == "pill" {
                    pill_status = Some(st);
                } else {
                    // Enforce hidden WebView2/non-topmost/click-transparent state at startup.
                    let _ = hide_instant(&win);
                }
            }
        }

        if let Some(pill) = app.get_webview_window("pill") {
            let has_origin = self.state.lock().ok().and_then(|g| g.pill_origin).is_some();
            let (x, y) = self.position_pill_top_center(&pill, PILL_HEIGHT_COLLAPSED, has_origin)?;
            if let Ok(mut guard) = self.state.lock() {
                guard.pill_origin = Some((x, y));
                guard.hud_visible = true;
            }
            let per_win = per_window_stealth_config("pill", &settings.stealth);
            show_no_activate(&pill, true, &per_win, false)?;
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
            show_focused_window(&onboarding, &settings.stealth)?;
        }

        Ok(pill_status.unwrap_or_else(platform::current_stealth_status))
    }

    /// Re-asserts startup onboarding/pill surfaces once the OS event loop and WebViews have booted.
    pub fn ensure_startup_surfaces(&self, app: &AppHandle, settings: &AppSettings) {
        let snap = self.snapshot();
        if !settings.onboarding_completed
            && snap.hud_visible
            && snap.onboarding_open
            && let Some(onboarding) = app.get_webview_window("onboarding")
        {
            let _ = onboarding.center();
            let _ = show_focused_window(&onboarding, &settings.stealth);
        }
    }

    pub fn apply_stealth_to_all(
        &self,
        app: &AppHandle,
        config: &StealthConfig,
    ) -> Result<StealthStatus, String> {
        if let Ok(mut guard) = self.state.lock() {
            guard.stealth_config = config.clone();
        }
        let snap = self.snapshot();
        let mut pill_status: Option<StealthStatus> = None;
        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label) {
                let window_focus_allowed = label == "settings"
                    || label == "onboarding"
                    || (label == "snipper" && snap.snipper_open)
                    || (snap.focus_unlocked && label == "answer");
                let per_win = per_window_stealth_config(label, config);
                let st = apply_window_stealth_state(&win, &per_win, window_focus_allowed)?;
                if label == "pill" {
                    pill_status = Some(st);
                }
            }
        }
        let latest = pill_status.unwrap_or_else(platform::current_stealth_status);
        let _ = app.emit("hud:stealth-changed", &latest);
        Ok(latest)
    }

    pub fn toggle_all_visibility(
        &self,
        app: &AppHandle,
        stealth: &StealthConfig,
    ) -> Result<HudVisibilitySnapshot, String> {
        let (next_visible, has_origin, answer_open, settings_open, onboarding_open) = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "coordinator lock poisoned".to_string())?;
            guard.stealth_config = stealth.clone();
            let next = !guard.hud_visible;
            guard.hud_visible = next;
            if !next {
                guard.snipper_open = false;
                guard.focus_unlocked = false;
            } else {
                guard.focus_unlocked = guard.settings_open || guard.onboarding_open;
            }
            (
                next,
                guard.pill_origin.is_some(),
                guard.answer_open,
                guard.settings_open,
                guard.onboarding_open,
            )
        };

        if !next_visible {
            set_focus_unlock_flag(false);
            PILL_BANNER_OPEN.store(false, Ordering::Release);
            if let Ok(mut guard) = self.state.lock() {
                guard.pill_popover_open = false;
                guard.pill_banner_open = false;
            }
            if let Some(pill) = app.get_webview_window("pill") {
                let _ = self.position_pill_top_center(&pill, PILL_HEIGHT_COLLAPSED, has_origin);
            }
            if let Some(answer) = app.get_webview_window("answer") {
                set_focusable_flag(&answer, false);
            }
            for label in ALL_OVERLAY_LABELS {
                if let Some(win) = app.get_webview_window(label) {
                    hide_instant(&win)?;
                }
            }
        } else {
            let labels = windows_to_show(true, answer_open, settings_open, onboarding_open);
            self.show_windows(app, stealth, &labels)?;
        }

        let snap = self.snapshot();
        let _ = app.emit("hud:visibility-changed", &snap);
        Ok(snap)
    }

    /// Restores the HUD if it was hidden via Ctrl+Shift+V or Panic Wipe when the user relaunches the app.
    pub fn ensure_hud_visible_on_relaunch(
        &self,
        app: &AppHandle,
        stealth: &StealthConfig,
    ) -> Result<bool, String> {
        let snap = self.snapshot();
        let pill_visible = self.is_window_actually_visible(app, "pill");
        if !should_restore_hud_on_relaunch(snap.hud_visible, pill_visible) {
            return Ok(false);
        }
        if !snap.hud_visible {
            self.toggle_all_visibility(app, stealth)?;
            return Ok(true);
        }
        if let Some(pill) = app.get_webview_window("pill") {
            let _ = self.sync_pill_height(&pill);
            let per_win = per_window_stealth_config("pill", stealth);
            show_no_activate(&pill, true, &per_win, false)?;
        }
        self.emit_visibility(app);
        Ok(true)
    }

    /// Shows the HUD windows again after something outside the coordinator hid them all. The
    /// updater plugin hides every window before it starts the installer, and the app keeps
    /// running when the installer does not start. A HUD that the user hid stays hidden.
    pub fn reshow_after_external_hide(
        &self,
        app: &AppHandle,
        stealth: &StealthConfig,
    ) -> Result<HudVisibilitySnapshot, String> {
        let snap = self.snapshot();
        let labels = windows_to_show(
            snap.hud_visible,
            snap.answer_open,
            snap.settings_open,
            snap.onboarding_open,
        );
        self.show_windows(app, stealth, &labels)?;
        self.emit_visibility(app);
        Ok(snap)
    }

    fn show_windows(
        &self,
        app: &AppHandle,
        stealth: &StealthConfig,
        labels: &[&str],
    ) -> Result<(), String> {
        let focus_unlocked = if let Ok(mut guard) = self.state.lock() {
            guard.stealth_config = stealth.clone();
            guard.focus_unlocked
        } else {
            false
        };
        for &label in labels {
            let Some(win) = app.get_webview_window(label) else {
                continue;
            };
            if matches!(label, "settings" | "onboarding") {
                set_focus_unlock_flag(true);
                show_focused_window(&win, stealth)?;
            } else {
                let per_win = per_window_stealth_config(label, stealth);
                let allow_focus = label == "answer" && focus_unlocked;
                show_no_activate(&win, true, &per_win, allow_focus)?;
            }
        }
        Ok(())
    }

    pub fn panic_wipe(&self, app: &AppHandle) -> Result<HudVisibilitySnapshot, String> {
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "coordinator lock poisoned".to_string())?;
            guard.hud_visible = false;
            guard.answer_open = false;
            guard.settings_open = false;
            guard.snipper_open = false;
            guard.onboarding_open = false;
            guard.focus_unlocked = false;
            guard.pill_popover_open = false;
            guard.pill_banner_open = false;
        }
        set_focus_unlock_flag(false);
        PILL_BANNER_OPEN.store(false, Ordering::Release);
        if let Some(pill) = app.get_webview_window("pill") {
            let _ = self.sync_pill_height(&pill);
        }
        if let Some(answer) = app.get_webview_window("answer") {
            set_focusable_flag(&answer, false);
        }

        for label in ALL_OVERLAY_LABELS {
            if let Some(win) = app.get_webview_window(label)
                && let Err(err) = hide_instant(&win)
            {
                warn!(window = %label, error = %err, "panic hide warning");
            }
        }

        let snap = self.snapshot();
        let _ = app.emit("hud:panic-wipe", ());
        let _ = app.emit("hud:visibility-changed", &snap);
        Ok(snap)
    }

    fn sync_pill_height(&self, pill: &WebviewWindow) -> Result<(), String> {
        let (target_h, has_origin) = self
            .state
            .lock()
            .map(|g| {
                let h = if g.pill_popover_open {
                    PILL_HEIGHT_POPOVER
                } else if g.pill_banner_open {
                    PILL_HEIGHT_BANNER
                } else {
                    PILL_HEIGHT_COLLAPSED
                };
                (h, g.pill_origin.is_some())
            })
            .unwrap_or((PILL_HEIGHT_COLLAPSED, false));
        let (x, y) = self.position_pill_top_center(pill, target_h, has_origin)?;
        if let Ok(mut guard) = self.state.lock() {
            guard.pill_origin = Some((x, y));
        }
        Ok(())
    }

    pub fn set_pill_banner(&self, app: &AppHandle, open: bool) -> Result<(), String> {
        let pill = app
            .get_webview_window("pill")
            .ok_or_else(|| "pill window unavailable".to_string())?;
        PILL_BANNER_OPEN.store(open, Ordering::Release);
        if let Ok(mut guard) = self.state.lock() {
            guard.pill_banner_open = open;
        }
        self.sync_pill_height(&pill)
    }

    pub fn set_pill_popover(&self, app: &AppHandle, expanded: bool) -> Result<(), String> {
        let pill = app
            .get_webview_window("pill")
            .ok_or_else(|| "pill window unavailable".to_string())?;
        if let Ok(mut guard) = self.state.lock() {
            guard.pill_popover_open = expanded;
        }
        self.sync_pill_height(&pill)?;

        let watch_gen = POPOVER_WATCH_GEN
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        #[cfg(target_os = "windows")]
        if expanded && let Ok(raw_hwnd) = pill.hwnd() {
            let pill_hwnd = raw_hwnd.0 as usize;
            let initial_fg = foreground_hwnd_raw();
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                watch_popover_outside_interaction(app_handle, pill_hwnd, initial_fg, watch_gen)
                    .await;
            });
        }
        #[cfg(target_os = "macos")]
        if expanded {
            let initial_pid = frontmost_pid_macos();
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                watch_popover_outside_interaction_macos(app_handle, initial_pid, watch_gen).await;
            });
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

        let (banner_open, was_hud_visible, focus_allowed, stealth_cfg) = self
            .state
            .lock()
            .map(|g| {
                (
                    g.pill_banner_open,
                    g.hud_visible,
                    g.focus_unlocked,
                    g.stealth_config.clone(),
                )
            })
            .unwrap_or_else(|_| (false, true, false, StealthConfig::default()));
        set_focusable_flag(&answer, focus_allowed);

        #[cfg(target_os = "macos")]
        {
            let pill_scale = pill.scale_factor().unwrap_or(1.0).max(0.5);
            let answer_scale = answer.scale_factor().unwrap_or(pill_scale).max(0.5);
            let (pill_lx, pill_ly) = window_logical_rect_macos(&pill)
                .map(|(lx, ly, _, _)| (lx, ly))
                .unwrap_or_else(|| {
                    pill.outer_position()
                        .map(|p| (f64::from(p.x) / pill_scale, f64::from(p.y) / pill_scale))
                        .unwrap_or((100.0, 48.0))
                });
            let pill_lh = if banner_open {
                f64::from(PILL_HEIGHT_BANNER)
            } else {
                f64::from(PILL_HEIGHT_COLLAPSED)
            };
            let pill_lw = f64::from(PILL_WIDTH_LOGICAL);
            let gap_l = f64::from(gap_px);

            let (ans_lw, ans_lh) = window_logical_rect_macos(&answer)
                .map(|(_, _, lw, lh)| {
                    if lw >= 520.0 && lh >= 280.0 {
                        (lw, lh)
                    } else {
                        (760.0, 480.0)
                    }
                })
                .unwrap_or_else(|| match answer.outer_size() {
                    Ok(sz) => {
                        let lw = f64::from(sz.width) / answer_scale;
                        let lh = f64::from(sz.height) / answer_scale;
                        if lw >= 520.0 && lh >= 280.0 {
                            (lw, lh)
                        } else {
                            (760.0, 480.0)
                        }
                    }
                    _ => (760.0, 480.0),
                });

            let mut target_lx = pill_lx - (ans_lw - pill_lw) / 2.0;
            let mut target_ly = pill_ly + pill_lh + gap_l;
            if let Ok(Some(mon)) = pill.current_monitor() {
                let m_scale = mon.scale_factor().max(0.5);
                let area = mon.work_area();
                let min_lx = f64::from(area.position.x) / m_scale;
                let min_ly = f64::from(area.position.y) / m_scale;
                let area_lw = f64::from(area.size.width) / m_scale;
                let area_lh = f64::from(area.size.height) / m_scale;
                let max_lx = min_lx + (area_lw - ans_lw).max(0.0);
                let max_ly = min_ly + (area_lh - ans_lh).max(0.0);
                target_lx = target_lx.clamp(min_lx, max_lx);
                if target_ly > max_ly {
                    let above_ly = pill_ly - ans_lh - gap_l;
                    target_ly = if above_ly >= min_ly { above_ly } else { max_ly };
                }
                target_ly = target_ly.clamp(min_ly, max_ly);
            }

            set_window_rect_logical_no_activate_macos(
                &answer, target_lx, target_ly, ans_lw, ans_lh,
            )?;
        }

        #[cfg(not(target_os = "macos"))]
        {
            let scale = pill.scale_factor().unwrap_or(1.0);
            let answer_scale = answer.scale_factor().unwrap_or(scale);
            let pill_pos = pill.outer_position().map_err(|e| e.to_string())?;
            let pill_w_physical = (f64::from(PILL_WIDTH_LOGICAL) * scale).round() as i32;
            let gap_physical = (f64::from(gap_px) * scale).round() as i32;
            let pill_logical_h = if banner_open {
                PILL_HEIGHT_BANNER
            } else {
                PILL_HEIGHT_COLLAPSED
            };
            let pill_h_physical = (f64::from(pill_logical_h) * scale).round() as i32;
            let default_w = (760.0 * scale).round() as i32;
            let default_h = (480.0 * scale).round() as i32;

            // Convert prior physical size to logical via answer's own DPI before applying Pill's monitor DPI.
            let (width_physical, answer_h_physical) = match answer.outer_size() {
                Ok(sz) => {
                    let logical_w = f64::from(sz.width) / answer_scale.max(0.5);
                    let logical_h = f64::from(sz.height) / answer_scale.max(0.5);
                    if logical_w >= 520.0 && logical_h >= 280.0 {
                        (
                            (logical_w * scale).round() as i32,
                            (logical_h * scale).round() as i32,
                        )
                    } else {
                        (default_w, default_h)
                    }
                }
                _ => (default_w, default_h),
            };

            let mut target_x = pill_pos.x - (width_physical - pill_w_physical) / 2;
            let mut target_y = pill_pos.y + pill_h_physical + gap_physical;
            if let Ok(Some(mon)) = pill.current_monitor() {
                let mon_pos = mon.position();
                let mon_w = mon.size().width as i32;
                let mon_h = mon.size().height as i32;
                let max_x = mon_pos.x + (mon_w - width_physical).max(0);
                let max_y = mon_pos.y + (mon_h - answer_h_physical).max(0);
                target_x = target_x.clamp(mon_pos.x, max_x);
                if target_y > max_y {
                    let above_y = pill_pos.y - answer_h_physical - gap_physical;
                    target_y = if above_y >= mon_pos.y { above_y } else { max_y };
                }
                target_y = target_y.clamp(mon_pos.y, max_y);
            }

            set_rect_no_activate(
                &answer,
                target_x,
                target_y,
                width_physical,
                answer_h_physical,
            )?;
        }

        let pill_visible = self.is_window_actually_visible(app, "pill");
        if should_restore_pill_with_deck(was_hud_visible, pill_visible) {
            let _ = self.sync_pill_height(&pill);
            let pill_stealth = per_window_stealth_config("pill", &stealth_cfg);
            let _ = show_no_activate(&pill, true, &pill_stealth, false);
        }
        let per_win = per_window_stealth_config("answer", &stealth_cfg);
        show_no_activate(&answer, true, &per_win, focus_allowed)?;

        if let Ok(mut guard) = self.state.lock() {
            guard.answer_open = true;
            guard.hud_visible = true;
        }
        self.emit_visibility(app);
        Ok(())
    }

    /// Opens the deck for an answer that the user did not just ask for on screen: an Auto-Watch
    /// tick, or an answer that finishes after the user hid the HUD during capture. It never
    /// shows the deck while the HUD is hidden.
    pub fn open_answer_deck_if_visible(&self, app: &AppHandle, gap_px: u32) -> Result<(), String> {
        let show_now = self
            .state
            .lock()
            .map_err(|_| "coordinator lock poisoned".to_string())?
            .deck_may_show_now();
        if show_now {
            self.open_answer_deck(app, gap_px)
        } else {
            self.emit_visibility(app);
            Ok(())
        }
    }

    pub fn close_answer_deck(&self, app: &AppHandle) -> Result<(), String> {
        if let Some(answer) = app.get_webview_window("answer") {
            set_focusable_flag(&answer, false);
            hide_instant(&answer)?;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.answer_open = false;
            guard.focus_unlocked =
                guard.settings_open || guard.onboarding_open || guard.snipper_open;
            set_focus_unlock_flag(guard.focus_unlocked);
        }
        self.emit_visibility(app);
        Ok(())
    }

    pub fn open_snipper(&self, app: &AppHandle, stealth: &StealthConfig) -> Result<(), String> {
        let snipper = app
            .get_webview_window("snipper")
            .ok_or_else(|| "snipper window unavailable".to_string())?;

        // Choose the monitor currently under the user's mouse cursor, falling back to pill/primary monitor.
        let cursor_mon = {
            #[cfg(target_os = "windows")]
            {
                cursor_position_raw().and_then(|(cx, cy)| {
                    snipper.available_monitors().ok().and_then(|mons| {
                        mons.into_iter().find(|m| {
                            let p = m.position();
                            let s = m.size();
                            cx >= p.x
                                && cx < p.x + s.width as i32
                                && cy >= p.y
                                && cy < p.y + s.height as i32
                        })
                    })
                })
            }
            #[cfg(target_os = "macos")]
            {
                cursor_position_macos().and_then(|(cx, cy)| {
                    snipper.available_monitors().ok().and_then(|mons| {
                        mons.into_iter().find(|m| {
                            let s_fac = m.scale_factor().max(1.0);
                            let p = m.position();
                            let s = m.size();
                            let lx = f64::from(p.x) / s_fac;
                            let ly = f64::from(p.y) / s_fac;
                            let lw = f64::from(s.width) / s_fac;
                            let lh = f64::from(s.height) / s_fac;
                            f64::from(cx) >= lx
                                && f64::from(cx) < lx + lw
                                && f64::from(cy) >= ly
                                && f64::from(cy) < ly + lh
                        })
                    })
                })
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                None
            }
        };

        let monitor = cursor_mon
            .or_else(|| {
                app.get_webview_window("pill")
                    .and_then(|p| p.current_monitor().ok().flatten())
            })
            .or_else(|| snipper.primary_monitor().ok().flatten());
        if let Some(m) = monitor {
            #[cfg(target_os = "macos")]
            {
                let m_scale = m.scale_factor().max(0.5);
                let pos = m.position();
                let size = m.size();
                set_window_rect_logical_no_activate_macos(
                    &snipper,
                    f64::from(pos.x) / m_scale,
                    f64::from(pos.y) / m_scale,
                    f64::from(size.width) / m_scale,
                    f64::from(size.height) / m_scale,
                )?;
            }
            #[cfg(not(target_os = "macos"))]
            {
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
        }
        let _ = app.emit_to("snipper", "hud:snipper-opened", ());
        self.set_window_visible(app, "snipper", true, true, stealth)
    }

    pub fn close_snipper(&self, app: &AppHandle, stealth: &StealthConfig) -> Result<(), String> {
        self.set_window_visible(app, "snipper", false, false, stealth)
    }

    pub fn set_window_visible(
        &self,
        app: &AppHandle,
        label: &str,
        visible: bool,
        focus: bool,
        stealth: &StealthConfig,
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
                show_focused_window(&win, stealth)?;
            } else {
                set_focusable_flag(&win, false);
                let per_win = per_window_stealth_config(label, stealth);
                show_no_activate(&win, true, &per_win, false)?;
            }
        } else {
            if matches!(label, "snipper" | "answer") {
                set_focusable_flag(&win, false);
            }
            hide_instant(&win)?;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.stealth_config = stealth.clone();
            match label {
                "answer" => guard.answer_open = visible,
                "settings" => guard.settings_open = visible,
                "snipper" => guard.snipper_open = visible,
                "onboarding" => guard.onboarding_open = visible,
                _ => {}
            }
            if visible {
                guard.hud_visible = true;
            }
            guard.focus_unlocked = guard.settings_open
                || guard.onboarding_open
                || guard.snipper_open
                || (visible && focus);
            set_focus_unlock_flag(guard.focus_unlocked);
        }
        self.emit_visibility(app);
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
            guard.stealth_config = settings.stealth.clone();
        }
        let win = app
            .get_webview_window(label)
            .ok_or_else(|| format!("window `{label}` not found"))?;
        let per_win = per_window_stealth_config(label, &settings.stealth);
        let status = apply_window_stealth_state(&win, &per_win, unlocked)?;
        if unlocked {
            #[cfg(target_os = "windows")]
            let _ = focus_window_synced(&win);
            #[cfg(target_os = "macos")]
            let _ = focus_window_synced_macos(&win);
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let _ = win.set_focus();
        }
        Ok(status)
    }

    pub fn begin_window_drag(&self, window: &WebviewWindow) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        {
            begin_window_drag_windows(window)
        }
        #[cfg(target_os = "macos")]
        {
            begin_window_drag_macos(window)
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            window.start_dragging().map_err(|e| e.to_string())
        }
    }

    fn position_pill_top_center(
        &self,
        pill: &WebviewWindow,
        logical_h: i32,
        preserve_origin: bool,
    ) -> Result<(i32, i32), String> {
        let monitor = pill
            .current_monitor()
            .map_err(|e| e.to_string())?
            .or_else(|| pill.primary_monitor().ok().flatten());

        #[cfg(target_os = "macos")]
        {
            let (area_lx, area_ly, area_lw, scale) = if let Some(m) = monitor {
                let s = m.scale_factor().max(0.5);
                let area = m.work_area();
                (
                    f64::from(area.position.x) / s,
                    f64::from(area.position.y) / s,
                    f64::from(area.size.width) / s,
                    s,
                )
            } else {
                (0.0, 28.0, 1440.0, 1.0)
            };

            let lw = f64::from(PILL_WIDTH_LOGICAL);
            let lh = f64::from(logical_h);
            let existing = if preserve_origin {
                window_logical_rect_macos(pill).map(|(x, y, _, _)| (x, y))
            } else {
                None
            };
            let lx = existing
                .map(|(x, _)| x)
                .unwrap_or_else(|| area_lx + (area_lw - lw) / 2.0);
            let ly = existing
                .map(|(_, y)| y)
                .unwrap_or(area_ly + f64::from(TOP_MARGIN_LOGICAL));

            set_window_rect_logical_no_activate_macos(pill, lx, ly, lw, lh)?;
            Ok(((lx * scale).round() as i32, (ly * scale).round() as i32))
        }

        #[cfg(not(target_os = "macos"))]
        {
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
                .filter(|_| preserve_origin);

            let x = current_x.unwrap_or_else(|| mon_x + (mon_w - physical_w) / 2);
            let y = pill
                .outer_position()
                .map(|p| p.y)
                .ok()
                .filter(|_| preserve_origin)
                .unwrap_or(mon_y + top_offset);

            set_rect_no_activate(pill, x, y, physical_w, physical_h)?;
            Ok((x, y))
        }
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
    #[cfg(target_os = "macos")]
    {
        MacosStealth.apply_with_focus_state(window, config, allow_focus)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = allow_focus;
        platform::apply_window_stealth(window, config)
    }
}

fn show_focused_window(window: &WebviewWindow, config: &StealthConfig) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        show_window_focused_synced(window, config)
    }
    #[cfg(target_os = "macos")]
    {
        show_window_focused_macos(window, config)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = config;
        let _ = window.show();
        window.set_focus().map_err(|e| e.to_string())
    }
}

fn show_no_activate(
    window: &WebviewWindow,
    topmost: bool,
    config: &StealthConfig,
    allow_focus: bool,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        show_window_no_activate(window, topmost, config, allow_focus)
    }
    #[cfg(target_os = "macos")]
    {
        show_window_no_activate_macos(window, topmost, config, allow_focus)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (topmost, config, allow_focus);
        window.show().map_err(|e| e.to_string())
    }
}

fn hide_instant(window: &WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        hide_window_instant(window)
    }
    #[cfg(target_os = "macos")]
    {
        hide_window_instant_macos(window)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        window.hide().map_err(|e| e.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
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

fn set_focusable_flag(window: &WebviewWindow, focusable: bool) {
    #[cfg(target_os = "windows")]
    {
        let _ = set_window_focusable_style(window, focusable);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = set_window_focusable_style_macos(window, focusable);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = window.set_focusable(focusable);
    }
}

#[cfg(target_os = "windows")]
async fn watch_popover_outside_interaction(
    app: AppHandle,
    pill_hwnd: usize,
    initial_fg: usize,
    generation: u64,
) {
    // Allow 240ms grace so opening click and SWP resize settle before polling outside clicks.
    tokio::time::sleep(Duration::from_millis(240)).await;
    let mut saw_mouse_down = any_mouse_button_down();
    loop {
        tokio::time::sleep(Duration::from_millis(60)).await;
        if POPOVER_WATCH_GEN.load(Ordering::Acquire) != generation {
            return;
        }
        if !is_window_visible_raw(pill_hwnd) {
            break;
        }
        let fg = foreground_hwnd_raw();
        let fg_switched = initial_fg != 0 && fg != 0 && fg != initial_fg && fg != pill_hwnd;
        let mouse_down = any_mouse_button_down();
        let clicked_outside = mouse_down && !saw_mouse_down && !cursor_inside_window_raw(pill_hwnd);
        saw_mouse_down = mouse_down;

        if fg_switched || clicked_outside {
            break;
        }
    }

    if POPOVER_WATCH_GEN.load(Ordering::Acquire) != generation {
        return;
    }
    let _ = app.emit_to("pill", "hud:collapse-popovers", ());
    if let Some(pill) = app.get_webview_window("pill") {
        let app_clone = app.clone();
        let _ = pill.run_on_main_thread(move || {
            if POPOVER_WATCH_GEN.load(Ordering::Acquire) != generation {
                return;
            }
            if let Some(pill_win) = app_clone.get_webview_window("pill") {
                let scale = pill_win.scale_factor().unwrap_or(1.0);
                let w = (f64::from(PILL_WIDTH_LOGICAL) * scale).round() as i32;
                let logical_h = if PILL_BANNER_OPEN.load(Ordering::Acquire) {
                    PILL_HEIGHT_BANNER
                } else {
                    PILL_HEIGHT_COLLAPSED
                };
                let h = (f64::from(logical_h) * scale).round() as i32;
                if let Ok(pos) = pill_win.outer_position() {
                    let _ = set_rect_no_activate(&pill_win, pos.x, pos.y, w, h);
                }
            }
        });
    }
}

#[cfg(target_os = "macos")]
async fn watch_popover_outside_interaction_macos(
    app: AppHandle,
    initial_pid: Option<i32>,
    generation: u64,
) {
    tokio::time::sleep(Duration::from_millis(240)).await;
    let mut saw_mouse_down = is_mouse_button_down_macos();
    loop {
        tokio::time::sleep(Duration::from_millis(60)).await;
        if POPOVER_WATCH_GEN.load(Ordering::Acquire) != generation {
            return;
        }
        let Some(pill) = app.get_webview_window("pill") else {
            break;
        };
        if !is_window_actually_visible_macos(&pill) {
            break;
        }
        let current_pid = frontmost_pid_macos();
        let switched_app = initial_pid.is_some()
            && current_pid.is_some()
            && current_pid != initial_pid
            && current_pid != Some(std::process::id() as i32);
        let mouse_down = is_mouse_button_down_macos();
        let clicked_outside = mouse_down && !saw_mouse_down && !cursor_inside_window_macos(&pill);
        saw_mouse_down = mouse_down;
        if switched_app || clicked_outside {
            break;
        }
    }

    if POPOVER_WATCH_GEN.load(Ordering::Acquire) != generation {
        return;
    }
    let _ = app.emit_to("pill", "hud:collapse-popovers", ());
    if let Some(pill) = app.get_webview_window("pill") {
        let logical_h = if PILL_BANNER_OPEN.load(Ordering::Acquire) {
            PILL_HEIGHT_BANNER
        } else {
            PILL_HEIGHT_COLLAPSED
        };
        if let Some((lx, ly, _, _)) = window_logical_rect_macos(&pill) {
            let _ = set_window_rect_logical_no_activate_macos(
                &pill,
                lx,
                ly,
                f64::from(PILL_WIDTH_LOGICAL),
                f64::from(logical_h),
            );
        }
    }
}

fn should_restore_hud_on_relaunch(hud_visible: bool, pill_actually_visible: bool) -> bool {
    !hud_visible || !pill_actually_visible
}

fn should_restore_pill_with_deck(hud_visible: bool, pill_actually_visible: bool) -> bool {
    !hud_visible || !pill_actually_visible
}

/// The windows that a visible HUD shows, in order: the pill, then each window that is open.
/// A hidden HUD shows none.
fn windows_to_show(
    hud_visible: bool,
    answer_open: bool,
    settings_open: bool,
    onboarding_open: bool,
) -> Vec<&'static str> {
    if !hud_visible {
        return Vec::new();
    }
    let mut labels = vec!["pill"];
    if answer_open {
        labels.push("answer");
    }
    if settings_open {
        labels.push("settings");
    }
    if onboarding_open {
        labels.push("onboarding");
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaunch_restores_hud_when_hidden_or_pill_invisible() {
        assert!(should_restore_hud_on_relaunch(false, false));
        assert!(should_restore_hud_on_relaunch(true, false));
        assert!(!should_restore_hud_on_relaunch(true, true));
    }

    #[test]
    fn reshow_brings_back_open_windows_but_not_a_hidden_hud() {
        // Install clicked in Settings, then the installer did not start.
        assert_eq!(
            windows_to_show(true, false, true, false),
            vec!["pill", "settings"]
        );
        assert_eq!(
            windows_to_show(true, true, false, true),
            vec!["pill", "answer", "onboarding"]
        );
        // The user hid the HUD during the download: nothing comes back.
        assert!(windows_to_show(false, true, true, true).is_empty());
    }

    #[test]
    fn per_window_stealth_config_never_applies_click_through_to_settings_or_onboarding() {
        let cfg = StealthConfig {
            click_through: true,
            ..Default::default()
        };

        assert!(!per_window_stealth_config("settings", &cfg).click_through);
        assert!(!per_window_stealth_config("onboarding", &cfg).click_through);
        assert!(!per_window_stealth_config("snipper", &cfg).click_through);
        assert!(per_window_stealth_config("pill", &cfg).click_through);
        assert!(per_window_stealth_config("answer", &cfg).click_through);
    }

    #[test]
    fn background_answers_do_not_show_the_deck_while_the_hud_is_hidden() {
        let mut visible = CoordinatorState::default();
        assert!(visible.deck_may_show_now());

        let mut hidden = CoordinatorState {
            hud_visible: false,
            ..CoordinatorState::default()
        };
        assert!(!hidden.deck_may_show_now());
        assert!(!hidden.hud_visible);
        // The deck is marked open, so it comes back with the next Show.
        assert!(hidden.answer_open);
    }

    #[test]
    fn stealth_hw_changed_ignores_opacity_only_slider_changes() {
        let mut next = StealthConfig {
            opacity: 0.55,
            ..Default::default()
        };
        assert!(!stealth_hw_changed(&StealthConfig::default(), &next));

        next.click_through = true;
        assert!(stealth_hw_changed(&StealthConfig::default(), &next));
    }

    #[test]
    fn initially_hidden_windows_do_not_boot_always_on_top() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        let windows = conf["app"]["windows"]
            .as_array()
            .expect("app.windows array");
        for win in windows {
            let visible = win["visible"].as_bool().unwrap_or(true);
            let always_on_top = win["alwaysOnTop"].as_bool().unwrap_or(false);
            if !visible {
                assert!(
                    !always_on_top,
                    "hidden window `{}` must not boot with alwaysOnTop=true",
                    win["label"]
                );
            }
        }
    }

    #[test]
    fn opening_answer_deck_while_hud_or_pill_hidden_restores_pill() {
        assert!(should_restore_pill_with_deck(false, false));
        assert!(should_restore_pill_with_deck(true, false));
        assert!(!should_restore_pill_with_deck(true, true));
    }
}
