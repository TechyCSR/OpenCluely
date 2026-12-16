use crate::platform::traits::AudioSourceKind;
use std::collections::VecDeque;
use std::path::Path;
use whisper_rs::{WhisperVadContext, WhisperVadContextParams};

pub const SILERO_VAD_MODEL_URL: &str =
    "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";

const HALLUCINATION_PHRASES: &[&str] = &[
    "thank you.",
    "thank you",
    "thanks for watching.",
    "thanks for watching",
    "thank you for watching.",
    "thank you for watching",
    "please subscribe",
    "please subscribe.",
    "bye.",
    "bye",
    "you",
    ".",
    "...",
    "subtitles by the amara.org community",
    "[blank_audio]",
    "(music)",
];

#[derive(Debug, Clone, PartialEq)]
pub enum TurnAction {
    None,
    EmitPartial {
        source: AudioSourceKind,
        samples: Vec<f32>,
    },
    FinalizeTurn {
        source: AudioSourceKind,
        samples: Vec<f32>,
    },
}

/// Pluggable speech-probability scorer (Silero VAD ONNX v5 in runtime, adaptive RMS fallback).
pub trait VadScorer: Send + Sync {
    fn speech_probability(&mut self, frame_16khz: &[f32]) -> f32;
    fn reset(&mut self);
}

/// Lightweight adaptive noise-floor RMS scorer used when ONNX Silero weights are not present yet.
pub struct AdaptiveRmsVad {
    noise_floor: f32,
}

impl Default for AdaptiveRmsVad {
    fn default() -> Self {
        Self { noise_floor: 0.008 }
    }
}

impl VadScorer for AdaptiveRmsVad {
    fn speech_probability(&mut self, frame: &[f32]) -> f32 {
        if frame.is_empty() {
            return 0.0;
        }
        let sum_sq: f32 = frame.iter().map(|&s| s * s).sum();
        let rms = (sum_sq / frame.len() as f32).sqrt();
        let threshold = (self.noise_floor * 2.6).max(0.012);
        if rms <= threshold {
            self.noise_floor = self.noise_floor * 0.96 + rms * 0.04;
            (rms / threshold) * 0.35
        } else {
            ((rms - threshold) / (threshold * 2.0) + 0.65).min(1.0)
        }
    }

    fn reset(&mut self) {
        self.noise_floor = 0.008;
    }
}

/// Native `whisper.cpp` GGML Silero VAD v5 scorer (~1.8 MB, zero external ONNX runtime).
pub struct SileroVadGgml {
    ctx: WhisperVadContext,
    context: [f32; 512],
}

impl SileroVadGgml {
    pub fn try_load(model_path: &Path) -> Result<Self, String> {
        if !model_path.is_file() {
            return Err("ggml-silero-v5.1.2.bin not downloaded".to_string());
        }
        let path_str = model_path
            .to_str()
            .ok_or_else(|| "invalid UTF-8 VAD model path".to_string())?;
        let mut params = WhisperVadContextParams::new();
        params.set_n_threads(2);
        params.set_use_gpu(false);
        let ctx = WhisperVadContext::new(path_str, params)
            .map_err(|e| format!("failed loading GGML Silero VAD model: {e}"))?;

        Ok(Self {
            ctx,
            context: [0.0f32; 512],
        })
    }
}

impl VadScorer for SileroVadGgml {
    fn speech_probability(&mut self, frame_16khz: &[f32]) -> f32 {
        if frame_16khz.is_empty() {
            return 0.0;
        }

        // Feed overlapping 1024-sample window (64ms) for stable Silero neural state detection.
        let mut window = Vec::with_capacity(self.context.len() + frame_16khz.len());
        window.extend_from_slice(&self.context);
        window.extend_from_slice(frame_16khz);

        let tail_start = frame_16khz.len().saturating_sub(self.context.len());
        let copy_len = frame_16khz.len().min(self.context.len());
        if copy_len > 0 {
            self.context.copy_within(copy_len.., 0);
            self.context[512 - copy_len..].copy_from_slice(&frame_16khz[tail_start..]);
        }

        if self.ctx.detect_speech(&window).is_err() {
            return 0.0;
        }
        self.ctx
            .probabilities()
            .iter()
            .copied()
            .fold(0.0f32, f32::max)
            .clamp(0.0, 1.0)
    }

    fn reset(&mut self) {
        self.context.fill(0.0);
    }
}

/// Acoustic turn detector preventing mid-pause question splitting and providing a drain barrier.
pub struct TurnDetector {
    sample_rate: u32,
    silence_hangover_ms: u32,
    min_speech_ms: u32,
    max_segment_ms: u32,
    partial_interval_samples: usize,
    pre_roll_samples: usize,
    active: bool,
    silence_accum_ms: u32,
    samples_since_partial: usize,
    pre_roll: VecDeque<f32>,
    utterance: Vec<f32>,
    active_source: AudioSourceKind,
    speech_threshold: f32,
}

impl TurnDetector {
    pub fn new(sample_rate: u32, silence_hangover_ms: u32) -> Self {
        let rate = sample_rate.max(8000);
        let pre_roll_samples = ((rate as usize) * 250) / 1000;
        let partial_interval_samples = ((rate as usize) * 900) / 1000;
        Self {
            sample_rate: rate,
            silence_hangover_ms: silence_hangover_ms.clamp(400, 5000),
            min_speech_ms: 280,
            max_segment_ms: 20_000,
            partial_interval_samples,
            pre_roll_samples,
            active: false,
            silence_accum_ms: 0,
            samples_since_partial: 0,
            pre_roll: VecDeque::with_capacity(pre_roll_samples + 1024),
            utterance: Vec::new(),
            active_source: AudioSourceKind::Microphone,
            speech_threshold: 0.48,
        }
    }

    pub fn set_silence_hangover_ms(&mut self, hangover_ms: u32) {
        self.silence_hangover_ms = hangover_ms.clamp(400, 5000);
    }

    /// Pauses no longer end a turn: it stays open until `drain` (the user stops listening).
    // shortcut: a 10-minute cap still ends a turn, so a forgotten mic cannot grow memory without limit.
    pub fn hold_until_stop(&mut self) {
        self.silence_hangover_ms = u32::MAX;
        self.max_segment_ms = 600_000;
    }

    /// Feeds one PCM frame (`~32ms` recommended) and returns a live partial or finalized turn.
    pub fn push_frame(
        &mut self,
        source: AudioSourceKind,
        samples: &[f32],
        speech_prob: f32,
    ) -> TurnAction {
        if samples.is_empty() {
            return TurnAction::None;
        }
        let frame_ms = ((samples.len() as u64 * 1000) / u64::from(self.sample_rate)).max(1) as u32;
        let is_speech = speech_prob >= self.speech_threshold;

        if !self.active {
            for &s in samples {
                if self.pre_roll.len() >= self.pre_roll_samples {
                    self.pre_roll.pop_front();
                }
                self.pre_roll.push_back(s);
            }

            if is_speech {
                self.active = true;
                self.active_source = source;
                self.silence_accum_ms = 0;
                self.samples_since_partial = samples.len();
                self.utterance.clear();
                self.utterance.extend(self.pre_roll.iter().copied());
                self.pre_roll.clear();
            }
            return TurnAction::None;
        }

        if source != self.active_source && !is_speech {
            return TurnAction::None;
        }

        self.utterance.extend_from_slice(samples);
        self.samples_since_partial += samples.len();

        let total_ms = ((self.utterance.len() as u64 * 1000) / u64::from(self.sample_rate)) as u32;
        if total_ms >= self.max_segment_ms {
            return self.finalize_internal();
        }

        if is_speech {
            self.silence_accum_ms = 0;
            if self.samples_since_partial >= self.partial_interval_samples {
                self.samples_since_partial = 0;
                return TurnAction::EmitPartial {
                    source: self.active_source,
                    samples: self.utterance.clone(),
                };
            }
            return TurnAction::None;
        }

        self.silence_accum_ms += frame_ms;
        if self.silence_accum_ms >= self.silence_hangover_ms {
            return self.finalize_internal();
        }

        TurnAction::None
    }

    /// Drains any active buffered speech immediately (called on manual stop / hotkey trigger).
    pub fn drain(&mut self) -> TurnAction {
        if !self.active {
            return TurnAction::None;
        }
        self.finalize_internal()
    }

    fn finalize_internal(&mut self) -> TurnAction {
        let total_ms = ((self.utterance.len() as u64 * 1000) / u64::from(self.sample_rate)) as u32;
        let out = std::mem::take(&mut self.utterance);
        let source = self.active_source;
        self.active = false;
        self.silence_accum_ms = 0;
        self.samples_since_partial = 0;
        self.pre_roll.clear();

        if total_ms < self.min_speech_ms || out.is_empty() {
            return TurnAction::None;
        }
        TurnAction::FinalizeTurn {
            source,
            samples: out,
        }
    }
}

/// Drops common Whisper hallucination strings generated on quiet background audio.
pub fn is_whisper_hallucination(transcript: &str) -> bool {
    let trimmed = transcript.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized = trimmed.to_lowercase();
    HALLUCINATION_PHRASES.contains(&normalized.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(samples: usize, amplitude: f32) -> Vec<f32> {
        vec![amplitude; samples]
    }

    #[test]
    fn turn_detector_tolerates_short_pause_then_finalizes_on_hangover() {
        let mut detector = TurnDetector::new(16_000, 800);
        let chunk_50ms = frame(800, 0.2);
        let silent_50ms = frame(800, 0.0);

        for _ in 0..8 {
            let _ = detector.push_frame(AudioSourceKind::Loopback, &chunk_50ms, 0.9);
        }
        for _ in 0..6 {
            let act = detector.push_frame(AudioSourceKind::Loopback, &silent_50ms, 0.05);
            assert!(!matches!(act, TurnAction::FinalizeTurn { .. }));
        }
        for _ in 0..3 {
            let _ = detector.push_frame(AudioSourceKind::Loopback, &chunk_50ms, 0.95);
        }
        let mut finalized = None;
        for _ in 0..17 {
            if let TurnAction::FinalizeTurn { source, samples } =
                detector.push_frame(AudioSourceKind::Loopback, &silent_50ms, 0.05)
            {
                finalized = Some((source, samples.len()));
                break;
            }
        }
        let (src, len) = finalized.expect("expected finalized turn after silence hangover");
        assert_eq!(src, AudioSourceKind::Loopback);
        assert!(len >= 16_000);
    }

    #[test]
    fn turn_detector_hold_until_stop_ignores_pauses() {
        let mut detector = TurnDetector::new(16_000, 800);
        detector.hold_until_stop();
        let speech = vec![0.3f32; 1600];
        let silence = vec![0.0f32; 1600];
        for _ in 0..10 {
            let _ = detector.push_frame(AudioSourceKind::Loopback, &speech, 0.9);
        }
        for _ in 0..100 {
            let act = detector.push_frame(AudioSourceKind::Loopback, &silence, 0.05);
            assert!(
                !matches!(act, TurnAction::FinalizeTurn { .. }),
                "a pause ended the turn"
            );
        }
        assert!(matches!(detector.drain(), TurnAction::FinalizeTurn { .. }));
    }

    #[test]
    fn turn_detector_drain_flushes_manual_stop() {
        let mut detector = TurnDetector::new(16_000, 1800);
        let chunk_100ms = frame(1600, 0.25);
        for _ in 0..5 {
            let _ = detector.push_frame(AudioSourceKind::Microphone, &chunk_100ms, 0.9);
        }
        match detector.drain() {
            TurnAction::FinalizeTurn { source, samples } => {
                assert_eq!(source, AudioSourceKind::Microphone);
                assert!(samples.len() >= 1600 * 4);
            }
            other => panic!("expected FinalizeTurn, got {other:?}"),
        }
    }

    #[test]
    fn hallucination_filter_catches_common_artifacts_but_keeps_real_text() {
        assert!(is_whisper_hallucination("  Thanks for watching.  "));
        assert!(is_whisper_hallucination("[BLANK_AUDIO]"));
        assert!(!is_whisper_hallucination(
            "How does a B-tree handle page splits?"
        ));
    }
}
