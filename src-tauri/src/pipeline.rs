use crate::ai::providers::{ChatMessage, InferenceRequest};
use crate::ai::router::{StreamDelta, run_with_failover};
use crate::config::secrets;
use crate::config::settings::{AppSettings, AudioSourceMode, SttEngineMode};
use crate::platform::traits::{
    AudioCapture, AudioChunk, AudioSourceKind, CaptureRect, CapturedFrame, OcrEngine, ScreenGrabber,
};
use crate::skills::loader::resolve_system_prompt;
use crate::skills::profile::CandidateProfile;
use crate::stt::cloud_stt;
use crate::stt::vad::{AdaptiveRmsVad, SileroVadGgml, TurnAction, TurnDetector, VadScorer};
use crate::stt::whisper::{WhisperEngine, model_metadata};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc;
use tracing::warn;

#[cfg(target_os = "windows")]
use crate::platform::windows::{
    audio::WindowsAudioCapture,
    capture::{WindowsScreenGrabber, encode_frame_jpeg, frame_fingerprint},
    ocr::WindowsOcrEngine,
};

const MAX_HISTORY_MESSAGES: usize = 30;
const MAX_DROPPED_TEXT_BYTES: u64 = 512 * 1024;
const MAX_DROPPED_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

static NEXT_TRANSCRIPT_TURN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DroppedFileKind {
    Text,
    Image,
}

#[derive(Debug, Clone)]
pub struct PreparedDropPrompt {
    pub preview: String,
    pub prompt: String,
    pub ocr_elapsed_ms: Option<u64>,
    pub image_jpeg: Option<Vec<u8>>,
}

/// Validates and classifies an OS-dropped file path by canonical lowercase extension.
pub fn classify_dropped_file(path: &Path) -> Result<DroppedFileKind, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "txt" | "md" | "markdown" | "json" | "csv" | "log" | "rs" | "py" | "ts" | "js" | "jsx"
        | "tsx" | "cpp" | "cc" | "c" | "h" | "hpp" | "java" | "go" | "cs" | "sql" | "yaml"
        | "yml" | "toml" | "sh" => Ok(DroppedFileKind::Text),
        "png" | "jpg" | "jpeg" | "webp" => Ok(DroppedFileKind::Image),
        "" => Err(
            "Dropped file has no extension; drop a .txt/.md/code file or PNG/JPEG/WEBP screenshot"
                .to_string(),
        ),
        other => Err(format!(
            "Unsupported dropped file `.{other}` (supported: text/code files and PNG/JPEG/WEBP images)"
        )),
    }
}

/// Reads a bounded UTF-8 text/code/resume file after validating extension and size.
pub fn read_dropped_text_file(path: &Path) -> Result<String, String> {
    if classify_dropped_file(path)? != DroppedFileKind::Text {
        return Err("Drop a UTF-8 text or markdown file (.txt, .md, code)".to_string());
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed inspecting dropped file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err("Dropped item is not a regular file".to_string());
    }
    if meta.len() > MAX_DROPPED_TEXT_BYTES {
        return Err(format!(
            "Dropped text file exceeds {} KB limit",
            MAX_DROPPED_TEXT_BYTES / 1024
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("Failed reading UTF-8 text file: {e}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptEventPayload {
    pub id: String,
    pub speaker: &'static str,
    pub text: String,
    pub is_final: bool,
    pub timestamp: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    pub skipped_unchanged: bool,
    pub used_ocr_fast_path: bool,
    pub ocr_elapsed_ms: Option<u64>,
    pub ocr_preview: String,
}

pub struct PipelineRuntime {
    /// Short requests (cloud STT, key checks) with a 90 s total limit.
    pub http_client: reqwest::Client,
    /// Streamed AI answers: no total limit, only connect and idle limits.
    pub stream_client: reqwest::Client,
    pub download_client: reqwest::Client,
    pub whisper: Arc<WhisperEngine>,
    pub models_dir: PathBuf,
    pub history: Mutex<Vec<ChatMessage>>,
    pub last_watch_hash: Mutex<Option<[u8; 32]>>,
    audio_worker: Mutex<Option<ActiveAudioPipeline>>,
}

struct ActiveAudioPipeline {
    #[cfg(target_os = "windows")]
    capture: WindowsAudioCapture,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    task: tauri::async_runtime::JoinHandle<()>,
}

pub struct PromptRunInput {
    pub request_id: String,
    pub prompt: String,
    pub image_jpeg: Option<Vec<u8>>,
    pub history_override: Option<Vec<ChatMessage>>,
}

impl PipelineRuntime {
    pub fn new(models_dir: PathBuf) -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .expect("failed building reqwest HTTPS client");

        // A total timeout also covers the streamed body, so it cut long answers at 90 s. Only
        // fail when the connection cannot open or the stream stays silent for too long.
        let stream_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("failed building reqwest AI streaming client");

        // Large GGML model downloads must not hit a 90s whole-request cap mid-stream.
        let download_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("failed building reqwest model download client");

        Self {
            http_client,
            stream_client,
            download_client,
            whisper: Arc::new(WhisperEngine::new(models_dir.clone())),
            models_dir,
            history: Mutex::new(Vec::new()),
            last_watch_hash: Mutex::new(None),
            audio_worker: Mutex::new(None),
        }
    }

    /// Replaces the model history. This runs after every answer, so it must not touch the
    /// Auto-Watch baseline: clearing it here made Auto-Watch send the same screen forever.
    pub fn set_history(&self, messages: Vec<ChatMessage>) {
        if let Ok(mut guard) = self.history.lock() {
            *guard = messages;
            while guard.len() > MAX_HISTORY_MESSAGES {
                guard.remove(0);
            }
        }
    }

    /// Lets Auto-Watch send the current screen once more, for example to a newly selected chat.
    pub fn reset_watch_baseline(&self) {
        if let Ok(mut hash) = self.last_watch_hash.lock() {
            *hash = None;
        }
    }

    pub fn clear_history(&self) {
        self.set_history(Vec::new());
        self.reset_watch_baseline();
    }

    pub fn push_history_turn(&self, user: String, assistant: String) {
        if let Ok(mut guard) = self.history.lock() {
            guard.push(ChatMessage {
                role: "user".to_string(),
                text: user,
            });
            guard.push(ChatMessage {
                role: "assistant".to_string(),
                text: assistant,
            });
            while guard.len() > MAX_HISTORY_MESSAGES {
                guard.remove(0);
            }
        }
    }

    pub fn snapshot_history(&self) -> Vec<ChatMessage> {
        self.history.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn start_listening(&self, app: AppHandle, settings: AppSettings) -> Result<(), String> {
        self.stop_listening()?;

        // Pre-flight check voice backend readiness so the user gets immediate actionable feedback instead of silent failure.
        match settings.stt_engine {
            SttEngineMode::LocalWhisper => {
                let model_path = self.whisper.model_path(settings.whisper_model);
                if !model_path.is_file() {
                    let (filename, _, _) = model_metadata(settings.whisper_model);
                    return Err(format!(
                        "Offline voice model `{filename}` isn't downloaded yet. Open Settings -> Audio & Whisper to download it, or switch Voice Recognition Engine to Groq Whisper."
                    ));
                }
            }
            SttEngineMode::GroqWhisper if secrets::load_api_key("groq").is_none() => {
                return Err("Groq Whisper needs a Groq API key in Settings -> AI Models (or switch to Offline Voice).".to_string());
            }
            SttEngineMode::Deepgram if secrets::load_api_key("deepgram").is_none() => {
                return Err(
                    "Deepgram STT needs a Deepgram key in Settings -> Audio & Whisper.".to_string(),
                );
            }
            SttEngineMode::AzureRest
                if secrets::load_api_key("azure_speech").is_none()
                    || secrets::load_api_key("azure_region")
                        .as_deref()
                        .map(str::trim)
                        .is_none_or(str::is_empty) =>
            {
                return Err(
                    "Azure Speech STT needs both an Azure Speech key and region in Settings -> Audio & Whisper."
                        .to_string(),
                );
            }
            _ => {}
        }

        #[cfg(target_os = "windows")]
        {
            let (tx, mut rx) = mpsc::unbounded_channel::<AudioChunk>();
            let (err_tx, mut err_rx) = mpsc::unbounded_channel::<(AudioSourceKind, String)>();
            let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
            let capture = WindowsAudioCapture::with_error_channel(tx, err_tx);
            let (mic_on, loopback_on) = match settings.audio_source_mode {
                AudioSourceMode::Mic => (true, false),
                AudioSourceMode::Loopback => (false, true),
                AudioSourceMode::Dual => (true, true),
            };
            capture.start(mic_on, loopback_on)?;

            let mut active_channels = usize::from(mic_on) + usize::from(loopback_on);
            let whisper = Arc::clone(&self.whisper);
            let http = self.http_client.clone();
            let silero_path = self.models_dir.join("ggml-silero-v5.1.2.bin");
            let task = tauri::async_runtime::spawn(async move {
                let load_scorer = || -> Box<dyn VadScorer> {
                    match SileroVadGgml::try_load(&silero_path) {
                        Ok(vad) => Box::new(vad),
                        Err(_) => Box::new(AdaptiveRmsVad::default()),
                    }
                };
                // Keep independent VAD and TurnDetector state per channel so Dual mode never mixes sources.
                let mut mic_scorer = load_scorer();
                let mut loop_scorer = load_scorer();
                let mut mic_detector = TurnDetector::new(16_000, settings.vad_silence_ms);
                let mut loop_detector = TurnDetector::new(16_000, settings.vad_silence_ms);
                let mut mic_buf = Vec::<f32>::with_capacity(1024);
                let mut loop_buf = Vec::<f32>::with_capacity(1024);
                let mut last_err_emit = std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_secs(10))
                    .unwrap_or_else(std::time::Instant::now);

                loop {
                    tokio::select! {
                        maybe_chunk = rx.recv() => {
                            let Some(chunk) = maybe_chunk else { break; };
                            let (buf, scorer, detector) = match chunk.source {
                                AudioSourceKind::Microphone => (&mut mic_buf, &mut mic_scorer, &mut mic_detector),
                                AudioSourceKind::Loopback => (&mut loop_buf, &mut loop_scorer, &mut loop_detector),
                            };
                            buf.extend_from_slice(&chunk.samples);

                            while buf.len() >= 512 {
                                let frame: Vec<f32> = buf.drain(..512).collect();
                                let prob = scorer.speech_probability(&frame);
                                match detector.push_frame(chunk.source, &frame, prob) {
                                    TurnAction::None => {}
                                    TurnAction::EmitPartial { source, samples } => {
                                        let turn_seq = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
                                        match transcribe_turn(&whisper, &http, &settings, samples).await {
                                            Ok(text) if !text.is_empty() => {
                                                let _ = app.emit(
                                                    "hud:transcript-line",
                                                    TranscriptEventPayload {
                                                        id: format!("live-{turn_seq}"),
                                                        speaker: speaker_label(source),
                                                        text,
                                                        is_final: false,
                                                        timestamp: now_ms(),
                                                    },
                                                );
                                            }
                                            Err(err) => {
                                                warn!(error = %err, "partial transcription warning");
                                            }
                                            _ => {}
                                        }
                                    }
                                    TurnAction::FinalizeTurn { source, samples } => {
                                        let turn_seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
                                        match transcribe_turn(&whisper, &http, &settings, samples).await {
                                            Ok(text) if !text.is_empty() => {
                                                let _ = app.emit(
                                                    "hud:transcript-line",
                                                    TranscriptEventPayload {
                                                        id: format!("turn-{turn_seq}"),
                                                        speaker: speaker_label(source),
                                                        text,
                                                        is_final: true,
                                                        timestamp: now_ms(),
                                                    },
                                                );
                                            }
                                            Err(err) => {
                                                warn!(error = %err, "final transcription failed");
                                                if last_err_emit.elapsed().as_secs() >= 5 {
                                                    last_err_emit = std::time::Instant::now();
                                                    let _ = app.emit("hud:audio-error", &err);
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        }
                        maybe_err = err_rx.recv() => {
                            if let Some((src, err)) = maybe_err {
                                active_channels = active_channels.saturating_sub(1);
                                let label = match src {
                                    AudioSourceKind::Microphone => "Microphone audio disconnected/unavailable",
                                    AudioSourceKind::Loopback => "Speaker loopback audio unavailable",
                                };
                                let _ = app.emit("hud:audio-error", format!("{label}: {err}"));
                                if active_channels == 0 {
                                    let _ = app.emit("hud:listening-changed", false);
                                    break;
                                }
                            }
                        }
                        _ = &mut stop_rx => {
                            // Drain any remaining queued chunks without blocking, then flush active utterances.
                            while let Ok(chunk) = rx.try_recv() {
                                let (buf, scorer, detector) = match chunk.source {
                                    AudioSourceKind::Microphone => (&mut mic_buf, &mut mic_scorer, &mut mic_detector),
                                    AudioSourceKind::Loopback => (&mut loop_buf, &mut loop_scorer, &mut loop_detector),
                                };
                                buf.extend_from_slice(&chunk.samples);
                                while buf.len() >= 512 {
                                    let frame: Vec<f32> = buf.drain(..512).collect();
                                    let prob = scorer.speech_probability(&frame);
                                    let _ = detector.push_frame(chunk.source, &frame, prob);
                                }
                            }
                            break;
                        }
                    }
                }

                // Flush trailing buffered speech immediately on both channels when stopping.
                for detector in [&mut mic_detector, &mut loop_detector] {
                    if let TurnAction::FinalizeTurn { source, samples } = detector.drain() {
                        let turn_seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
                        match transcribe_turn(&whisper, &http, &settings, samples).await {
                            Ok(text) if !text.is_empty() => {
                                let _ = app.emit(
                                    "hud:transcript-line",
                                    TranscriptEventPayload {
                                        id: format!("turn-{turn_seq}"),
                                        speaker: speaker_label(source),
                                        text,
                                        is_final: true,
                                        timestamp: now_ms(),
                                    },
                                );
                            }
                            Err(err) => warn!(error = %err, "drain transcription warning"),
                            _ => {}
                        }
                    }
                }
            });

            if let Ok(mut guard) = self.audio_worker.lock() {
                *guard = Some(ActiveAudioPipeline {
                    capture,
                    stop_tx: Some(stop_tx),
                    task,
                });
            }
            Ok(())
        }

        #[cfg(not(target_os = "windows"))]
        {
            let _ = (app, settings);
            Err("Audio capture implemented on Windows in Milestone 1".to_string())
        }
    }

    pub fn stop_listening(&self) -> Result<(), String> {
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(mut worker) = taken {
            #[cfg(target_os = "windows")]
            {
                let _ = worker.capture.stop();
            }
            if let Some(stop_tx) = worker.stop_tx.take() {
                // Signal worker to drain buffered speech via TurnDetector::drain() and exit cleanly.
                let _ = stop_tx.send(());
                let handle = worker.task;
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(6), handle).await;
                });
            } else {
                worker.task.abort();
            }
        }
        Ok(())
    }

    /// True while a voice listener runs (its worker has not ended on its own).
    pub fn is_listening(&self) -> bool {
        self.audio_worker
            .lock()
            .map(|guard| {
                guard
                    .as_ref()
                    .is_some_and(|worker| !worker.task.inner().is_finished())
            })
            .unwrap_or(false)
    }

    /// Panic stop: ends capture at once and drops queued audio without transcribing it, so no
    /// speech goes to a cloud STT after a panic.
    pub fn abort_listening(&self) -> Result<(), String> {
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(worker) = taken {
            #[cfg(target_os = "windows")]
            {
                let _ = worker.capture.stop();
            }
            worker.task.abort();
        }
        Ok(())
    }

    pub async fn run_prompt_with_stream<F>(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        profile: &CandidateProfile,
        input: PromptRunInput,
        mut on_delta: F,
    ) -> Result<String, String>
    where
        F: FnMut(StreamDelta),
    {
        let sys_prompt = resolve_system_prompt(
            Some(app),
            &settings.active_skill,
            &settings.coding_language,
            Some(&profile.to_prompt_context()),
        );
        let using_override = input.history_override.is_some();
        let history = input
            .history_override
            .unwrap_or_else(|| self.snapshot_history());
        let req = InferenceRequest {
            system_prompt: sys_prompt,
            history,
            user_prompt: input.prompt.clone(),
            image_jpeg: input.image_jpeg,
        };

        let mut full_answer = String::new();
        run_with_failover(
            &self.stream_client,
            &settings.routes,
            &input.request_id,
            &req,
            |delta| {
                if delta.kind == "chunk"
                    && let Some(t) = &delta.text
                {
                    full_answer.push_str(t);
                }
                on_delta(delta);
            },
        )
        .await?;

        if !using_override && !full_answer.is_empty() {
            self.push_history_turn(input.prompt, full_answer.clone());
        }
        Ok(full_answer)
    }

    pub fn capture_screen_for_solve(
        &self,
        scale_factor: f64,
        rect: Option<CaptureRect>,
        origin_override: Option<(i32, i32)>,
        settings: &AppSettings,
        skip_if_unchanged: bool,
    ) -> Result<(CaptureSummary, String, Option<Vec<u8>>), String> {
        #[cfg(target_os = "windows")]
        {
            let frame = WindowsScreenGrabber::with_scale_and_origin(scale_factor, origin_override)
                .capture_screen(rect)?;
            let hash = frame_fingerprint(&frame.rgba);

            if skip_if_unchanged
                && let Ok(guard) = self.last_watch_hash.lock()
                && guard.as_ref() == Some(&hash)
            {
                return Ok((
                    CaptureSummary {
                        skipped_unchanged: true,
                        used_ocr_fast_path: false,
                        ocr_elapsed_ms: None,
                        ocr_preview: String::new(),
                    },
                    String::new(),
                    None,
                ));
            }
            if let Ok(mut guard) = self.last_watch_hash.lock() {
                *guard = Some(hash);
            }

            analyze_captured_frame(&frame, settings, "captured screen")
        }

        #[cfg(not(target_os = "windows"))]
        {
            let _ = (
                scale_factor,
                rect,
                origin_override,
                settings,
                skip_if_unchanged,
            );
            Err("Screen capture implemented on Windows in Milestone 1".to_string())
        }
    }

    /// Reads an OS-dropped image or text file and converts it into a structured AI prompt payload.
    pub fn prepare_dropped_file_for_solve(
        &self,
        path: &Path,
        settings: &AppSettings,
    ) -> Result<PreparedDropPrompt, String> {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dropped-file");

        match classify_dropped_file(path)? {
            DroppedFileKind::Text => {
                let text = read_dropped_text_file(path)?;
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Err(format!("Dropped file `{file_name}` is empty"));
                }
                let snippet: String = trimmed.chars().take(120).collect();
                Ok(PreparedDropPrompt {
                    preview: format!("[File: {file_name}] {snippet}"),
                    prompt: format!(
                        "Analyze this dropped file (`{file_name}`) and provide a concise, actionable answer:\n\n{trimmed}"
                    ),
                    ocr_elapsed_ms: None,
                    image_jpeg: None,
                })
            }
            DroppedFileKind::Image => {
                let meta = std::fs::metadata(path)
                    .map_err(|e| format!("Failed inspecting dropped image `{file_name}`: {e}"))?;
                if !meta.is_file() {
                    return Err("Dropped item is not a regular file".to_string());
                }
                if meta.len() > MAX_DROPPED_IMAGE_BYTES {
                    return Err(format!(
                        "Dropped image `{file_name}` exceeds {} MB limit",
                        MAX_DROPPED_IMAGE_BYTES / (1024 * 1024)
                    ));
                }
                let bytes = std::fs::read(path)
                    .map_err(|e| format!("Failed reading dropped image `{file_name}`: {e}"))?;
                let decoded = image::load_from_memory(&bytes)
                    .map_err(|e| format!("Failed decoding dropped image `{file_name}`: {e}"))?
                    .to_rgba8();
                let frame = CapturedFrame {
                    width: decoded.width(),
                    height: decoded.height(),
                    scale_factor: 1.0,
                    rgba: decoded.into_raw(),
                };
                let (summary, prompt, image_jpeg) = analyze_captured_frame(
                    &frame,
                    settings,
                    &format!("dropped image `{file_name}`"),
                )?;
                let preview = if summary.ocr_preview.trim().is_empty() {
                    format!("[Image: {file_name}]")
                } else {
                    summary.ocr_preview
                };
                Ok(PreparedDropPrompt {
                    preview,
                    prompt,
                    ocr_elapsed_ms: summary.ocr_elapsed_ms,
                    image_jpeg,
                })
            }
        }
    }
}

fn analyze_captured_frame(
    frame: &CapturedFrame,
    settings: &AppSettings,
    source_label: &str,
) -> Result<(CaptureSummary, String, Option<Vec<u8>>), String> {
    #[cfg(target_os = "windows")]
    {
        if settings.ocr_prefer_text_fast_path {
            match WindowsOcrEngine.extract_text(frame) {
                Ok(ocr) if ocr.text.len() >= 24 => {
                    let preview = ocr.text.chars().take(120).collect::<String>();
                    let prompt = format!(
                        "Analyze this extracted {source_label} content ({} lines, {}ms local OCR) and provide the best solution:\n\n{}",
                        ocr.line_count, ocr.elapsed_ms, ocr.text
                    );
                    return Ok((
                        CaptureSummary {
                            skipped_unchanged: false,
                            used_ocr_fast_path: true,
                            ocr_elapsed_ms: Some(ocr.elapsed_ms),
                            ocr_preview: preview,
                        },
                        prompt,
                        None,
                    ));
                }
                Ok(ocr) => {
                    let jpeg = encode_frame_jpeg(frame, 1600, 84)?;
                    return Ok((
                        CaptureSummary {
                            skipped_unchanged: false,
                            used_ocr_fast_path: false,
                            ocr_elapsed_ms: Some(ocr.elapsed_ms),
                            ocr_preview: ocr.text,
                        },
                        format!("Analyze this {source_label} and solve or explain clearly."),
                        Some(jpeg),
                    ));
                }
                Err(err) => {
                    warn!(error = %err, "Windows.Media.Ocr fallback to JPEG vision");
                }
            }
        }

        let jpeg = encode_frame_jpeg(frame, 1600, 84)?;
        Ok((
            CaptureSummary {
                skipped_unchanged: false,
                used_ocr_fast_path: false,
                ocr_elapsed_ms: None,
                ocr_preview: String::new(),
            },
            format!("Analyze this {source_label} and solve or explain clearly."),
            Some(jpeg),
        ))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (frame, settings, source_label);
        Err("Image OCR and capture encoding implemented on Windows in Milestone 1".to_string())
    }
}

async fn transcribe_turn(
    whisper: &Arc<WhisperEngine>,
    http: &reqwest::Client,
    settings: &AppSettings,
    samples: Vec<f32>,
) -> Result<String, String> {
    match settings.stt_engine {
        SttEngineMode::LocalWhisper => {
            let engine = Arc::clone(whisper);
            let model_id = settings.whisper_model;
            let lang = settings.whisper_language.clone();
            tokio::task::spawn_blocking(move || engine.transcribe_pcm(model_id, &lang, &samples))
                .await
                .map_err(|e| format!("whisper task join error: {e}"))?
        }
        SttEngineMode::GroqWhisper => {
            let key = secrets::load_api_key("groq")
                .ok_or_else(|| "Missing Groq API key in Credential Manager".to_string())?;
            cloud_stt::transcribe_cloud(
                http,
                SttEngineMode::GroqWhisper,
                &key,
                None,
                &settings.whisper_language,
                &samples,
            )
            .await
        }
        SttEngineMode::Deepgram => {
            let key = secrets::load_api_key("deepgram")
                .ok_or_else(|| "Missing Deepgram API key in Credential Manager".to_string())?;
            cloud_stt::transcribe_cloud(
                http,
                SttEngineMode::Deepgram,
                &key,
                None,
                &settings.whisper_language,
                &samples,
            )
            .await
        }
        SttEngineMode::AzureRest => {
            let key = secrets::load_api_key("azure_speech")
                .ok_or_else(|| "Missing Azure Speech key in Credential Manager".to_string())?;
            let region = secrets::load_api_key("azure_region");
            cloud_stt::transcribe_cloud(
                http,
                SttEngineMode::AzureRest,
                &key,
                region.as_deref(),
                &settings.whisper_language,
                &samples,
            )
            .await
        }
    }
}

fn speaker_label(source: AudioSourceKind) -> &'static str {
    match source {
        AudioSourceKind::Microphone => "you",
        AudioSourceKind::Loopback => "interviewer",
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_updates_keep_the_auto_watch_baseline() {
        let runtime = PipelineRuntime::new(std::env::temp_dir().join("opencluely-test-models"));
        let seen = Some([7u8; 32]);
        *runtime.last_watch_hash.lock().unwrap() = seen;

        // An answer finished: the history changes, but the unchanged screen must stay skipped.
        runtime.push_history_turn("question".into(), "answer".into());
        runtime.set_history(runtime.snapshot_history());
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), seen);

        // A chat switch or a clear lets the current screen go to the new chat once.
        runtime.reset_watch_baseline();
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), None);
        *runtime.last_watch_hash.lock().unwrap() = seen;
        runtime.clear_history();
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), None);
        assert!(runtime.snapshot_history().is_empty());
    }

    #[test]
    fn classify_dropped_file_accepts_text_and_images_case_insensitively() {
        assert_eq!(
            classify_dropped_file(Path::new("resume.MD")).unwrap(),
            DroppedFileKind::Text
        );
        assert_eq!(
            classify_dropped_file(Path::new("solution.rs")).unwrap(),
            DroppedFileKind::Text
        );
        assert_eq!(
            classify_dropped_file(Path::new("screenshot.PNG")).unwrap(),
            DroppedFileKind::Image
        );
        assert!(classify_dropped_file(Path::new("archive.zip")).is_err());
        assert!(classify_dropped_file(Path::new("README")).is_err());
    }

    #[test]
    fn read_dropped_text_file_reads_valid_utf8_and_rejects_images() {
        let dir = std::env::temp_dir();
        let file = dir.join("opencluely_drag_drop_test.txt");
        std::fs::write(&file, "Senior Rust & TypeScript Engineer").expect("write test fixture");
        let loaded = read_dropped_text_file(&file).expect("read dropped text");
        assert_eq!(loaded, "Senior Rust & TypeScript Engineer");
        let _ = std::fs::remove_file(&file);

        assert!(read_dropped_text_file(Path::new("photo.png")).is_err());
    }
}
