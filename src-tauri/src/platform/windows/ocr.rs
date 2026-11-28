use crate::platform::traits::{
    CapturedFrame, OcrEngine as OcrEngineTrait, OcrOutput, swap_rb_channels_in_place,
};
use std::time::Instant;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::HSTRING;

/// Zero-dependency local Windows 10/11 OCR fast-path (`Windows.Media.Ocr`).
#[derive(Default)]
pub struct WindowsOcrEngine;

impl OcrEngineTrait for WindowsOcrEngine {
    fn extract_text(&self, frame: &CapturedFrame) -> Result<OcrOutput, String> {
        let started = Instant::now();
        if frame.width == 0 || frame.height == 0 || frame.rgba.is_empty() {
            return Err("empty image frame passed to OCR".to_string());
        }

        // Initialize COM MTA on worker thread if not already initialized.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

        // Convert RGBA input to BGRA8 expected by WinRT SoftwareBitmap.
        let mut bgra = frame.rgba.clone();
        swap_rb_channels_in_place(&mut bgra);

        let ibuffer = CryptographicBuffer::CreateFromByteArray(&bgra)
            .map_err(|e| format!("CryptographicBuffer failed: {e}"))?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &ibuffer,
            BitmapPixelFormat::Bgra8,
            frame.width as i32,
            frame.height as i32,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(|e| format!("SoftwareBitmap creation failed: {e}"))?;

        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .or_else(|_| {
                let lang = Language::CreateLanguage(&HSTRING::from("en-US"))?;
                OcrEngine::TryCreateFromLanguage(&lang)
            })
            .map_err(|e| format!("failed creating Windows OcrEngine: {e}"))?;

        let async_op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("RecognizeAsync start failed: {e}"))?;
        let ocr_result = async_op
            .join()
            .map_err(|e| format!("RecognizeAsync execution failed: {e}"))?;
        let lines = ocr_result
            .Lines()
            .map_err(|e| format!("failed reading OCR lines: {e}"))?;

        let mut collected = Vec::new();
        for line in &lines {
            if let Ok(text) = line.Text() {
                let s = text.to_string_lossy();
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    collected.push(trimmed.to_string());
                }
            }
        }

        let line_count = collected.len();
        Ok(OcrOutput {
            text: collected.join("\n"),
            elapsed_ms: started.elapsed().as_millis() as u64,
            line_count,
        })
    }
}
