pub mod gemini_live_worker;
pub mod live_dialogue;

use crate::ai::providers::{CANCELLED_BY_SUPERSEDED, ChatMessage, InferenceRequest};
use crate::ai::router::{StreamDelta, ai_routes_readiness_error, run_with_failover_cancelable};
use crate::config::secrets;
use crate::config::settings::{
    AppSettings, AudioSourceMode, ProviderRoute, ResponseSpeedMode, SttEngineMode,
};
use crate::platform::traits::{
    AudioCapture, AudioChunk, AudioSourceKind, CaptureRect, CapturedFrame, OcrEngine, ScreenGrabber,
};
use crate::skills::loader::resolve_system_prompt;
use crate::skills::profile::CandidateProfile;
use crate::stt::cloud_stt;
use crate::stt::vad::{AdaptiveRmsVad, SileroVadGgml, TurnAction, TurnDetector, VadScorer};
use crate::stt::whisper::{WhisperEngine, model_metadata};
use live_dialogue::{
    DialogueBuffer, DialogueTurn, UtteranceCompleteness, build_auto_answer_prompt,
    classify_utterance_completeness, is_idle_sentinel, matches_speculative_question,
    mentions_screen_context, should_auto_answer_interviewer_turn,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, watch};
use tracing::warn;

use crate::platform::capture_common::{encode_frame_jpeg, frame_fingerprint};
#[cfg(target_os = "macos")]
use crate::platform::macos::{
    audio::MacosAudioCapture as PlatformAudioCapture,
    capture::MacosScreenGrabber as PlatformScreenGrabber, ocr::MacosOcrEngine as PlatformOcrEngine,
};
#[cfg(target_os = "windows")]
use crate::platform::windows::{
    audio::WindowsAudioCapture as PlatformAudioCapture,
    capture::WindowsScreenGrabber as PlatformScreenGrabber,
    ocr::WindowsOcrEngine as PlatformOcrEngine,
};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use crate::stt::deepgram_live::DeepgramLiveConfig;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use crate::stt::gemini_live::GeminiLiveConfig;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use gemini_live_worker::{VoiceUpdate, run_deepgram_live_worker, run_gemini_live_worker};

const MAX_HISTORY_MESSAGES: usize = 30;
const MAX_DROPPED_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

pub(crate) static NEXT_TRANSCRIPT_TURN: AtomicU64 = AtomicU64::new(0);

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

    if crate::documents::classify_document_extension(&ext).is_some() {
        return Ok(DroppedFileKind::Text);
    }

    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Ok(DroppedFileKind::Image),
        "" => Err(
            "Dropped file has no extension; drop a PDF, DOCX, DOC, TXT/MD/code file or PNG/JPEG/WEBP screenshot"
                .to_string(),
        ),
        other => Err(format!(
            "Unsupported dropped file `.{other}` (supported: PDF, DOCX, DOC, TXT/MD/code and PNG/JPEG/WEBP images)"
        )),
    }
}

/// Reads a bounded PDF, DOCX, DOC, or UTF-8 text/code file after validating extension and size.
pub fn read_dropped_text_file(path: &Path) -> Result<String, String> {
    if classify_dropped_file(path)? != DroppedFileKind::Text {
        return Err("Drop a PDF, DOCX, DOC, TXT, Markdown, or code file".to_string());
    }
    crate::documents::parse_document_path(path).map(|doc| doc.text)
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

#[derive(Debug, Default)]
pub struct LiveCopilotFlags {
    pub auto_answer: AtomicBool,
    pub teleprompter_style: AtomicBool,
    pub last_auto_error_ms: AtomicU64,
    pub response_speed: Mutex<ResponseSpeedMode>,
    pub active_skill: Mutex<String>,
    pub coding_language: Mutex<String>,
    pub routes: Mutex<Vec<ProviderRoute>>,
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
    pub live_flags: Arc<LiveCopilotFlags>,
    pub dialogue: Arc<Mutex<DialogueBuffer>>,
    active_auto_cancel: Arc<Mutex<Option<watch::Sender<bool>>>>,
    auto_generation: Arc<AtomicU64>,
    speculative_seq: Arc<AtomicU64>,
    active_speculative: Arc<Mutex<Option<String>>>,
    audio_worker: Mutex<Option<ActiveAudioPipeline>>,
}

struct ActiveAudioPipeline {
    /// Shared with the Gemini Live worker, which stops it when the service refuses the session.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    capture: Arc<PlatformAudioCapture>,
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
            .tcp_nodelay(true)
            .tcp_keepalive(Some(std::time::Duration::from_secs(20)))
            .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
            .build()
            .expect("failed building reqwest HTTPS client");

        // A total timeout also covers the streamed body, so it cut long answers at 90 s. Only
        // fail when the connection cannot open or the stream stays silent for too long.
        let stream_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(120))
            .tcp_nodelay(true)
            .tcp_keepalive(Some(std::time::Duration::from_secs(20)))
            .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
            .pool_max_idle_per_host(4)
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
            live_flags: Arc::new(LiveCopilotFlags::default()),
            dialogue: Arc::new(Mutex::new(DialogueBuffer::default())),
            active_auto_cancel: Arc::new(Mutex::new(None)),
            auto_generation: Arc::new(AtomicU64::new(0)),
            speculative_seq: Arc::new(AtomicU64::new(0)),
            active_speculative: Arc::new(Mutex::new(None)),
            audio_worker: Mutex::new(None),
        }
    }

    pub fn sync_live_flags(&self, settings: &AppSettings) {
        self.live_flags
            .auto_answer
            .store(settings.live_auto_answer, Ordering::Release);
        self.live_flags
            .teleprompter_style
            .store(settings.live_teleprompter_style, Ordering::Release);
        if let Ok(mut guard) = self.live_flags.response_speed.lock() {
            *guard = settings.response_speed;
        }
        if let Ok(mut guard) = self.live_flags.active_skill.lock() {
            *guard = settings.active_skill.clone();
        }
        if let Ok(mut guard) = self.live_flags.coding_language.lock() {
            *guard = settings.coding_language.clone();
        }
        if let Ok(mut guard) = self.live_flags.routes.lock() {
            *guard = settings.routes.clone();
        }
    }

    pub fn snapshot_dialogue(&self) -> Vec<DialogueTurn> {
        self.dialogue
            .lock()
            .map(|d| d.snapshot())
            .unwrap_or_default()
    }

    pub fn clear_dialogue(&self) {
        self.speculative_seq.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut spec) = self.active_speculative.lock() {
            *spec = None;
        }
        if let Ok(mut d) = self.dialogue.lock() {
            d.clear();
        }
    }

    pub fn cancel_active_auto_answer(&self) -> u64 {
        let next_gen = self.auto_generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut guard) = self.active_auto_cancel.lock()
            && let Some(tx) = guard.take()
        {
            let _ = tx.send(true);
        }
        next_gen
    }

    fn replace_auto_cancel_token(&self) -> (u64, watch::Receiver<bool>) {
        let next_gen = self.auto_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let (tx, rx) = watch::channel(false);
        if let Ok(mut guard) = self.active_auto_cancel.lock()
            && let Some(prev) = guard.replace(tx)
        {
            let _ = prev.send(true);
        }
        (next_gen, rx)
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
        self.clear_dialogue();
        self.cancel_active_auto_answer();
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

    pub fn start_listening(
        self: &Arc<Self>,
        app: AppHandle,
        settings: AppSettings,
    ) -> Result<(), String> {
        self.stop_listening()?;
        self.sync_live_flags(&settings);

        let (mic_on, loopback_on) = match settings.audio_source_mode {
            AudioSourceMode::Mic => (true, false),
            AudioSourceMode::Loopback => (false, true),
            AudioSourceMode::Dual => (true, true),
        };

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

        // Gemini Live & Deepgram Live stream raw PCM frames directly over persistent WebSockets.
        let gemini_live_key = match settings.stt_engine {
            SttEngineMode::GeminiLive => Some(secrets::load_api_key("gemini").ok_or_else(|| {
                "Gemini Live needs a Gemini API key in Settings -> AI Models (or switch to Offline Voice)."
                    .to_string()
            })?),
            _ => None,
        };
        let deepgram_live_key = match settings.stt_engine {
            SttEngineMode::Deepgram => {
                Some(secrets::load_api_key("deepgram").ok_or_else(|| {
                    "Deepgram streaming needs a Deepgram API key in Settings -> Audio & Whisper."
                        .to_string()
                })?)
            }
            _ => None,
        };

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let (tx, mut rx) = mpsc::unbounded_channel::<AudioChunk>();
            let (err_tx, mut err_rx) = mpsc::unbounded_channel::<(AudioSourceKind, String)>();
            let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
            let capture = Arc::new(PlatformAudioCapture::with_error_channel(tx, err_tx));
            capture.start(mic_on, loopback_on)?;

            if gemini_live_key.is_some() || deepgram_live_key.is_some() {
                let sources: Vec<AudioSourceKind> = [
                    (mic_on, AudioSourceKind::Microphone),
                    (loopback_on, AudioSourceKind::Loopback),
                ]
                .into_iter()
                .filter_map(|(on, source)| on.then_some(source))
                .collect();
                let pipeline_ref = Arc::clone(self);
                let app_for_emit = app.clone();
                let emit = move |update: VoiceUpdate| match update {
                    VoiceUpdate::Line(line) => {
                        dispatch_transcript_update(
                            app_for_emit.clone(),
                            Arc::clone(&pipeline_ref),
                            line,
                            false,
                            true,
                        );
                    }
                    VoiceUpdate::EagerQuestion(line) => {
                        dispatch_transcript_update(
                            app_for_emit.clone(),
                            Arc::clone(&pipeline_ref),
                            line,
                            true,
                            true,
                        );
                    }
                    VoiceUpdate::TurnResumed(speaker) => {
                        if speaker == "interviewer" {
                            pipeline_ref.speculative_seq.fetch_add(1, Ordering::AcqRel);
                            if let Ok(mut spec) = pipeline_ref.active_speculative.lock() {
                                *spec = None;
                            }
                            pipeline_ref.cancel_active_auto_answer();
                        }
                    }
                    VoiceUpdate::Error(message) => {
                        let _ = app_for_emit.emit("hud:audio-error", message);
                    }
                    VoiceUpdate::Stopped => {
                        let _ = app_for_emit.emit("hud:listening-changed", false);
                    }
                };
                let worker_capture = Arc::clone(&capture);
                let stop_capture = move || {
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = worker_capture.stop();
                    });
                };
                let task = if let Some(api_key) = gemini_live_key {
                    let config = GeminiLiveConfig::from_settings(api_key, &settings);
                    tauri::async_runtime::spawn(run_gemini_live_worker(
                        config,
                        sources,
                        rx,
                        err_rx,
                        stop_rx,
                        emit,
                        stop_capture,
                    ))
                } else {
                    let api_key = deepgram_live_key.unwrap_or_default();
                    let config = DeepgramLiveConfig::from_settings(api_key, &settings);
                    tauri::async_runtime::spawn(run_deepgram_live_worker(
                        config,
                        sources,
                        rx,
                        err_rx,
                        stop_rx,
                        emit,
                        stop_capture,
                    ))
                };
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
            let pipeline_ref = Arc::clone(self);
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
                                        if !settings.live_captions
                                            || caption_backlog_too_long(rx.len(), chunk.samples.len())
                                        {
                                            continue;
                                        }
                                        let turn_seq = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
                                        match transcribe_turn(&whisper, &http, &settings, samples).await {
                                            Ok(text) if !text.is_empty() => {
                                                dispatch_transcript_update(
                                                    app.clone(),
                                                    Arc::clone(&pipeline_ref),
                                                    TranscriptEventPayload {
                                                        id: format!("live-{turn_seq}"),
                                                        speaker: speaker_label(source),
                                                        text,
                                                        is_final: false,
                                                        timestamp: now_ms(),
                                                    },
                                                    false,
                                                    true,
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
                                                dispatch_transcript_update(
                                                    app.clone(),
                                                    Arc::clone(&pipeline_ref),
                                                    TranscriptEventPayload {
                                                        id: format!("turn-{turn_seq}"),
                                                        speaker: speaker_label(source),
                                                        text,
                                                        is_final: true,
                                                        timestamp: now_ms(),
                                                    },
                                                    false,
                                                    true,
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
                            dispatch_transcript_update(
                                app.clone(),
                                Arc::clone(&pipeline_ref),
                                TranscriptEventPayload {
                                    id: format!("turn-{turn_seq}"),
                                    speaker: speaker_label(source),
                                    text,
                                    is_final: true,
                                    timestamp: now_ms(),
                                },
                                false,
                                false,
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

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (app, settings, gemini_live_key);
            Err("Audio capture implemented on Windows and macOS".to_string())
        }
    }

    pub fn stop_listening(&self) -> Result<(), String> {
        self.speculative_seq.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut spec) = self.active_speculative.lock() {
            *spec = None;
        }
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(mut worker) = taken {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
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

    /// Panic stop: ends capture at once and drops queued audio without transcribing it, so no
    /// speech goes to a cloud STT after a panic.
    pub fn abort_listening(&self) -> Result<(), String> {
        self.cancel_active_auto_answer();
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(worker) = taken {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                let _ = worker.capture.stop();
            }
            worker.task.abort();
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

    pub async fn run_prompt_with_stream<F>(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        profile: &CandidateProfile,
        input: PromptRunInput,
        on_delta: F,
    ) -> Result<String, String>
    where
        F: FnMut(StreamDelta),
    {
        self.run_prompt_with_stream_cancelable(app, settings, profile, input, None, on_delta)
            .await
    }

    pub async fn run_prompt_with_stream_cancelable<F>(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        profile: &CandidateProfile,
        input: PromptRunInput,
        cancel: Option<watch::Receiver<bool>>,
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
            speed_mode: settings.response_speed,
        };

        let mut full_answer = String::new();
        run_with_failover_cancelable(
            &self.stream_client,
            &settings.routes,
            &input.request_id,
            &req,
            cancel,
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
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let frame = PlatformScreenGrabber::with_scale_and_origin(scale_factor, origin_override)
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

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (
                scale_factor,
                rect,
                origin_override,
                settings,
                skip_if_unchanged,
            );
            Err("Screen capture implemented on Windows and macOS".to_string())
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
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        if settings.ocr_prefer_text_fast_path {
            match PlatformOcrEngine.extract_text(frame) {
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
                    warn!(error = %err, "Local OCR fallback to JPEG vision");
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

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (frame, settings, source_label);
        Err("Image OCR and capture encoding implemented on Windows and macOS".to_string())
    }
}

pub(crate) async fn transcribe_turn(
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
                .ok_or_else(|| "Missing Groq API key in OS credential storage".to_string())?;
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
                .ok_or_else(|| "Missing Deepgram API key in OS credential storage".to_string())?;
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
                .ok_or_else(|| "Missing Azure Speech key in OS credential storage".to_string())?;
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

pub(crate) fn speaker_label(source: AudioSourceKind) -> &'static str {
    match source {
        AudioSourceKind::Microphone => "you",
        AudioSourceKind::Loopback => "interviewer",
    }
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn quick_screen_ocr_snippet() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if !crate::platform::macos::permissions::has_screen_recording_access() {
            return None;
        }
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let frame = PlatformScreenGrabber::with_scale_and_origin(1.0, None)
            .capture_screen(None)
            .ok()?;
        let ocr = PlatformOcrEngine.extract_text(&frame).ok()?;
        let clean = ocr.text.trim();
        if clean.len() >= 20 {
            return Some(clean.chars().take(1200).collect());
        }
    }
    None
}

fn push_dialogue_and_emit(
    pipeline: &PipelineRuntime,
    app: &AppHandle,
    payload: &TranscriptEventPayload,
) -> Option<DialogueTurn> {
    let (merged, snap) = {
        let mut guard = pipeline.dialogue.lock().ok()?;
        let merged = guard.push_final_turn(
            payload.id.clone(),
            payload.speaker,
            &payload.text,
            payload.timestamp,
        )?;
        let snap = guard.snapshot();
        (merged, snap)
    };
    let _ = app.emit("hud:dialogue-updated", &snap);
    Some(merged)
}

fn dispatch_transcript_update(
    app: AppHandle,
    pipeline: Arc<PipelineRuntime>,
    payload: TranscriptEventPayload,
    is_eager: bool,
    trigger_auto: bool,
) {
    let _ = app.emit("hud:transcript-line", &payload);
    let speed = pipeline
        .live_flags
        .response_speed
        .lock()
        .map(|g| *g)
        .unwrap_or_default();

    if !payload.is_final {
        if trigger_auto
            && payload.speaker == "interviewer"
            && pipeline.live_flags.auto_answer.load(Ordering::Acquire)
            && speed == ResponseSpeedMode::Instant
        {
            let text = payload.text.trim().to_string();
            if is_eager && should_auto_answer_interviewer_turn(&text) {
                pipeline.speculative_seq.fetch_add(1, Ordering::AcqRel);
                if let Ok(mut spec) = pipeline.active_speculative.lock() {
                    *spec = Some(text.clone());
                }
                tauri::async_runtime::spawn(run_phase_a_auto_answer(app, pipeline, text));
            } else if classify_utterance_completeness(&text)
                == UtteranceCompleteness::CompleteQuestion
                && text.split_whitespace().count() >= 6
            {
                let seq = pipeline.speculative_seq.fetch_add(1, Ordering::AcqRel) + 1;
                let app_c = app.clone();
                let pipe_c = Arc::clone(&pipeline);
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(280)).await;
                    if pipe_c.speculative_seq.load(Ordering::Acquire) != seq
                        || !pipe_c.live_flags.auto_answer.load(Ordering::Acquire)
                    {
                        return;
                    }
                    if let Ok(mut spec) = pipe_c.active_speculative.lock() {
                        *spec = Some(text.clone());
                    }
                    run_phase_a_auto_answer(app_c, pipe_c, text).await;
                });
            }
        }
        return;
    }

    pipeline.speculative_seq.fetch_add(1, Ordering::AcqRel);
    let merged = push_dialogue_and_emit(&pipeline, &app, &payload);
    let question_text = merged
        .map(|m| m.text)
        .unwrap_or_else(|| payload.text.clone());

    if trigger_auto
        && payload.speaker == "interviewer"
        && pipeline.live_flags.auto_answer.load(Ordering::Acquire)
        && should_auto_answer_interviewer_turn(&question_text)
    {
        let already_streaming_same = pipeline
            .active_speculative
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .is_some_and(|spec| matches_speculative_question(&spec, &question_text));
        if !already_streaming_same {
            tauri::async_runtime::spawn(run_phase_a_auto_answer(app, pipeline, question_text));
        }
    } else if payload.speaker == "interviewer"
        && let Ok(mut spec) = pipeline.active_speculative.lock()
    {
        *spec = None;
    }
}

async fn run_phase_a_auto_answer(
    app: AppHandle,
    pipeline: Arc<PipelineRuntime>,
    question_text: String,
) {
    let Some(state) = app.try_state::<crate::AppState>() else {
        return;
    };
    let start_panic_gen = state.panic_generation.load(Ordering::Acquire);
    let (auto_gen, cancel_rx) = pipeline.replace_auto_cancel_token();

    let mut settings_snap = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    if let Ok(r) = pipeline.live_flags.routes.lock()
        && !r.is_empty()
    {
        settings_snap.routes = r.clone();
    }
    if let Ok(sk) = pipeline.live_flags.active_skill.lock()
        && !sk.is_empty()
    {
        settings_snap.active_skill = sk.clone();
    }
    if let Ok(lang) = pipeline.live_flags.coding_language.lock()
        && !lang.is_empty()
    {
        settings_snap.coding_language = lang.clone();
    }
    if let Ok(speed) = pipeline.live_flags.response_speed.lock() {
        settings_snap.response_speed = *speed;
    }
    let teleprompter = pipeline
        .live_flags
        .teleprompter_style
        .load(Ordering::Acquire);

    if let Some(err) = ai_routes_readiness_error(&settings_snap.routes) {
        let now = now_ms();
        let prev = pipeline
            .live_flags
            .last_auto_error_ms
            .load(Ordering::Acquire);
        if now.saturating_sub(prev) >= 15_000
            && pipeline
                .live_flags
                .last_auto_error_ms
                .compare_exchange(prev, now, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            let _ = app.emit_to("pill", "hud:feature-error", &err);
        }
        return;
    }

    let profile = state.profile.lock().map(|p| p.clone()).unwrap_or_default();
    let dialogue_snap = pipeline.snapshot_dialogue();
    let ocr_snippet = if mentions_screen_context(&question_text) {
        tokio::time::timeout(
            std::time::Duration::from_millis(900),
            tokio::task::spawn_blocking(quick_screen_ocr_snippet),
        )
        .await
        .ok()
        .and_then(|res| res.ok())
        .flatten()
    } else {
        None
    };

    if state.panic_generation.load(Ordering::Acquire) != start_panic_gen
        || pipeline.auto_generation.load(Ordering::Acquire) != auto_gen
    {
        return;
    }

    let (target_session_id, history_for_session) = state
        .chats
        .lock()
        .map(|c| {
            let sid = c.active_session_id.clone();
            let hist = c.history_messages_for(&sid);
            (sid, hist)
        })
        .unwrap_or_else(|_| (String::new(), pipeline.snapshot_history()));

    let request_id = format!("auto-{}", now_ms());
    let preview_prompt = format!("[Auto] {}", question_text.trim());
    let full_prompt = build_auto_answer_prompt(
        &dialogue_snap,
        &question_text,
        ocr_snippet.as_deref(),
        teleprompter,
    );

    let mut started_card = false;
    let mut suppressed_idle = false;
    let mut probe_buf = String::new();
    let mut partial_answer = String::new();
    let mut last_provider: Option<String> = None;
    let mut last_model: Option<String> = None;
    let mut last_latency: Option<u64> = None;
    let mut last_error: Option<String> = None;

    let open_and_emit_start_chunk = |app: &AppHandle,
                                     state: &crate::AppState,
                                     sid: &str,
                                     rid: &str,
                                     prev: &str,
                                     q: &str,
                                     skill: &str,
                                     gap: u32,
                                     prov: &Option<String>,
                                     mdl: &Option<String>,
                                     lat: Option<u64>,
                                     text: String| {
        let _ = crate::begin_chat_stream_card(
            app,
            state,
            sid,
            rid,
            prev,
            q,
            "live_auto",
            skill,
            None,
            true,
            gap,
        );
        crate::emit_chat_stream_delta(
            app,
            sid,
            &StreamDelta {
                request_id: rid.to_string(),
                kind: "start",
                provider: prov.clone(),
                model: mdl.clone(),
                text: None,
                error: None,
                latency_ms: lat,
            },
        );
        crate::emit_chat_stream_delta(
            app,
            sid,
            &StreamDelta {
                request_id: rid.to_string(),
                kind: "chunk",
                provider: prov.clone(),
                model: mdl.clone(),
                text: Some(text),
                error: None,
                latency_ms: lat,
            },
        );
    };

    let stream_res = pipeline
        .run_prompt_with_stream_cancelable(
            &app,
            &settings_snap,
            &profile,
            PromptRunInput {
                request_id: request_id.clone(),
                prompt: full_prompt,
                image_jpeg: None,
                history_override: Some(history_for_session),
            },
            Some(cancel_rx),
            |delta| {
                if suppressed_idle
                    || state.panic_generation.load(Ordering::Acquire) != start_panic_gen
                    || pipeline.auto_generation.load(Ordering::Acquire) != auto_gen
                {
                    return;
                }
                if delta.provider.is_some() {
                    last_provider = delta.provider.clone();
                }
                if delta.model.is_some() {
                    last_model = delta.model.clone();
                }
                if delta.latency_ms.is_some() {
                    last_latency = delta.latency_ms;
                }
                if let Some(err) = &delta.error {
                    last_error = Some(err.clone());
                }
                match delta.kind {
                    "chunk" => {
                        let Some(chunk_text) = delta.text.clone() else {
                            return;
                        };
                        if !started_card {
                            probe_buf.push_str(&chunk_text);
                            if is_idle_sentinel(&probe_buf) {
                                suppressed_idle = true;
                                probe_buf.clear();
                                return;
                            }
                            let trimmed = probe_buf.trim_start();
                            let could_be_idle = "[IDLE]".starts_with(&trimmed.to_ascii_uppercase())
                                && probe_buf.len() < 16;
                            if !could_be_idle {
                                started_card = true;
                                let prefix = std::mem::take(&mut probe_buf);
                                partial_answer.push_str(&prefix);
                                open_and_emit_start_chunk(
                                    &app,
                                    &state,
                                    &target_session_id,
                                    &request_id,
                                    &preview_prompt,
                                    &question_text,
                                    &settings_snap.active_skill,
                                    settings_snap.window_gap_px,
                                    &last_provider,
                                    &last_model,
                                    last_latency,
                                    prefix,
                                );
                            }
                        } else {
                            partial_answer.push_str(&chunk_text);
                            crate::emit_chat_stream_delta(&app, &target_session_id, &delta);
                        }
                    }
                    "done" => {
                        if !started_card
                            && !probe_buf.trim().is_empty()
                            && !is_idle_sentinel(&probe_buf)
                        {
                            started_card = true;
                            let prefix = std::mem::take(&mut probe_buf);
                            partial_answer.push_str(&prefix);
                            open_and_emit_start_chunk(
                                &app,
                                &state,
                                &target_session_id,
                                &request_id,
                                &preview_prompt,
                                &question_text,
                                &settings_snap.active_skill,
                                settings_snap.window_gap_px,
                                &last_provider,
                                &last_model,
                                last_latency,
                                prefix,
                            );
                        }
                        if started_card {
                            crate::emit_chat_stream_delta(&app, &target_session_id, &delta);
                        }
                    }
                    "error" if started_card => {
                        crate::emit_chat_stream_delta(&app, &target_session_id, &delta);
                    }
                    _ => {}
                }
            },
        )
        .await;

    if state.panic_generation.load(Ordering::Acquire) != start_panic_gen || suppressed_idle {
        return;
    }

    match stream_res {
        Ok(_) => {
            if started_card {
                crate::finalize_chat_stream_card(
                    &app,
                    &state,
                    &target_session_id,
                    &request_id,
                    last_provider,
                    last_model,
                    last_latency,
                    Some(partial_answer),
                    None,
                );
            }
        }
        Err(err) if err == CANCELLED_BY_SUPERSEDED => {
            if started_card {
                crate::emit_chat_stream_delta(
                    &app,
                    &target_session_id,
                    &StreamDelta {
                        request_id: request_id.clone(),
                        kind: "done",
                        provider: last_provider.clone(),
                        model: last_model.clone(),
                        text: None,
                        error: None,
                        latency_ms: last_latency,
                    },
                );
                crate::finalize_superseded_chat_stream_card(
                    &app,
                    &state,
                    &target_session_id,
                    &request_id,
                    last_provider,
                    last_model,
                    last_latency,
                    (!partial_answer.is_empty()).then_some(partial_answer),
                );
            }
        }
        Err(err) => {
            let final_err = last_error.unwrap_or(err);
            if started_card {
                crate::finalize_chat_stream_card(
                    &app,
                    &state,
                    &target_session_id,
                    &request_id,
                    last_provider,
                    last_model,
                    last_latency,
                    (!partial_answer.is_empty()).then_some(partial_answer),
                    Some(final_err),
                );
            } else if pipeline.auto_generation.load(Ordering::Acquire) == auto_gen {
                let _ = app.emit_to("pill", "hud:feature-error", &final_err);
            }
        }
    }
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
}
