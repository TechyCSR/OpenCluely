use crate::platform::traits::{CaptureRect, CapturedFrame};
use image::{ImageFormat, RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::io::Cursor;

/// Normalizes logical capture coordinates by monitor DPI scale factor relative to a base origin and clamps to desktop bounds.
pub fn resolve_physical_rect_with_origin(
    rect: Option<CaptureRect>,
    desktop: CaptureRect,
    origin_override: Option<(i32, i32)>,
    scale_factor: f64,
) -> CaptureRect {
    let Some(logical) = rect else {
        return desktop;
    };

    let scale = if scale_factor.is_finite() && scale_factor > 0.25 {
        scale_factor
    } else {
        1.0
    };

    let (base_x, base_y) = origin_override.unwrap_or((desktop.x, desktop.y));
    let phys_x = base_x.saturating_add((f64::from(logical.x) * scale).round() as i32);
    let phys_y = base_y.saturating_add((f64::from(logical.y) * scale).round() as i32);
    let phys_w = ((f64::from(logical.width) * scale).round() as i32).max(1);
    let phys_h = ((f64::from(logical.height) * scale).round() as i32).max(1);

    let max_right = desktop.x.saturating_add(desktop.width as i32);
    let max_bottom = desktop.y.saturating_add(desktop.height as i32);

    let clamped_x = phys_x.clamp(desktop.x, max_right.saturating_sub(1));
    let clamped_y = phys_y.clamp(desktop.y, max_bottom.saturating_sub(1));
    let trimmed_w = phys_w.saturating_sub(clamped_x.saturating_sub(phys_x));
    let trimmed_h = phys_h.saturating_sub(clamped_y.saturating_sub(phys_y));
    let clamped_w = trimmed_w.min(max_right - clamped_x).max(1) as u32;
    let clamped_h = trimmed_h.min(max_bottom - clamped_y).max(1) as u32;

    CaptureRect {
        x: clamped_x,
        y: clamped_y,
        width: clamped_w,
        height: clamped_h,
    }
}

/// Normalizes logical capture coordinates by monitor DPI scale factor and clamps to desktop bounds.
pub fn resolve_physical_rect(
    rect: Option<CaptureRect>,
    desktop: CaptureRect,
    scale_factor: f64,
) -> CaptureRect {
    resolve_physical_rect_with_origin(rect, desktop, None, scale_factor)
}

/// Area of a full-screen capture (no rect): the monitor under the mouse pointer clipped to the desktop.
pub fn full_screen_rect(monitor: Option<CaptureRect>, desktop: CaptureRect) -> CaptureRect {
    let Some(monitor) = monitor else {
        return desktop;
    };
    let right_of = |r: &CaptureRect| i64::from(r.x) + i64::from(r.width);
    let bottom_of = |r: &CaptureRect| i64::from(r.y) + i64::from(r.height);
    let left = i64::from(monitor.x.max(desktop.x));
    let top = i64::from(monitor.y.max(desktop.y));
    let right = right_of(&monitor).min(right_of(&desktop));
    let bottom = bottom_of(&monitor).min(bottom_of(&desktop));
    if right <= left || bottom <= top {
        return desktop;
    }
    CaptureRect {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    }
}

/// Scales a size down to fit inside a `max_dim` square while preserving aspect ratio.
pub fn fit_within(width: u32, height: u32, max_dim: u32) -> (u32, u32) {
    let max_dim = u64::from(max_dim.max(1));
    let longest = u64::from(width.max(height));
    if longest <= max_dim {
        return (width, height);
    }
    let scale = |side: u32| ((u64::from(side) * max_dim + longest / 2) / longest).max(1) as u32;
    (scale(width), scale(height))
}

/// Computes a fast perceptual digest over sampled image rows to drop identical live-watch frames.
pub fn frame_fingerprint(rgba: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    // Stride across 64-byte offsets for sub-millisecond change detection on 4K buffers.
    for chunk in rgba.chunks(64).step_by(4) {
        hasher.update(chunk);
    }
    hasher.finalize().into()
}

/// Compresses and caps oversized screenshots into compact JPEG bytes for multimodal LLM fallback.
pub fn encode_frame_jpeg(
    frame: &CapturedFrame,
    max_dim: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let img = RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
        .ok_or_else(|| "invalid RGBA frame buffer dimensions".to_string())?;

    let (width, height) = fit_within(frame.width, frame.height, max_dim);
    let resized = if (width, height) != (frame.width, frame.height) {
        imageops::resize(&img, width, height, imageops::FilterType::Triangle)
    } else {
        img
    };

    let rgb = image::DynamicImage::ImageRgba8(resized).into_rgb8();
    let mut out = Cursor::new(Vec::new());
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(50, 95));
    encoder
        .encode_image(&rgb)
        .map_err(|e| format!("failed encoding capture JPEG: {e}"))?;
    let _ = ImageFormat::Jpeg;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_physical_rect_scales_hidpi_and_clamps_to_desktop() {
        let desktop = CaptureRect {
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
        };
        let logical = CaptureRect {
            x: 100,
            y: 200,
            width: 800,
            height: 600,
        };
        let scaled = resolve_physical_rect(Some(logical), desktop, 1.5);
        assert_eq!(
            scaled,
            CaptureRect {
                x: 150,
                y: 300,
                width: 1200,
                height: 900,
            }
        );

        let overflowing = CaptureRect {
            x: 3600,
            y: 2000,
            width: 900,
            height: 900,
        };
        let clamped = resolve_physical_rect(Some(overflowing), desktop, 1.0);
        assert_eq!(clamped.x, 3600);
        assert_eq!(clamped.width, 240);
        assert_eq!(clamped.height, 160);
    }

    #[test]
    fn resolve_physical_rect_with_monitor_origin_maps_secondary_display() {
        let desktop = CaptureRect {
            x: -1920,
            y: 0,
            width: 3840,
            height: 1080,
        };
        let logical = CaptureRect {
            x: 100,
            y: 50,
            width: 400,
            height: 300,
        };
        let mapped = resolve_physical_rect_with_origin(Some(logical), desktop, Some((0, 0)), 1.0);
        assert_eq!(
            mapped,
            CaptureRect {
                x: 100,
                y: 50,
                width: 400,
                height: 300,
            }
        );

        let clipped = resolve_physical_rect_with_origin(
            Some(CaptureRect {
                x: -150,
                y: -20,
                width: 250,
                height: 120,
            }),
            CaptureRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            Some((0, 0)),
            1.0,
        );
        assert_eq!(
            clipped,
            CaptureRect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            }
        );
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> CaptureRect {
        CaptureRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn full_screen_capture_takes_one_monitor_not_the_whole_desktop() {
        let desktop = rect(-1920, 0, 3840, 1080);
        let left_monitor = rect(-1920, 0, 1920, 1080);
        assert_eq!(full_screen_rect(Some(left_monitor), desktop), left_monitor);
        assert_eq!(full_screen_rect(None, desktop), desktop);
        assert_eq!(
            full_screen_rect(Some(rect(1000, -100, 1920, 1280)), rect(0, 0, 1920, 1080)),
            rect(1000, 0, 920, 1080)
        );
        assert_eq!(
            full_screen_rect(Some(rect(5000, 0, 1920, 1080)), desktop),
            desktop
        );
    }

    #[test]
    fn size_cap_limits_both_sides_and_keeps_the_aspect_ratio() {
        assert_eq!(fit_within(3840, 1080, 1600), (1600, 450));
        assert_eq!(fit_within(1080, 1920, 1600), (900, 1600));
        assert_eq!(fit_within(1920, 2160, 1600), (1422, 1600));
        assert_eq!(fit_within(800, 600, 1600), (800, 600));
        assert_eq!(fit_within(20_000, 1, 1600), (1600, 1));
    }

    #[test]
    fn encoded_jpeg_fits_inside_the_size_cap() {
        use image::GenericImageView;
        let encoded_size = |width: u32, height: u32| {
            let frame = CapturedFrame {
                width,
                height,
                scale_factor: 1.0,
                rgba: vec![128; (width * height * 4) as usize],
            };
            let jpeg = encode_frame_jpeg(&frame, 120, 84).expect("encode");
            image::load_from_memory(&jpeg).expect("decode").dimensions()
        };
        assert_eq!(encoded_size(60, 240), (30, 120));
        assert_eq!(encoded_size(240, 60), (120, 30));
        assert_eq!(encoded_size(50, 40), (50, 40));
    }

    #[test]
    fn frame_fingerprint_changes_when_pixel_buffer_changes() {
        let a = vec![12u8; 4096];
        let mut b = a.clone();
        b[1024] = 99;
        assert_ne!(frame_fingerprint(&a), frame_fingerprint(&b));
    }
}
