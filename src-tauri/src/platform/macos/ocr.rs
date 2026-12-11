use crate::platform::traits::{CapturedFrame, OcrEngine, OcrOutput};
use image::{ImageEncoder, codecs::png::PngEncoder};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSData, NSDictionary};
use objc2_vision::{
    VNImageOption, VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation,
    VNRequest, VNRequestTextRecognitionLevel,
};
use std::time::Instant;

/// Zero-dependency local macOS OCR fast-path backed by Apple Vision (`VNRecognizeTextRequest`).
#[derive(Default)]
pub struct MacosOcrEngine;

impl OcrEngine for MacosOcrEngine {
    fn extract_text(&self, frame: &CapturedFrame) -> Result<OcrOutput, String> {
        let started = Instant::now();
        if frame.width == 0 || frame.height == 0 || frame.rgba.is_empty() {
            return Err("empty image frame passed to OCR".to_string());
        }
        let expected_len = (frame.width as usize)
            .saturating_mul(frame.height as usize)
            .saturating_mul(4);
        if frame.rgba.len() < expected_len {
            return Err("truncated RGBA frame buffer passed to OCR".to_string());
        }

        let mut png_bytes = Vec::new();
        PngEncoder::new(&mut png_bytes)
            .write_image(
                &frame.rgba[..expected_len],
                frame.width,
                frame.height,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| format!("failed encoding PNG for Vision OCR: {e}"))?;

        let data = NSData::with_bytes(&png_bytes);
        let options: Retained<NSDictionary<VNImageOption, objc2::runtime::AnyObject>> =
            NSDictionary::new();

        let handler = unsafe {
            VNImageRequestHandler::initWithData_options(
                VNImageRequestHandler::alloc(),
                &data,
                &options,
            )
        };

        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);

        let base_req: &VNRequest = &request;
        let requests = NSArray::from_slice(&[base_req]);
        handler
            .performRequests_error(&requests)
            .map_err(|e| format!("Vision OCR execution failed: {e:?}"))?;

        let mut collected = Vec::new();
        if let Some(results) = request.results() {
            for obs in results.iter() {
                if let Ok(text_obs) = Retained::downcast::<VNRecognizedTextObservation>(obs) {
                    let candidates = text_obs.topCandidates(1);
                    if let Some(top) = candidates.firstObject() {
                        let line = top.string().to_string();
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            collected.push(trimmed.to_string());
                        }
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_frame_returns_clear_error() {
        let engine = MacosOcrEngine;
        let frame = CapturedFrame {
            width: 0,
            height: 0,
            scale_factor: 1.0,
            rgba: Vec::new(),
        };
        assert!(engine.extract_text(&frame).is_err());
    }
}
