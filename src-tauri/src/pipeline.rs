use crate::ai::providers::{ChatMessage, InferenceRequest};
use crate::ai::router::{StreamDelta, run_with_failover};
use crate::config::secrets;
use crate::config::settings::{AppSettings, AudioSourceMode, SttEngineMode, WhisperModelId};
use crate::platform::traits::{
    AudioCapture, AudioChunk, AudioSourceKind, CaptureRect, CapturedFrame, OcrEngine, ScreenGrabber,
};
use crate::skills::loader::resolve_system_prompt;
use crate::skills::profile::CandidateProfile;
use crate::stt::cloud_stt;
use crate::stt::gemini_live::{self, GeminiLiveConfig, LiveEvent, LiveInput};
use crate::stt::vad::{AdaptiveRmsVad, SileroVadGgml, TurnAction, TurnDetector, VadScorer};
use crate::stt::whisper::{WhisperEngine, model_file_name, whisper_language_code};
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
    /// Shared with the Gemini Live worker, which stops it when the service refuses the session.
    #[cfg(target_os = "windows")]
    capture: Arc<WindowsAudioCapture>,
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
                let model_path = self.whisper.model_path(&settings.whisper_model);
                if !model_path.is_file() {
                    return Err(match &settings.whisper_model {
                        WhisperModelId::Custom(name) => format!(
                            "Your added voice model `{name}` is not in the models folder ({}). Add it again in Settings -> Audio & Whisper, or select another model.",
                            self.models_dir.display()
                        ),
                        builtin => format!(
                            "Offline voice model `{}` isn't downloaded yet. Open Settings -> Audio & Whisper to download it, or switch Voice Recognition Engine to Groq Whisper.",
                            model_file_name(builtin)
                        ),
                    });
                }
            }
            SttEngineMode::LocalServer => {
                cloud_stt::local_stt_endpoint(&settings.local_stt_url)
                    .map_err(|e| format!("{e} Set it in Settings -> Audio & Whisper."))?;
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

        // Gemini Live streams with the same key as the Gemini AI route.
        let gemini_live_key = match settings.stt_engine {
            SttEngineMode::GeminiLive => Some(
                secrets::load_api_key("gemini")
                    .map(|key| key.trim().to_string())
                    .filter(|key| !key.is_empty())
                    .ok_or_else(|| {
                        "Gemini Live needs a Gemini API key in Settings -> AI Models (or switch Voice Recognition Engine to Offline Voice).".to_string()
                    })?,
            ),
            _ => None,
        };

        #[cfg(target_os = "windows")]
        {
            let (tx, mut rx) = mpsc::unbounded_channel::<AudioChunk>();
            let (err_tx, mut err_rx) = mpsc::unbounded_channel::<(AudioSourceKind, String)>();
            let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
            let capture = Arc::new(WindowsAudioCapture::with_error_channel(tx, err_tx));
            let (mic_on, loopback_on) = match settings.audio_source_mode {
                AudioSourceMode::Mic => (true, false),
                AudioSourceMode::Loopback => (false, true),
                AudioSourceMode::Dual => (true, true),
            };
            capture.start(mic_on, loopback_on)?;

            if let Some(api_key) = gemini_live_key {
                let config = GeminiLiveConfig::from_settings(
                    api_key,
                    &settings.gemini_live_model,
                    &settings.whisper_language,
                    settings.vad_silence_ms,
                    &settings.coding_language,
                );
                let sources = [
                    (mic_on, AudioSourceKind::Microphone),
                    (loopback_on, AudioSourceKind::Loopback),
                ]
                .into_iter()
                .filter_map(|(on, source)| on.then_some(source))
                .collect();
                let emit = move |update: VoiceUpdate| match update {
                    VoiceUpdate::Line(line) => {
                        let _ = app.emit("hud:transcript-line", line);
                    }
                    VoiceUpdate::Error(message) => {
                        let _ = app.emit("hud:audio-error", message);
                    }
                    VoiceUpdate::Stopped => {
                        let _ = app.emit("hud:listening-changed", false);
                    }
                };
                let worker_capture = Arc::clone(&capture);
                let stop_capture = move || {
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = worker_capture.stop();
                    });
                };
                let task = tauri::async_runtime::spawn(run_gemini_live_worker(
                    config,
                    sources,
                    rx,
                    err_rx,
                    stop_rx,
                    emit,
                    stop_capture,
                ));
                let mut guard = self.audio_worker.lock().map_err(|_| {
                    let _ = capture.stop();
                    "audio worker lock poisoned".to_string()
                })?;
                *guard = Some(ActiveAudioPipeline {
                    capture,
                    stop_tx: Some(stop_tx),
                    task,
                });
                return Ok(());
            }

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
                let mut mic = VoiceChannel::new(load_scorer(), settings.vad_silence_ms);
                let mut loopback = VoiceChannel::new(load_scorer(), settings.vad_silence_ms);
                let mut last_err_emit = std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_secs(10))
                    .unwrap_or_else(std::time::Instant::now);
                let mut drained_turns: Vec<(AudioSourceKind, Vec<f32>)> = Vec::new();

                loop {
                    tokio::select! {
                        maybe_chunk = rx.recv() => {
                            let Some(chunk) = maybe_chunk else { break; };
                            let channel = match chunk.source {
                                AudioSourceKind::Microphone => &mut mic,
                                AudioSourceKind::Loopback => &mut loopback,
                            };
                            for action in channel.push(chunk.source, &chunk.samples) {
                                match action {
                                    TurnAction::None => {}
                                    TurnAction::EmitPartial { source, samples } => {
                                        // A caption re-reads the whole utterance and blocks this loop.
                                        // Skip it while older audio waits, so captions never make
                                        // the worker fall further behind; final turns always run.
                                        if caption_backlog_too_long(rx.len(), chunk.samples.len()) {
                                            continue;
                                        }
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
                                let label = source_error_label(src);
                                let _ = app.emit("hud:audio-error", format!("{label}: {err}"));
                                if active_channels == 0 {
                                    let _ = app.emit("hud:listening-changed", false);
                                    break;
                                }
                            }
                        }
                        _ = &mut stop_rx => {
                            // Feed the audio still queued without blocking, and keep every turn
                            // that ends inside it.
                            let queued = std::iter::from_fn(|| rx.try_recv().ok());
                            drained_turns = drain_queued_audio(queued, &mut mic, &mut loopback);
                            break;
                        }
                    }
                }

                // Flush trailing buffered speech immediately on both channels when stopping.
                drained_turns.extend(flush_open_turns(&mut mic, &mut loopback));
                for (source, samples) in drained_turns {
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
            let _ = (app, settings, gemini_live_key);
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
            let model_id = settings.whisper_model.clone();
            let lang = settings.whisper_language.clone();
            tokio::task::spawn_blocking(move || engine.transcribe_pcm(&model_id, &lang, &samples))
                .await
                .map_err(|e| format!("whisper task join error: {e}"))?
        }
        SttEngineMode::LocalServer => {
            let key = secrets::load_api_key("local_stt");
            cloud_stt::transcribe_local_server(
                http,
                &settings.local_stt_url,
                &settings.local_stt_model,
                key.as_deref(),
                whisper_language_code(&settings.whisper_language),
                &samples,
            )
            .await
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
        SttEngineMode::GeminiLive => Err(
            "Gemini Live streams audio in its own worker and does not transcribe single turns"
                .to_string(),
        ),
    }
}

/// VAD frame size in samples (32 ms at 16 kHz).
const VAD_FRAME_SAMPLES: usize = 512;
/// When more queued audio than this (300 ms) waits, live captions are skipped until the voice
/// worker catches up. Final turns are never skipped.
const MAX_CAPTION_BACKLOG_SAMPLES: usize = 16_000 * 3 / 10;

/// True when the audio still queued is too long to spend time on a live caption now.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn caption_backlog_too_long(queued_chunks: usize, chunk_samples: usize) -> bool {
    queued_chunks.saturating_mul(chunk_samples.max(1)) > MAX_CAPTION_BACKLOG_SAMPLES
}

/// One audio source in the voice worker: its unread samples, its VAD and its turn detector.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
struct VoiceChannel {
    buf: Vec<f32>,
    scorer: Box<dyn VadScorer>,
    detector: TurnDetector,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl VoiceChannel {
    fn new(scorer: Box<dyn VadScorer>, vad_silence_ms: u32) -> Self {
        Self {
            buf: Vec::with_capacity(1024),
            scorer,
            detector: TurnDetector::new(16_000, vad_silence_ms),
        }
    }

    /// Feeds samples through the VAD in full frames and returns the turn actions they cause.
    fn push(&mut self, source: AudioSourceKind, samples: &[f32]) -> Vec<TurnAction> {
        self.buf.extend_from_slice(samples);
        let mut actions = Vec::new();
        while self.buf.len() >= VAD_FRAME_SAMPLES {
            let frame: Vec<f32> = self.buf.drain(..VAD_FRAME_SAMPLES).collect();
            let prob = self.scorer.speech_probability(&frame);
            match self.detector.push_frame(source, &frame, prob) {
                TurnAction::None => {}
                action => actions.push(action),
            }
        }
        actions
    }
}

/// Stop drain: feeds the audio still queued and returns every turn that ends inside it. The
/// old drain dropped these turns, and the detector reset then hid them from `drain()` too.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn drain_queued_audio(
    queued: impl IntoIterator<Item = AudioChunk>,
    mic: &mut VoiceChannel,
    loopback: &mut VoiceChannel,
) -> Vec<(AudioSourceKind, Vec<f32>)> {
    let mut turns = Vec::new();
    for chunk in queued {
        let channel = match chunk.source {
            AudioSourceKind::Microphone => &mut *mic,
            AudioSourceKind::Loopback => &mut *loopback,
        };
        for action in channel.push(chunk.source, &chunk.samples) {
            if let TurnAction::FinalizeTurn { source, samples } = action {
                turns.push((source, samples));
            }
        }
    }
    turns
}

/// Ends the utterances that are still open on both channels.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn flush_open_turns(
    mic: &mut VoiceChannel,
    loopback: &mut VoiceChannel,
) -> Vec<(AudioSourceKind, Vec<f32>)> {
    [mic, loopback]
        .into_iter()
        .filter_map(|channel| match channel.detector.drain() {
            TurnAction::FinalizeTurn { source, samples } => Some((source, samples)),
            _ => None,
        })
        .collect()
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

fn source_error_label(source: AudioSourceKind) -> &'static str {
    match source {
        AudioSourceKind::Microphone => "Microphone audio disconnected/unavailable",
        AudioSourceKind::Loopback => "Speaker loopback audio unavailable",
    }
}

/// Longest wait for the last Gemini Live words after a stop request.
const GEMINI_LIVE_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Output of the Gemini Live voice worker. The caller maps it to HUD events.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
enum VoiceUpdate {
    Line(TranscriptEventPayload),
    Error(String),
    Stopped,
}

type LiveInputs = Vec<(AudioSourceKind, mpsc::UnboundedSender<LiveInput>)>;

/// Streams each enabled audio source to its own Gemini Live session, so the speaker label stays
/// correct, and forwards captions and finished turns. A fatal session error (bad key, unknown
/// model, quota) stops the capture at once, so the microphone does not stay open.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
async fn run_gemini_live_worker<E, S>(
    config: GeminiLiveConfig,
    sources: Vec<AudioSourceKind>,
    mut rx: mpsc::UnboundedReceiver<AudioChunk>,
    mut err_rx: mpsc::UnboundedReceiver<(AudioSourceKind, String)>,
    mut stop_rx: tokio::sync::oneshot::Receiver<()>,
    mut emit: E,
    stop_capture: S,
) where
    E: FnMut(VoiceUpdate) + Send + 'static,
    S: FnOnce() + Send + 'static,
{
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<(AudioSourceKind, LiveEvent)>();
    let mut inputs: LiveInputs = Vec::with_capacity(sources.len());
    for source in sources {
        let (input_tx, input_rx) = mpsc::unbounded_channel::<LiveInput>();
        let events = event_tx.clone();
        tokio::spawn(gemini_live::run_stream(
            config.clone(),
            input_rx,
            move |event| {
                let _ = events.send((source, event));
            },
        ));
        inputs.push((source, input_tx));
    }
    drop(event_tx);

    let mut open_sources = inputs.len();
    let mut errors_open = true;
    let mut fatal = None;
    loop {
        tokio::select! {
            chunk = rx.recv() => match chunk {
                Some(chunk) => send_live_audio(&inputs, chunk),
                None => break,
            },
            failure = err_rx.recv(), if errors_open => match failure {
                Some((source, err)) => {
                    emit(VoiceUpdate::Error(format!("{}: {err}", source_error_label(source))));
                    finish_live_input(&mut inputs, source);
                    open_sources = open_sources.saturating_sub(1);
                    if open_sources == 0 {
                        emit(VoiceUpdate::Stopped);
                        break;
                    }
                }
                None => errors_open = false,
            },
            event = event_rx.recv() => match event {
                Some((_, LiveEvent::Fatal(message))) => {
                    fatal = Some(message);
                    break;
                }
                Some((source, event)) => emit_live_line(&mut emit, source, event),
                None => break,
            },
            _ = &mut stop_rx => {
                while let Ok(chunk) = rx.try_recv() {
                    send_live_audio(&inputs, chunk);
                }
                break;
            }
        }
    }

    if let Some(message) = fatal {
        stop_capture();
        emit(VoiceUpdate::Error(message));
        emit(VoiceUpdate::Stopped);
    }

    // Ask each session for its last words, then forward them until the sessions end.
    for (_, input) in inputs.drain(..) {
        let _ = input.send(LiveInput::Finish);
    }
    let deadline = tokio::time::Instant::now() + GEMINI_LIVE_STOP_WAIT;
    while let Ok(Some((source, event))) = tokio::time::timeout_at(deadline, event_rx.recv()).await {
        match event {
            LiveEvent::Fatal(message) => {
                warn!(error = %message, "Gemini Live session failed while stopping");
            }
            event => emit_live_line(&mut emit, source, event),
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn emit_live_line<E: FnMut(VoiceUpdate)>(emit: &mut E, source: AudioSourceKind, event: LiveEvent) {
    let (id, text, is_final) = match event {
        LiveEvent::Caption(text) => {
            let next = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
            (
                format!("live-{}-{next}", speaker_label(source)),
                text,
                false,
            )
        }
        LiveEvent::Final(text) => {
            let seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
            (format!("turn-{seq}"), text, true)
        }
        LiveEvent::Fatal(_) => return,
    };
    if text.trim().is_empty() {
        return;
    }
    emit(VoiceUpdate::Line(TranscriptEventPayload {
        id,
        speaker: speaker_label(source),
        text,
        is_final,
        timestamp: now_ms(),
    }));
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn send_live_audio(inputs: &LiveInputs, chunk: AudioChunk) {
    if let Some((_, input)) = inputs.iter().find(|(source, _)| *source == chunk.source) {
        let _ = input.send(LiveInput::Audio(chunk.samples));
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn finish_live_input(inputs: &mut LiveInputs, source: AudioSourceKind) {
    inputs.retain(|(input_source, input)| {
        if *input_source == source {
            let _ = input.send(LiveInput::Finish);
            false
        } else {
            true
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Marks a frame as speech when it is loud, so tests can draw speech and silence.
    struct LoudIsSpeech;

    impl VadScorer for LoudIsSpeech {
        fn speech_probability(&mut self, frame_16khz: &[f32]) -> f32 {
            let peak = frame_16khz.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            if peak > 0.1 { 0.95 } else { 0.02 }
        }
        fn reset(&mut self) {}
    }

    fn channel() -> VoiceChannel {
        VoiceChannel::new(Box::new(LoudIsSpeech), 1800)
    }

    fn chunk(source: AudioSourceKind, ms: usize, amplitude: f32) -> AudioChunk {
        AudioChunk {
            source,
            sample_rate: 16_000,
            samples: vec![amplitude; 16 * ms],
        }
    }

    #[test]
    fn stop_drain_keeps_a_turn_that_ends_inside_the_queued_audio() {
        let (mut mic, mut loopback) = (channel(), channel());
        // The worker fell behind: one second of speech and the full pause wait time are still
        // queued when the user stops listening.
        let queued = [
            chunk(AudioSourceKind::Microphone, 1000, 0.3),
            chunk(AudioSourceKind::Microphone, 2000, 0.0),
        ];
        let mut turns = drain_queued_audio(queued, &mut mic, &mut loopback);
        turns.extend(flush_open_turns(&mut mic, &mut loopback));
        assert_eq!(turns.len(), 1, "the finished turn must not be dropped");
        assert_eq!(turns[0].0, AudioSourceKind::Microphone);
        assert!(turns[0].1.len() >= 16_000);
    }

    #[test]
    fn stop_drain_flushes_open_turns_on_both_sources() {
        let (mut mic, mut loopback) = (channel(), channel());
        let queued = [
            chunk(AudioSourceKind::Loopback, 800, 0.3),
            chunk(AudioSourceKind::Microphone, 600, 0.3),
        ];
        assert!(drain_queued_audio(queued, &mut mic, &mut loopback).is_empty());
        let open = flush_open_turns(&mut mic, &mut loopback);
        let sources: Vec<AudioSourceKind> = open.iter().map(|(s, _)| *s).collect();
        assert_eq!(
            sources,
            [AudioSourceKind::Microphone, AudioSourceKind::Loopback]
        );
    }

    #[test]
    fn captions_wait_while_older_audio_is_queued() {
        // About 10 ms chunks at 16 kHz.
        assert!(!caption_backlog_too_long(0, 160));
        assert!(!caption_backlog_too_long(30, 160));
        assert!(caption_backlog_too_long(31, 160));
        assert!(caption_backlog_too_long(3, 3200));
        // The speech that starts a caption still reaches the turn detector.
        let mut mic = channel();
        let actions = mic.push(AudioSourceKind::Microphone, &vec![0.3; 16 * 1000]);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, TurnAction::EmitPartial { .. }))
        );
    }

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

    use crate::stt::gemini_live::testing::{
        MockStep, final_piece, interim, mock_server, setup_complete, test_config,
    };
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    fn loopback_chunk() -> AudioChunk {
        AudioChunk {
            source: AudioSourceKind::Loopback,
            sample_rate: 16_000,
            samples: vec![0.1; 1_600],
        }
    }

    type WorkerProbe = (
        tokio::task::JoinHandle<()>,
        mpsc::UnboundedSender<AudioChunk>,
        mpsc::UnboundedSender<(AudioSourceKind, String)>,
        tokio::sync::oneshot::Sender<()>,
        Arc<Mutex<Vec<VoiceUpdate>>>,
        Arc<AtomicBool>,
    );

    fn spawn_loopback_worker(endpoint: String) -> WorkerProbe {
        let (audio_tx, audio_rx) = mpsc::unbounded_channel();
        let (err_tx, err_rx) = mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let updates = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&updates);
        let capture_stopped = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&capture_stopped);
        let worker = tokio::spawn(run_gemini_live_worker(
            test_config(endpoint),
            vec![AudioSourceKind::Loopback],
            audio_rx,
            err_rx,
            stop_rx,
            move |update| sink.lock().unwrap().push(update),
            move || stop_flag.store(true, Ordering::SeqCst),
        ));
        (worker, audio_tx, err_tx, stop_tx, updates, capture_stopped)
    }

    #[tokio::test]
    async fn gemini_live_worker_forwards_speaker_captions_and_one_final_turn() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(1),
            interim("Explain a hash"),
            final_piece("Explain a hash map."),
            MockStep::ExpectStreamEnd,
            MockStep::WaitForClose,
        ])
        .await;
        let (worker, audio_tx, _err_tx, stop_tx, updates, capture_stopped) =
            spawn_loopback_worker(endpoint);
        for _ in 0..3 {
            audio_tx.send(loopback_chunk()).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
        stop_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), worker)
            .await
            .expect("worker must stop")
            .unwrap();
        assert_eq!(server.await.unwrap().stream_ends, 1);

        let updates = updates.lock().unwrap();
        let lines: Vec<&TranscriptEventPayload> = updates
            .iter()
            .filter_map(|update| match update {
                VoiceUpdate::Line(line) => Some(line),
                _ => None,
            })
            .collect();
        assert!(lines.iter().any(|line| !line.is_final
            && line.speaker == "interviewer"
            && line.text == "Explain a hash"));
        let finals: Vec<_> = lines.iter().filter(|line| line.is_final).collect();
        assert_eq!(finals.len(), 1);
        assert_eq!(finals[0].text, "Explain a hash map.");
        assert!(finals[0].id.starts_with("turn-"));
        assert!(
            !updates
                .iter()
                .any(|update| matches!(update, VoiceUpdate::Error(_) | VoiceUpdate::Stopped))
        );
        assert!(!capture_stopped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn gemini_live_worker_stops_the_capture_when_the_key_is_rejected() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            MockStep::Close(1007, "API key not valid. Please pass a valid API key."),
        ])
        .await;
        let (worker, audio_tx, _err_tx, _stop_tx, updates, capture_stopped) =
            spawn_loopback_worker(endpoint);
        audio_tx.send(loopback_chunk()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), worker)
            .await
            .expect("worker must stop by itself")
            .unwrap();
        assert_eq!(server.await.unwrap().connections, 1);

        let updates = updates.lock().unwrap();
        assert!(matches!(
            updates.as_slice(),
            [VoiceUpdate::Error(message), VoiceUpdate::Stopped]
                if message.contains("API key not valid")
                    && message.contains("Settings -> AI Models")
        ));
        assert!(capture_stopped.load(Ordering::SeqCst));
    }
}
