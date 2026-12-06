use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

/// User-configurable stealth and presentation options applied across overlay surfaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StealthConfig {
    pub exclude_from_capture: bool,
    pub non_activating: bool,
    pub opaque_mode: bool,
    pub click_through: bool,
    pub lock_cursor: bool,
    pub opacity: f32,
}

impl Default for StealthConfig {
    fn default() -> Self {
        Self {
            exclude_from_capture: true,
            non_activating: true,
            opaque_mode: false,
            click_through: false,
            lock_cursor: true,
            opacity: 0.94,
        }
    }
}

/// Effective OS-level protection flags confirmed active on the current platform.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StealthStatus {
    pub capture_excluded: bool,
    pub non_activating: bool,
    pub layered_stripped: bool,
    pub summary: String,
}

impl StealthStatus {
    pub fn unsupported() -> Self {
        Self {
            capture_excluded: false,
            non_activating: false,
            layered_stripped: false,
            summary: "OS capture exclusion unavailable on this platform".to_string(),
        }
    }
}

/// Platform contract for protecting overlay windows from screen capture and focus-steal checks.
pub trait StealthOverlay {
    fn capabilities(&self) -> StealthStatus;
    fn apply(
        &self,
        window: &WebviewWindow,
        config: &StealthConfig,
    ) -> Result<StealthStatus, String>;
}

/// Logical display coordinates mapped onto physical display pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub rgba: Vec<u8>,
}

/// Cross-platform contract for DPI-normalized desktop and region grabs.
pub trait ScreenGrabber: Send + Sync {
    /// Captures `rect`, or the whole monitor under the mouse pointer when `rect` is `None`.
    fn capture_screen(&self, rect: Option<CaptureRect>) -> Result<CapturedFrame, String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrOutput {
    pub text: String,
    pub elapsed_ms: u64,
    pub line_count: usize,
}

/// Fast local OCR engine contract used before falling back to multimodal images.
pub trait OcrEngine: Send + Sync {
    fn extract_text(&self, frame: &CapturedFrame) -> Result<OcrOutput, String>;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AudioSourceKind {
    Microphone,
    Loopback,
}

#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub source: AudioSourceKind,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

/// Dual-channel audio capture contract (`You` microphone + `Interviewer` system loopback).
pub trait AudioCapture: Send + Sync {
    fn start(&self, enable_mic: bool, enable_loopback: bool) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TyperOptions {
    pub wpm: u16,
    pub trim_auto_indent: bool,
}

/// Reorders 4-byte pixel buffers between RGBA and BGRA in place using SIMD-friendly chunks.
pub fn swap_rb_channels_in_place(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
}

/// Optional humanized keystroke injector contract with abort semantics.
pub trait KeyTyper: Send + Sync {
    fn type_text(&self, text: &str, options: &TyperOptions) -> Result<(), String>;
    fn cancel(&self);
}
