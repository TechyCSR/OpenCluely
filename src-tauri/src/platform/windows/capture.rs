use crate::platform::traits::{
    CaptureRect, CapturedFrame, ScreenGrabber, swap_rb_channels_in_place,
};
use image::{ImageFormat, RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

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

    let resized = if frame.width > max_dim || frame.height > max_dim {
        imageops::resize(
            &img,
            max_dim.min(frame.width),
            ((u64::from(frame.height) * u64::from(max_dim.min(frame.width)))
                / u64::from(frame.width.max(1))) as u32,
            imageops::FilterType::Triangle,
        )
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

#[derive(Default)]
pub struct WindowsScreenGrabber {
    pub scale_factor: f64,
    pub origin_override: Option<(i32, i32)>,
}

impl WindowsScreenGrabber {
    pub fn with_scale(scale_factor: f64) -> Self {
        Self {
            scale_factor,
            origin_override: None,
        }
    }

    pub fn with_scale_and_origin(scale_factor: f64, origin_override: Option<(i32, i32)>) -> Self {
        Self {
            scale_factor,
            origin_override,
        }
    }

    pub fn virtual_desktop_bounds() -> CaptureRect {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as u32;
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as u32;
            CaptureRect {
                x,
                y,
                width: w,
                height: h,
            }
        }
    }
}

impl ScreenGrabber for WindowsScreenGrabber {
    fn capture_screen(&self, rect: Option<CaptureRect>) -> Result<CapturedFrame, String> {
        let desktop = Self::virtual_desktop_bounds();
        let target = resolve_physical_rect_with_origin(
            rect,
            desktop,
            self.origin_override,
            self.scale_factor,
        );
        let width = target.width as i32;
        let height = target.height as i32;

        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err("GetDC(NULL) failed".to_string());
            }
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(None, screen_dc);
                return Err("CreateCompatibleDC failed".to_string());
            }
            let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
            if bitmap.is_invalid() {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return Err("CreateCompatibleBitmap failed".to_string());
            }

            let old_obj = SelectObject(mem_dc, bitmap.into());
            let blt_res = BitBlt(
                mem_dc,
                0,
                0,
                width,
                height,
                Some(screen_dc),
                target.x,
                target.y,
                SRCCOPY,
            );

            let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // Top-down scanlines
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let scanlines = GetDIBits(
                mem_dc,
                bitmap,
                0,
                target.height,
                Some(pixels.as_mut_ptr().cast()),
                &mut bi,
                DIB_RGB_COLORS,
            );

            let _ = SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);

            if blt_res.is_err() || scanlines == 0 {
                return Err("BitBlt/GetDIBits screen capture failed".to_string());
            }

            // Convert Win32 BGRA pixels to standard RGBA order with opaque alpha.
            swap_rb_channels_in_place(&mut pixels);
            for px in pixels.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }

            Ok(CapturedFrame {
                width: target.width,
                height: target.height,
                scale_factor: self.scale_factor,
                rgba: pixels,
            })
        }
    }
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

        // Overhanging left/top selection trims cropped pixels rather than shifting the rectangle right/down.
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

    #[test]
    fn frame_fingerprint_changes_when_pixel_buffer_changes() {
        let a = vec![12u8; 4096];
        let mut b = a.clone();
        b[1024] = 99;
        assert_ne!(frame_fingerprint(&a), frame_fingerprint(&b));
    }
}
