pub use crate::platform::capture_common::{
    encode_frame_jpeg, fit_within, frame_fingerprint, full_screen_rect, resolve_physical_rect,
    resolve_physical_rect_with_origin,
};
use crate::platform::traits::{
    CaptureRect, CapturedFrame, ScreenGrabber, swap_rb_channels_in_place,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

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

    /// Physical bounds of the monitor under the mouse pointer (the nearest one when the pointer
    /// is off every monitor). None when the pointer position is not available.
    pub fn cursor_monitor_bounds() -> Option<CaptureRect> {
        unsafe {
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor).ok()?;
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            if monitor.is_invalid() {
                return None;
            }
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            let r = info.rcMonitor;
            Some(CaptureRect {
                x: r.left,
                y: r.top,
                width: r.right.saturating_sub(r.left).max(1) as u32,
                height: r.bottom.saturating_sub(r.top).max(1) as u32,
            })
        }
    }
}

impl ScreenGrabber for WindowsScreenGrabber {
    fn capture_screen(&self, rect: Option<CaptureRect>) -> Result<CapturedFrame, String> {
        let desktop = Self::virtual_desktop_bounds();
        let target = if rect.is_some() {
            resolve_physical_rect_with_origin(
                rect,
                desktop,
                self.origin_override,
                self.scale_factor,
            )
        } else {
            full_screen_rect(Self::cursor_monitor_bounds(), desktop)
        };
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
