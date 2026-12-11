pub use crate::platform::capture_common::{
    encode_frame_jpeg, fit_within, frame_fingerprint, full_screen_rect, resolve_physical_rect,
    resolve_physical_rect_with_origin,
};
use crate::platform::macos::permissions::{
    has_screen_recording_access, request_screen_recording_access,
};
use crate::platform::macos::stealth::cursor_position_macos;
use crate::platform::traits::{CaptureRect, CapturedFrame, ScreenGrabber};
use image::imageops;
use xcap::Monitor;

#[derive(Default)]
pub struct MacosScreenGrabber {
    pub scale_factor: f64,
    pub origin_override: Option<(i32, i32)>,
}

impl MacosScreenGrabber {
    pub fn with_scale_and_origin(scale_factor: f64, origin_override: Option<(i32, i32)>) -> Self {
        Self {
            scale_factor,
            origin_override,
        }
    }
}

/// Returns a monitor's origin & dimensions in Tauri's physical-pixel coordinate convention.
fn monitor_physical_bounds(mon: &Monitor) -> CaptureRect {
    let scale = f64::from(mon.scale_factor().unwrap_or(1.0)).max(1.0);
    let log_x = mon.x().unwrap_or(0);
    let log_y = mon.y().unwrap_or(0);
    let log_w = mon.width().unwrap_or(1920).max(1);
    let log_h = mon.height().unwrap_or(1080).max(1);
    CaptureRect {
        x: (f64::from(log_x) * scale).round() as i32,
        y: (f64::from(log_y) * scale).round() as i32,
        width: (f64::from(log_w) * scale).round().max(1.0) as u32,
        height: (f64::from(log_h) * scale).round().max(1.0) as u32,
    }
}

fn point_inside(px: i32, py: i32, r: CaptureRect) -> bool {
    let rx = r.x.saturating_add(r.width as i32);
    let ry = r.y.saturating_add(r.height as i32);
    px >= r.x && px < rx && py >= r.y && py < ry
}

fn find_target_monitor(origin_override: Option<(i32, i32)>) -> Result<Monitor, String> {
    let monitors = Monitor::all().map_err(|e| format!("failed enumerating macOS monitors: {e}"))?;
    if monitors.is_empty() {
        return Err("no macOS displays found".to_string());
    }

    if let Some((ox, oy)) = origin_override {
        // Match by containment inside the display's physical rect so a menu-bar/notch inset still matches cleanly.
        if let Some(matched) = monitors
            .iter()
            .find(|m| point_inside(ox, oy, monitor_physical_bounds(m)))
            .cloned()
        {
            return Ok(matched);
        }
    }

    if let Some((cx, cy)) = cursor_position_macos()
        && let Ok(mon) = Monitor::from_point(cx, cy)
    {
        return Ok(mon);
    }

    Ok(monitors
        .into_iter()
        .next()
        .expect("non-empty monitors checked above"))
}

impl ScreenGrabber for MacosScreenGrabber {
    fn capture_screen(&self, rect: Option<CaptureRect>) -> Result<CapturedFrame, String> {
        if !has_screen_recording_access() {
            let _ = request_screen_recording_access();
            return Err(
                "macOS Screen Recording permission required. Enable OpenCluely in System Settings > Privacy & Security > Screen & System Audio Recording, then try again."
                    .to_string(),
            );
        }

        let monitor = find_target_monitor(self.origin_override)?;
        let raw_img = monitor
            .capture_image()
            .map_err(|e| format!("macOS screen capture failed: {e}"))?;

        let full_w = raw_img.width();
        let full_h = raw_img.height();
        let mon_w_log = monitor.width().unwrap_or(full_w).max(1);
        let inferred_scale = (f64::from(full_w) / f64::from(mon_w_log)).max(1.0);
        // Derive DPI scale from the captured monitor itself rather than caller window DPI.
        let effective_scale = if inferred_scale > 0.25 && inferred_scale.is_finite() {
            inferred_scale
        } else {
            f64::from(monitor.scale_factor().unwrap_or(1.0)).max(1.0)
        };

        let crop_rect = if let Some(logical) = rect {
            let local_desktop = CaptureRect {
                x: 0,
                y: 0,
                width: full_w,
                height: full_h,
            };
            let mon_bounds = monitor_physical_bounds(&monitor);
            let local_origin = self
                .origin_override
                .filter(|(ox, oy)| point_inside(*ox, *oy, mon_bounds))
                .map(|(ox, oy)| {
                    (
                        ox.saturating_sub(mon_bounds.x),
                        oy.saturating_sub(mon_bounds.y),
                    )
                })
                .unwrap_or((0, 0));

            resolve_physical_rect_with_origin(
                Some(logical),
                local_desktop,
                Some(local_origin),
                effective_scale,
            )
        } else {
            CaptureRect {
                x: 0,
                y: 0,
                width: full_w,
                height: full_h,
            }
        };

        let final_img = if crop_rect.x == 0
            && crop_rect.y == 0
            && crop_rect.width == full_w
            && crop_rect.height == full_h
        {
            raw_img
        } else {
            imageops::crop_imm(
                &raw_img,
                crop_rect.x.max(0) as u32,
                crop_rect.y.max(0) as u32,
                crop_rect.width,
                crop_rect.height,
            )
            .to_image()
        };

        Ok(CapturedFrame {
            width: final_img.width(),
            height: final_img.height(),
            scale_factor: effective_scale,
            rgba: final_img.into_raw(),
        })
    }
}
