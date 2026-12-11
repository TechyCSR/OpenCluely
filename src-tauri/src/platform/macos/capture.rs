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

fn monitor_bounds_physical(mon: &Monitor) -> CaptureRect {
    let scale = f64::from(mon.scale_factor().unwrap_or(1.0)).max(1.0);
    let log_x = mon.x().unwrap_or(0);
    let log_y = mon.y().unwrap_or(0);
    let img_w = mon.width().unwrap_or(0);
    let img_h = mon.height().unwrap_or(0);
    // xcap returns logical origin (x, y) and physical or logical width/height depending on version;
    // normalize cleanly after capture using the actual captured image dimensions.
    CaptureRect {
        x: (f64::from(log_x) * scale).round() as i32,
        y: (f64::from(log_y) * scale).round() as i32,
        width: img_w.max(1),
        height: img_h.max(1),
    }
}

fn find_target_monitor(
    rect: Option<CaptureRect>,
    origin_override: Option<(i32, i32)>,
) -> Result<Monitor, String> {
    let monitors = Monitor::all().map_err(|e| format!("failed enumerating macOS monitors: {e}"))?;
    if monitors.is_empty() {
        return Err("no macOS displays found".to_string());
    }

    if let Some((ox, oy)) = origin_override
        && let Some(matched) = monitors
            .iter()
            .find(|m| {
                let scale = f64::from(m.scale_factor().unwrap_or(1.0)).max(1.0);
                let px = (f64::from(m.x().unwrap_or(0)) * scale).round() as i32;
                let py = (f64::from(m.y().unwrap_or(0)) * scale).round() as i32;
                (px - ox).abs() <= 4 && (py - oy).abs() <= 4
            })
            .cloned()
    {
        return Ok(matched);
    }

    if rect.is_none()
        && let Some((cx, cy)) = cursor_position_macos()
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

        let monitor = find_target_monitor(rect, self.origin_override)?;
        let raw_img = monitor
            .capture_image()
            .map_err(|e| format!("macOS screen capture failed: {e}"))?;

        let full_w = raw_img.width();
        let full_h = raw_img.height();
        let mon_x_log = monitor.x().unwrap_or(0);
        let mon_y_log = monitor.y().unwrap_or(0);
        let mon_w_log = monitor.width().unwrap_or(full_w).max(1);
        let inferred_scale = (f64::from(full_w) / f64::from(mon_w_log)).max(1.0);
        let effective_scale = if self.scale_factor.is_finite() && self.scale_factor > 0.25 {
            self.scale_factor
        } else {
            f64::from(monitor.scale_factor().unwrap_or(inferred_scale as f32)).max(1.0)
        };

        let crop_rect = if let Some(logical) = rect {
            // Compute local physical crop relative to this display image.
            let local_desktop = CaptureRect {
                x: 0,
                y: 0,
                width: full_w,
                height: full_h,
            };
            let _mon_bounds = monitor_bounds_physical(&monitor);
            resolve_physical_rect_with_origin(
                Some(logical),
                local_desktop,
                Some((0, 0)),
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

        let _ = (mon_x_log, mon_y_log);
        Ok(CapturedFrame {
            width: final_img.width(),
            height: final_img.height(),
            scale_factor: effective_scale,
            rgba: final_img.into_raw(),
        })
    }
}
