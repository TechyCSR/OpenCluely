//! Gemini Live streaming speech-to-text.
//!
//! Streams 16 kHz mono audio to the Gemini Live API (`BidiGenerateContent` over a WebSocket) and
//! turns its interim and final transcriptions into caption events. The pipeline runs one stream
//! per audio source, so the speaker label stays correct without diarization.
//!
//! Server behavior this module relies on (checked against the live service, December 2026):
//! - The API key is accepted in the `x-goog-api-key` header, so it never appears in a URL.
//! - Server messages are JSON, usually sent in binary frames.
//! - `interimInputTranscription.text` holds the whole hypothesis for the piece in progress.
//! - `inputTranscription.text` arrives at each short pause (about one second), together with a
//!   `voiceActivity` `ACTIVITY_END`. One spoken question with pauses therefore arrives in pieces,
//!   and [`TurnAssembler`] joins them until the speaker stays quiet for the configured time.
//! - A bad API key closes the socket with code 1007, an unknown model with code 1008.
//! - A project without prepaid credits closes the socket with code 1011 and a reason that names
//!   the credits, after the setup reply.
//! - Transcription sessions end after 10 minutes, so the stream opens a new session in time.

use crate::config::settings::{AppSettings, ResponseSpeedMode};
use crate::pipeline::live_dialogue::{UtteranceCompleteness, classify_utterance_completeness};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{
    self, Message,
    client::IntoClientRequest,
    http::{HeaderValue, StatusCode},
    protocol::CloseFrame,
};
use tracing::{info, warn};

/// Dedicated low-latency transcription model of the Live API.
pub const DEFAULT_GEMINI_LIVE_MODEL: &str = "gemini-3.5-transcribe-live";
pub(crate) const GEMINI_LIVE_ENDPOINT: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

const SAMPLE_RATE: usize = 16_000;
/// 100 ms of audio per message, as the Live API guide advises.
pub(crate) const CHUNK_SAMPLES: usize = SAMPLE_RATE / 10;
/// Audio kept while a session connects or reconnects. Older audio is dropped first.
const MAX_BACKLOG_SAMPLES: usize = SAMPLE_RATE * 20;
/// Part of the pause that passes before the quiet timer starts. Measured on the live service:
/// the final piece arrives 0.7 to 1.6 s after speech ends, and new speech is reported 0.4 to
/// 1.1 s after it starts. A shorter wait would split one question with a short pause in two.
const SERVER_FINAL_DELAY_MS: u64 = 600;
const MIN_TURN_SILENCE_MS: u64 = 150;
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Open a new session at the next pause after this session age.
pub(crate) const SESSION_SOFT_LIMIT: Duration = Duration::from_secs(8 * 60 + 30);
/// Open a new session at once after this age. The server ends transcription sessions at 10 min.
pub(crate) const SESSION_HARD_LIMIT: Duration = Duration::from_secs(9 * 60 + 30);
/// Longest wait for the final piece of open speech when a session ends on purpose.
const DRAIN_WAIT: Duration = Duration::from_millis(3_000);
/// Wait for late pieces when a session ends on purpose and no speech was open.
const IDLE_DRAIN_WAIT: Duration = Duration::from_millis(600);
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
/// A session that stays up this long counts as healthy, so the retry count starts again.
const HEALTHY_SESSION: Duration = Duration::from_secs(30);
pub(crate) const AUDIO_STREAM_END: &str = r#"{"realtimeInput":{"audioStreamEnd":true}}"#;

/// Settings for one Gemini Live stream. It has no `Debug`, so the API key cannot go to a log.
#[derive(Clone)]
pub struct GeminiLiveConfig {
    endpoint: String,
    api_key: String,
    /// Model resource name, for example `models/gemini-3.5-transcribe-live`.
    model: String,
    /// BCP-47 hints. Empty means automatic language detection.
    language_codes: Vec<String>,
    /// Quiet time after the server's final piece before the joined turn becomes final.
    turn_silence: Duration,
    /// The "Live Captions" setting. Off: only final turns go out, as with the other engines.
    live_captions: bool,
    /// Uses semantic punctuation/completeness to finalize questions quickly while holding mid-clause pauses.
    adaptive_eot: bool,
}

impl GeminiLiveConfig {
    pub fn from_settings(api_key: String, settings: &AppSettings) -> Self {
        Self {
            endpoint: GEMINI_LIVE_ENDPOINT.to_string(),
            api_key,
            model: normalize_model_name(&settings.gemini_live_model),
            language_codes: language_hints(&settings.whisper_language),
            turn_silence: turn_silence_for(settings.vad_silence_ms),
            live_captions: settings.live_captions,
            adaptive_eot: settings.response_speed != ResponseSpeedMode::Deep,
        }
    }
}

/// Output of a Gemini Live stream.
#[derive(Debug, PartialEq, Eq)]
pub enum LiveEvent {
    /// Live caption of the turn in progress: joined pieces and the current hypothesis.
    Caption(String),
    /// Final text of one turn.
    Final(String),
    /// The stream stopped and cannot recover (bad key, unknown model, quota, repeated failures).
    Fatal(String),
}

/// Input of a Gemini Live stream.
#[derive(Debug)]
pub enum LiveInput {
    /// 16 kHz mono samples in the range -1.0..=1.0.
    Audio(Vec<f32>),
    /// Send the remaining audio, wait for the last final text, and close the session.
    Finish,
}

/// Time the client waits after the server's final piece, so that the whole wait after speech
/// matches the "Pause Wait Time" setting.
fn turn_silence_for(vad_silence_ms: u32) -> Duration {
    Duration::from_millis(
        u64::from(vad_silence_ms)
            .saturating_sub(SERVER_FINAL_DELAY_MS)
            .max(250),
    )
}

/// Returns `models/<name>`, falling back to `fallback` when empty.
pub(crate) fn normalize_live_model_name(model: &str, fallback: &str) -> String {
    let name = model.trim().trim_start_matches("models/").trim();
    let name = if name.is_empty() { fallback } else { name };
    format!("models/{name}")
}

/// Returns `models/<name>`, with the default model for an empty value.
fn normalize_model_name(model: &str) -> String {
    normalize_live_model_name(model, DEFAULT_GEMINI_LIVE_MODEL)
}

/// Maps the voice language setting ("en", "auto", "hi", "pt-BR", ...) to BCP-47 hints.
/// An empty list tells the server to detect the language.
pub(crate) fn language_hints(language: &str) -> Vec<String> {
    let code = language.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("auto") {
        return Vec::new();
    }
    if code.contains('-') {
        return vec![code.to_string()];
    }
    let mapped: &[&str] = match code.to_ascii_lowercase().as_str() {
        "en" => &["en-US", "en-GB", "en-IN"],
        "hi" => &["hi-IN"],
        "ta" => &["ta-IN"],
        "te" => &["te-IN"],
        "kn" => &["kn-IN"],
        "ml" => &["ml-IN"],
        "mr" => &["mr-IN"],
        "bn" => &["bn-IN"],
        "gu" => &["gu-IN"],
        "pa" => &["pa-IN"],
        "es" => &["es-US", "es-419"],
        "fr" => &["fr-FR"],
        "de" => &["de-DE"],
        "it" => &["it-IT"],
        "pt" => &["pt-BR", "pt-PT"],
        "nl" => &["nl-NL"],
        "pl" => &["pl-PL"],
        "ru" => &["ru-RU"],
        "uk" => &["uk-UA"],
        "tr" => &["tr-TR"],
        "ja" => &["ja-JP"],
        "ko" => &["ko-KR"],
        "zh" => &["cmn-Hans-CN"],
        "vi" => &["vi-VN"],
        "th" => &["th-TH"],
        "id" => &["id-ID"],
        "ar" => &["ar-EG"],
        "he" => &["he-IL"],
        "sv" => &["sv-SE"],
        "fi" => &["fi-FI"],
        "da" => &["da-DK"],
        "no" | "nb" => &["nb-NO"],
        "cs" => &["cs-CZ"],
        "el" => &["el-GR"],
        "hu" => &["hu-HU"],
        "ro" => &["ro-RO"],
        _ => &[],
    };
    mapped.iter().map(|code| (*code).to_string()).collect()
}

/// First client message: model, text output, and input transcription settings.
fn setup_message(config: &GeminiLiveConfig) -> String {
    json!({
        "setup": {
            "model": config.model,
            "generationConfig": { "responseModalities": ["TEXT"] },
            "inputAudioTranscription": { "languageCodes": config.language_codes },
        }
    })
    .to_string()
}

/// One `realtimeInput` audio message with little-endian 16-bit PCM at 16 kHz.
pub(crate) fn encode_realtime_audio_json(samples: &[f32]) -> String {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm.extend_from_slice(&value.to_le_bytes());
    }
    json!({
        "realtimeInput": {
            "audio": {
                "data": base64::engine::general_purpose::STANDARD.encode(pcm),
                "mimeType": "audio/pcm;rate=16000",
            }
        }
    })
    .to_string()
}

fn audio_message(samples: &[f32]) -> String {
    encode_realtime_audio_json(samples)
}

/// The parts of one server message that the stream uses.
#[derive(Default)]
struct ServerUpdate {
    setup_complete: bool,
    interim: Option<String>,
    final_text: Option<String>,
    activity_start: bool,
    activity_end: bool,
    go_away: bool,
}

/// Parses one server message. Returns `None` for text that is not JSON.
fn parse_server_message(raw: &str) -> Option<ServerUpdate> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let text_of = |t: &Value| {
        t.get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let mut update = ServerUpdate {
        setup_complete: value.get("setupComplete").is_some(),
        go_away: value.get("goAway").is_some(),
        ..ServerUpdate::default()
    };
    if let Some(content) = value.get("serverContent") {
        update.interim = content.get("interimInputTranscription").map(text_of);
        update.final_text = content.get("inputTranscription").map(text_of);
    }
    match value.pointer("/voiceActivity/type").and_then(Value::as_str) {
        Some("ACTIVITY_START") => update.activity_start = true,
        Some("ACTIVITY_END") => update.activity_end = true,
        _ => {}
    }
    Some(update)
}

/// Joins the server's pieces into turns that end after a quiet time.
#[derive(Debug)]
struct TurnAssembler {
    committed: String,
    interim: String,
    speaking: bool,
    quiet_since: Option<Instant>,
    silence: Duration,
    adaptive_eot: bool,
    /// Last caption sent, so that a piece made final with the same words is not sent again.
    shown: String,
}

impl TurnAssembler {
    #[cfg(test)]
    fn new(silence: Duration) -> Self {
        Self::with_adaptive_eot(silence, false)
    }

    fn with_adaptive_eot(silence: Duration, adaptive_eot: bool) -> Self {
        Self {
            committed: String::new(),
            interim: String::new(),
            speaking: false,
            quiet_since: None,
            silence,
            adaptive_eot,
            shown: String::new(),
        }
    }

    /// New hypothesis for the piece in progress. Returns the caption when it changed.
    fn on_interim(&mut self, text: &str) -> Option<String> {
        let text = text.trim();
        if text.is_empty() || text == self.interim {
            return None;
        }
        // A late copy of the piece that was just made final does not start new speech.
        if self.interim.is_empty() && self.quiet_since.is_some() && self.committed.ends_with(text) {
            return None;
        }
        self.interim = text.to_string();
        self.speaking = true;
        self.quiet_since = None;
        self.changed_caption()
    }

    /// Final text for one piece. Returns the caption of the turn so far.
    fn on_final(&mut self, text: &str, now: Instant) -> Option<String> {
        self.interim.clear();
        append_piece(&mut self.committed, text);
        self.speaking = false;
        self.quiet_since = Some(now);
        self.changed_caption()
    }

    fn on_activity_start(&mut self) {
        self.speaking = true;
        self.quiet_since = None;
    }

    fn on_activity_end(&mut self, now: Instant) {
        self.speaking = false;
        if self.quiet_since.is_none() {
            self.quiet_since = Some(now);
        }
    }

    /// True while speech is open: activity started, or a hypothesis waits for its final text.
    fn has_open_piece(&self) -> bool {
        self.speaking || !self.interim.is_empty()
    }

    fn is_empty(&self) -> bool {
        self.committed.is_empty() && self.interim.is_empty()
    }

    /// Time at which the turn becomes final if no new speech starts.
    fn deadline(&self) -> Option<Instant> {
        if self.is_empty() || self.has_open_piece() {
            return None;
        }
        let wait = if self.adaptive_eot {
            let preview = self.caption();
            match classify_utterance_completeness(&preview) {
                UtteranceCompleteness::CompleteQuestion => self
                    .silence
                    .clamp(
                        Duration::from_millis(MIN_TURN_SILENCE_MS),
                        Duration::from_millis(180),
                    )
                    .min(self.silence),
                UtteranceCompleteness::Statement => self.silence.min(Duration::from_millis(550)),
                UtteranceCompleteness::IncompleteTrailing => self
                    .silence
                    .max(Duration::from_millis(1_000))
                    .min(Duration::from_millis(2_200)),
            }
        } else {
            self.silence
        };
        self.quiet_since.map(|since| since + wait)
    }

    /// Returns the final text of the turn when its quiet time has passed.
    fn poll(&mut self, now: Instant) -> Option<String> {
        match self.deadline() {
            Some(deadline) if now >= deadline => self.flush(),
            _ => None,
        }
    }

    /// Ends the turn now. A hypothesis without a final text is kept.
    fn flush(&mut self) -> Option<String> {
        self.commit_interim();
        self.speaking = false;
        self.quiet_since = None;
        self.shown.clear();
        let text = std::mem::take(&mut self.committed);
        (!text.is_empty()).then_some(text)
    }

    /// Closes the open piece of a session that ended (lost or renewed) without its final text.
    /// The words are kept. The quiet timer starts when the next session is ready (see
    /// [`Self::on_session_ready`]), so that speech buffered during the reconnect can still join.
    fn close_open_piece(&mut self) {
        self.commit_interim();
        self.speaking = false;
    }

    /// Starts the quiet timer of a turn that a closed session left without one.
    fn on_session_ready(&mut self, now: Instant) {
        if !self.is_empty() && !self.has_open_piece() && self.quiet_since.is_none() {
            self.quiet_since = Some(now);
        }
    }

    /// Keeps the hypothesis of a piece whose session was lost, so that the words are not dropped.
    fn commit_interim(&mut self) {
        let interim = std::mem::take(&mut self.interim);
        append_piece(&mut self.committed, &interim);
    }

    fn caption(&self) -> String {
        let mut caption = self.committed.clone();
        append_piece(&mut caption, &self.interim);
        caption
    }

    fn changed_caption(&mut self) -> Option<String> {
        let caption = self.caption();
        if caption.is_empty() || caption == self.shown {
            return None;
        }
        self.shown.clone_from(&caption);
        Some(caption)
    }
}

fn append_piece(buffer: &mut String, piece: &str) {
    let piece = piece.trim();
    if piece.is_empty() {
        return;
    }
    if !buffer.is_empty() {
        buffer.push(' ');
    }
    buffer.push_str(piece);
}

#[derive(Debug)]
pub(crate) enum SessionEnd {
    /// The stop request was handled and the session is closed.
    Finished,
    /// Planned change to a new session (session age or server `goAway`).
    Rotate,
    /// Network or server problem: connect again after a delay.
    Lost(String),
    /// Key, model, or quota problem: stop.
    Fatal(String),
}

struct SessionOutcome {
    end: SessionEnd,
    /// True when the server confirmed the setup.
    ready: bool,
}

pub(crate) type LiveSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct StreamState {
    backlog: VecDeque<f32>,
    assembler: TurnAssembler,
    finishing: bool,
}

impl StreamState {
    fn accept(&mut self, item: Option<LiveInput>) {
        match item {
            Some(LiveInput::Audio(samples)) => {
                self.backlog.extend(samples);
                let excess = self.backlog.len().saturating_sub(MAX_BACKLOG_SAMPLES);
                if excess > 0 {
                    self.backlog.drain(..excess);
                }
            }
            Some(LiveInput::Finish) | None => self.finishing = true,
        }
    }

    /// Next audio chunk to send: a full 100 ms chunk, or the remainder when `all` is set.
    fn take_chunk(&mut self, all: bool) -> Option<Vec<f32>> {
        if self.backlog.len() >= CHUNK_SAMPLES || (all && !self.backlog.is_empty()) {
            let count = self.backlog.len().min(CHUNK_SAMPLES);
            Some(self.backlog.drain(..count).collect())
        } else {
            None
        }
    }

    fn flush_turn<F: FnMut(LiveEvent)>(&mut self, emit: &mut F) {
        if let Some(text) = self.assembler.flush() {
            emit(LiveEvent::Final(text));
        }
    }

    /// Keeps reading audio for `wait` (or until a stop request) while no session is open.
    async fn buffer_input_for(
        &mut self,
        input: &mut mpsc::UnboundedReceiver<LiveInput>,
        wait: Duration,
    ) {
        let deadline = Instant::now() + wait;
        while !self.finishing {
            tokio::select! {
                item = input.recv() => self.accept(item),
                _ = sleep_until(deadline) => return,
            }
        }
    }
}

/// Runs one Gemini Live stream until a stop request is handled, the input closes, or a fatal
/// error occurs. `emit` receives captions (when live captions are on), final turns, and at most
/// one fatal error.
pub async fn run_stream<F>(
    config: GeminiLiveConfig,
    mut input: mpsc::UnboundedReceiver<LiveInput>,
    mut emit: F,
) where
    F: FnMut(LiveEvent),
{
    let live_captions = config.live_captions;
    let mut emit = |event: LiveEvent| {
        if live_captions || !matches!(event, LiveEvent::Caption(_)) {
            emit(event);
        }
    };
    let mut state = StreamState {
        backlog: VecDeque::new(),
        assembler: TurnAssembler::with_adaptive_eot(config.turn_silence, config.adaptive_eot),
        finishing: false,
    };
    let mut failures = 0u32;
    loop {
        let session_start = Instant::now();
        let outcome = match connect(&config).await {
            Ok(socket) => run_session(&config, socket, &mut input, &mut state, &mut emit).await,
            Err(end) => SessionOutcome { end, ready: false },
        };
        // A server that accepts the setup and then drops each session must not get endless retries.
        if outcome.ready && session_start.elapsed() >= HEALTHY_SESSION {
            failures = 0;
        }
        match outcome.end {
            SessionEnd::Finished => break,
            SessionEnd::Rotate => {
                state.assembler.close_open_piece();
                info!("Gemini Live session renewed");
            }
            SessionEnd::Fatal(message) => {
                state.flush_turn(&mut emit);
                emit(LiveEvent::Fatal(message));
                return;
            }
            SessionEnd::Lost(reason) => {
                state.assembler.close_open_piece();
                if state.finishing {
                    break;
                }
                failures += 1;
                if failures > MAX_RECONNECT_ATTEMPTS {
                    state.flush_turn(&mut emit);
                    emit(LiveEvent::Fatal(format!(
                        "Gemini Live stopped after {MAX_RECONNECT_ATTEMPTS} failed retries: {reason}"
                    )));
                    return;
                }
                let delay = reconnect_delay(failures);
                warn!(%reason, attempt = failures, delay_ms = delay.as_millis() as u64, "Gemini Live session lost, connecting again");
                state.buffer_input_for(&mut input, delay).await;
            }
        }
        if state.finishing && state.backlog.is_empty() {
            break;
        }
    }
    state.flush_turn(&mut emit);
}

pub(crate) fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_millis((500u64 << attempt.saturating_sub(1).min(4)).min(8_000))
}

pub(crate) async fn connect_live_socket(
    endpoint: &str,
    api_key: &str,
) -> Result<LiveSocket, SessionEnd> {
    let mut request = endpoint
        .into_client_request()
        .map_err(|err| SessionEnd::Fatal(format!("Gemini Live endpoint is not valid: {err}")))?;
    let mut key = HeaderValue::from_str(api_key).map_err(|_| {
        SessionEnd::Fatal(
            "The stored Gemini API key cannot be sent. Save the key again in Settings -> AI Models."
                .to_string(),
        )
    })?;
    key.set_sensitive(true);
    request.headers_mut().insert("x-goog-api-key", key);
    // The TLS connector needs a process default rustls provider. rustls cannot choose one alone
    // here (reqwest turns on aws-lc-rs, the updater turns on ring), and the updater installs ring
    // only when it checks for updates. Install the same one, so a session never waits on a check.
    let _ = rustls::crypto::ring::default_provider().install_default();
    match timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request)).await {
        Err(_) => Err(SessionEnd::Lost("connection timed out".to_string())),
        Ok(Err(err)) => Err(classify_connect_error(err)),
        Ok(Ok((socket, _response))) => Ok(socket),
    }
}

async fn connect(config: &GeminiLiveConfig) -> Result<LiveSocket, SessionEnd> {
    connect_live_socket(&config.endpoint, &config.api_key).await
}

pub(crate) fn classify_connect_error(err: tungstenite::Error) -> SessionEnd {
    if let tungstenite::Error::Http(response) = &err {
        let status = response.status();
        let body = response
            .body()
            .as_deref()
            .map(String::from_utf8_lossy)
            .map(|text| text.trim().chars().take(200).collect::<String>())
            .unwrap_or_default();
        let message = if body.is_empty() {
            format!("Gemini Live refused the connection (HTTP {status})")
        } else {
            format!("Gemini Live refused the connection (HTTP {status}): {body}")
        };
        return if is_fatal_status(status) {
            SessionEnd::Fatal(with_settings_hint(message))
        } else {
            SessionEnd::Lost(message)
        };
    }
    SessionEnd::Lost(err.to_string())
}

fn is_fatal_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 400 | 401 | 403 | 404 | 429)
}

/// Close codes 1007 (invalid argument, for example a bad key) and 1008 (policy, for example an
/// unknown model), quota errors, and billing errors do not recover by connecting again.
pub(crate) fn classify_close(code: u16, reason: &str) -> SessionEnd {
    let reason = reason.trim();
    let lower = reason.to_ascii_lowercase();
    let detail = if reason.is_empty() {
        format!("close code {code}")
    } else {
        reason.to_string()
    };
    if matches!(code, 1007 | 1008) {
        return SessionEnd::Fatal(with_settings_hint(format!(
            "Gemini Live rejected the session: {detail}"
        )));
    }
    if lower.contains("quota")
        || lower.contains("resource_exhausted")
        || lower.contains("rate limit")
    {
        return SessionEnd::Fatal(format!("Gemini Live quota exceeded: {detail}"));
    }
    // Depleted credits arrive with code 1011, which otherwise means a passing server error.
    if lower.contains("credits") || lower.contains("billing") {
        return SessionEnd::Fatal(format!("Gemini Live stopped: {detail}"));
    }
    SessionEnd::Lost(format!("server closed the session ({code}): {detail}"))
}

fn with_settings_hint(message: String) -> String {
    let lower = message.to_ascii_lowercase();
    if lower.contains("api key") || lower.contains("401") || lower.contains("403") {
        format!("{message} Check the Gemini key in Settings -> AI Models.")
    } else if lower.contains("not found") || lower.contains("not supported") {
        format!("{message} Check the Gemini Live model in Settings -> Audio & Whisper.")
    } else {
        message
    }
}

enum Frame {
    Update(ServerUpdate),
    Ignore,
    End(SessionEnd),
}

fn read_frame(frame: Option<Result<Message, tungstenite::Error>>) -> Frame {
    let parse = |text: &str| parse_server_message(text).map_or(Frame::Ignore, Frame::Update);
    match frame {
        None => Frame::End(SessionEnd::Lost("server closed the connection".to_string())),
        Some(Err(err)) => Frame::End(SessionEnd::Lost(err.to_string())),
        Some(Ok(Message::Text(text))) => parse(text.as_str()),
        Some(Ok(Message::Binary(bytes))) => match std::str::from_utf8(&bytes) {
            Ok(text) => parse(text),
            Err(_) => Frame::Ignore,
        },
        Some(Ok(Message::Close(frame))) => Frame::End(close_end(frame.as_ref())),
        Some(Ok(_)) => Frame::Ignore,
    }
}

fn close_end(frame: Option<&CloseFrame>) -> SessionEnd {
    match frame {
        Some(frame) => classify_close(u16::from(frame.code), frame.reason.as_str()),
        None => SessionEnd::Lost("server closed the connection".to_string()),
    }
}

fn apply_update<F: FnMut(LiveEvent)>(
    update: &ServerUpdate,
    assembler: &mut TurnAssembler,
    emit: &mut F,
) {
    let now = Instant::now();
    if update.activity_start {
        assembler.on_activity_start();
    }
    if let Some(text) = &update.interim
        && let Some(caption) = assembler.on_interim(text)
    {
        emit(LiveEvent::Caption(caption));
    }
    if let Some(text) = &update.final_text
        && let Some(caption) = assembler.on_final(text, now)
    {
        emit(LiveEvent::Caption(caption));
    }
    if update.activity_end {
        assembler.on_activity_end(now);
    }
}

fn far_future() -> Instant {
    Instant::now() + Duration::from_secs(24 * 60 * 60)
}

async fn run_session<F: FnMut(LiveEvent)>(
    config: &GeminiLiveConfig,
    socket: LiveSocket,
    input: &mut mpsc::UnboundedReceiver<LiveInput>,
    state: &mut StreamState,
    emit: &mut F,
) -> SessionOutcome {
    let (mut sink, mut stream) = socket.split();
    let lost = |reason: String, ready: bool| SessionOutcome {
        end: SessionEnd::Lost(reason),
        ready,
    };

    if let Err(err) = sink.send(Message::text(setup_message(config))).await {
        return lost(format!("setup send failed: {err}"), false);
    }

    // Keep reading audio until the server confirms the setup.
    let setup_deadline = Instant::now() + SETUP_TIMEOUT;
    loop {
        tokio::select! {
            frame = stream.next() => match read_frame(frame) {
                Frame::Update(update) if update.setup_complete => break,
                Frame::Update(_) | Frame::Ignore => {}
                Frame::End(end) => return SessionOutcome { end, ready: false },
            },
            item = input.recv(), if !state.finishing => state.accept(item),
            _ = sleep_until(setup_deadline) => {
                return lost("no setup reply within 10 s".to_string(), false);
            }
        }
    }
    info!(model = %config.model, "Gemini Live session ready");
    state.assembler.on_session_ready(Instant::now());

    let started = Instant::now();
    let mut go_away = false;
    // Set when this session ends on purpose: the time limit for the last final text.
    let mut drain_until: Option<Instant> = None;
    let mut drain_saw_final = false;
    let mut draining_for_stop = false;

    loop {
        if drain_until.is_none() {
            while let Some(chunk) = state.take_chunk(state.finishing) {
                if let Err(err) = sink.send(Message::text(audio_message(&chunk))).await {
                    return lost(format!("audio send failed: {err}"), true);
                }
            }
            let age = started.elapsed();
            let renew = !state.finishing
                && (go_away
                    || age >= SESSION_HARD_LIMIT
                    || (age >= SESSION_SOFT_LIMIT && !state.assembler.has_open_piece()));
            if state.finishing || renew {
                // Ask the server to finalize open speech before this session closes.
                if let Err(err) = sink.send(Message::text(AUDIO_STREAM_END)).await {
                    return lost(format!("stream end send failed: {err}"), true);
                }
                draining_for_stop = state.finishing;
                let wait = if state.assembler.has_open_piece() {
                    DRAIN_WAIT
                } else {
                    IDLE_DRAIN_WAIT
                };
                drain_until = Some(Instant::now() + wait);
            }
        }

        if let Some(until) = drain_until
            && (Instant::now() >= until || (drain_saw_final && !state.assembler.has_open_piece()))
        {
            let _ = sink.send(Message::Close(None)).await;
            let end = if draining_for_stop {
                SessionEnd::Finished
            } else {
                SessionEnd::Rotate
            };
            return SessionOutcome { end, ready: true };
        }

        let turn_deadline = state.assembler.deadline();
        let renew_check = if started.elapsed() < SESSION_SOFT_LIMIT {
            started + SESSION_SOFT_LIMIT
        } else {
            started + SESSION_HARD_LIMIT
        };
        tokio::select! {
            frame = stream.next() => match read_frame(frame) {
                Frame::Update(update) => {
                    go_away |= update.go_away;
                    if drain_until.is_some() {
                        if update.final_text.is_some() {
                            drain_saw_final = true;
                        }
                        // Speech that starts during a short idle drain gets the full wait.
                        if (update.activity_start || update.interim.is_some())
                            && let Some(until) = drain_until.as_mut()
                        {
                            *until = (*until).max(Instant::now() + DRAIN_WAIT);
                        }
                    }
                    apply_update(&update, &mut state.assembler, emit);
                }
                Frame::Ignore => {}
                Frame::End(end) => {
                    let end = match (drain_until.is_some(), end) {
                        (_, SessionEnd::Fatal(message)) => SessionEnd::Fatal(message),
                        (true, _) if draining_for_stop => SessionEnd::Finished,
                        (true, _) => SessionEnd::Rotate,
                        (false, end) => end,
                    };
                    return SessionOutcome { end, ready: true };
                }
            },
            item = input.recv(), if drain_until.is_none() && !state.finishing => state.accept(item),
            _ = sleep_until(turn_deadline.unwrap_or_else(far_future)), if turn_deadline.is_some() => {
                if let Some(text) = state.assembler.poll(Instant::now()) {
                    emit(LiveEvent::Final(text));
                }
            }
            _ = sleep_until(drain_until.unwrap_or_else(far_future)), if drain_until.is_some() => {}
            _ = sleep_until(renew_check), if drain_until.is_none() && !state.finishing => {}
        }
    }
}

/// Test helpers shared with the pipeline tests: a scripted mock of the Live WebSocket server.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

    pub(crate) fn test_config(endpoint: String) -> GeminiLiveConfig {
        GeminiLiveConfig {
            endpoint,
            api_key: "test-key".to_string(),
            model: normalize_model_name(""),
            language_codes: language_hints("en"),
            turn_silence: Duration::from_millis(250),
            live_captions: true,
            adaptive_eot: false,
        }
    }

    pub(crate) enum MockStep {
        ExpectSetup,
        SendBinary(String),
        ExpectAudio(usize),
        ExpectStreamEnd,
        Close(u16, &'static str),
        Drop,
        WaitForClose,
    }

    #[derive(Debug, Default)]
    pub(crate) struct MockReport {
        pub(crate) connections: usize,
        pub(crate) keys: Vec<String>,
        pub(crate) setups: Vec<String>,
        pub(crate) audio_messages: usize,
        pub(crate) stream_ends: usize,
        pub(crate) client_closes: usize,
    }

    pub(crate) fn interim(text: &str) -> MockStep {
        MockStep::SendBinary(
            json!({"serverContent": {"interimInputTranscription": {"text": text}}}).to_string(),
        )
    }

    pub(crate) fn final_piece(text: &str) -> MockStep {
        MockStep::SendBinary(
            json!({"serverContent": {"inputTranscription": {"text": text}}, "voiceActivity": {"type": "ACTIVITY_END"}}).to_string(),
        )
    }

    pub(crate) fn setup_complete() -> MockStep {
        MockStep::SendBinary(r#"{"setupComplete":{}}"#.to_string())
    }

    /// Mock Live server: records the key header, the setup, and the audio, then plays `script`.
    pub(crate) async fn mock_server(
        script: Vec<MockStep>,
    ) -> (String, tokio::task::JoinHandle<MockReport>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let mut report = MockReport::default();
            let mut steps = script.into_iter();
            'connections: loop {
                let Ok(Ok((tcp, _))) =
                    tokio::time::timeout(Duration::from_secs(5), listener.accept()).await
                else {
                    break;
                };
                report.connections += 1;
                let mut key = None;
                // The handshake callback type of tungstenite fixes this error type.
                #[allow(clippy::result_large_err)]
                let callback = |request: &Request, response: Response| {
                    key = request
                        .headers()
                        .get("x-goog-api-key")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    Ok(response)
                };
                let mut ws = tokio_tungstenite::accept_hdr_async(tcp, callback)
                    .await
                    .unwrap();
                report.keys.push(key.unwrap_or_default());
                loop {
                    let Some(step) = steps.next() else {
                        break 'connections;
                    };
                    match step {
                        MockStep::ExpectSetup => {
                            let msg = ws.next().await.unwrap().unwrap();
                            let value: Value =
                                serde_json::from_str(msg.to_text().unwrap()).unwrap();
                            report
                                .setups
                                .push(value["setup"]["model"].as_str().unwrap().to_string());
                        }
                        MockStep::SendBinary(json) => {
                            ws.send(Message::binary(json.into_bytes())).await.unwrap();
                        }
                        MockStep::ExpectAudio(min_messages) => {
                            let mut seen = 0;
                            while seen < min_messages {
                                let msg = ws.next().await.unwrap().unwrap();
                                if msg.to_text().unwrap().contains("\"audio\"") {
                                    seen += 1;
                                }
                            }
                            report.audio_messages += seen;
                        }
                        MockStep::ExpectStreamEnd => loop {
                            let msg = ws.next().await.unwrap().unwrap();
                            if msg.to_text().unwrap_or_default().contains("audioStreamEnd") {
                                report.stream_ends += 1;
                                break;
                            }
                        },
                        MockStep::Close(code, reason) => {
                            let _ = ws
                                .close(Some(CloseFrame {
                                    code: CloseCode::from(code),
                                    reason: reason.into(),
                                }))
                                .await;
                            continue 'connections;
                        }
                        MockStep::Drop => continue 'connections,
                        MockStep::WaitForClose => {
                            while let Some(Ok(msg)) = ws.next().await {
                                if msg.is_close() {
                                    report.client_closes += 1;
                                    break;
                                }
                                // Late messages, such as audio that a stopped stream still sends.
                                let text = msg.to_text().unwrap_or_default();
                                if text.contains("audioStreamEnd") {
                                    report.stream_ends += 1;
                                } else if text.contains("\"audio\"") {
                                    report.audio_messages += 1;
                                }
                            }
                            break 'connections;
                        }
                    }
                }
            }
            report
        });
        (endpoint, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn setup_message_selects_text_output_and_language_hints() {
        let config = test_config("ws://127.0.0.1:1".to_string());
        let value: Value = serde_json::from_str(&setup_message(&config)).unwrap();
        assert_eq!(value["setup"]["model"], "models/gemini-3.5-transcribe-live");
        assert_eq!(
            value["setup"]["generationConfig"]["responseModalities"],
            json!(["TEXT"])
        );
        assert_eq!(
            value["setup"]["inputAudioTranscription"]["languageCodes"],
            json!(["en-US", "en-GB", "en-IN"])
        );
    }

    #[test]
    fn audio_message_encodes_little_endian_pcm16() {
        let value: Value = serde_json::from_str(&audio_message(&[0.0, 1.0, -1.0, 2.0])).unwrap();
        assert_eq!(
            value["realtimeInput"]["audio"]["mimeType"],
            "audio/pcm;rate=16000"
        );
        let data = base64::engine::general_purpose::STANDARD
            .decode(value["realtimeInput"]["audio"]["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(data, vec![0x00, 0x00, 0xFF, 0x7F, 0x01, 0x80, 0xFF, 0x7F]);
    }

    #[test]
    fn parse_server_message_reads_transcripts_activity_and_go_away() {
        let update = parse_server_message(
            r#"{"serverContent":{"interimInputTranscription":{"text":"Given an"}},"voiceActivity":{"type":"ACTIVITY_START"}}"#,
        )
        .unwrap();
        assert_eq!(update.interim.as_deref(), Some("Given an"));
        assert!(update.activity_start);
        let update =
            parse_server_message(r#"{"serverContent":{"inputTranscription":{}}}"#).unwrap();
        assert_eq!(update.final_text.as_deref(), Some(""));
        assert!(
            parse_server_message(r#"{"setupComplete":{}}"#)
                .unwrap()
                .setup_complete
        );
        assert!(
            parse_server_message(r#"{"goAway":{"timeLeft":"5s"}}"#)
                .unwrap()
                .go_away
        );
        assert!(parse_server_message("not json").is_none());
    }

    #[test]
    fn language_hints_and_model_names_are_normalized() {
        assert!(language_hints("auto").is_empty());
        assert!(language_hints("").is_empty());
        assert_eq!(language_hints("ta"), vec!["ta-IN"]);
        assert_eq!(language_hints("pt-BR"), vec!["pt-BR"]);
        assert!(language_hints("xx").is_empty());
        assert_eq!(
            normalize_model_name(" models/custom-live "),
            "models/custom-live"
        );
        assert_eq!(normalize_model_name("custom-live"), "models/custom-live");
        assert_eq!(turn_silence_for(1800), Duration::from_millis(1200));
        assert_eq!(turn_silence_for(700), Duration::from_millis(250));
    }

    #[test]
    fn close_codes_1007_and_1008_are_fatal_and_others_reconnect() {
        assert!(matches!(
            classify_close(1007, "API key not valid. Please pass a valid API key."),
            SessionEnd::Fatal(message) if message.contains("Settings -> AI Models")
        ));
        assert!(matches!(
            classify_close(1008, "models/x is not found for API version v1beta"),
            SessionEnd::Fatal(message) if message.contains("Settings -> Audio & Whisper")
        ));
        assert!(matches!(
            classify_close(1011, "Internal error"),
            SessionEnd::Lost(_)
        ));
        assert!(matches!(
            classify_close(1011, "RESOURCE_EXHAUSTED: quota"),
            SessionEnd::Fatal(_)
        ));
        // The reason text of the real service, December 2026.
        assert!(matches!(
            classify_close(
                1011,
                "Your prepayment credits are depleted. Please go to AI Studio at https://aistudio.google.com/projects to manage your project"
            ),
            SessionEnd::Fatal(message) if message.contains("credits are depleted")
        ));
    }

    #[tokio::test]
    async fn connect_sets_the_rustls_provider_that_wss_needs() {
        // Nothing listens on port 1: the connection fails, but the provider is set before it.
        let _ = connect(&test_config("wss://127.0.0.1:1".to_string())).await;
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[test]
    fn turn_assembler_joins_pieces_until_the_quiet_time_passes() {
        let mut turn = TurnAssembler::new(Duration::from_millis(1_000));
        let start = Instant::now();
        turn.on_activity_start();
        assert_eq!(turn.on_interim("Let's talk").as_deref(), Some("Let's talk"));
        assert_eq!(
            turn.on_final("Let's talk about arrays.", start).as_deref(),
            Some("Let's talk about arrays.")
        );
        turn.on_activity_end(start);
        // A late copy of the final piece must not restart the turn.
        assert_eq!(turn.on_interim("Let's talk about arrays."), None);
        assert_eq!(turn.poll(start + Duration::from_millis(500)), None);
        // New speech before the quiet time ends joins the same turn.
        turn.on_activity_start();
        assert_eq!(
            turn.on_interim("Given an array").as_deref(),
            Some("Let's talk about arrays. Given an array")
        );
        assert_eq!(turn.deadline(), None);
        let second = start + Duration::from_millis(1_400);
        turn.on_final("Given an array of integers, find two sums.", second);
        assert_eq!(turn.poll(second + Duration::from_millis(999)), None);
        assert_eq!(
            turn.poll(second + Duration::from_millis(1_000)).as_deref(),
            Some("Let's talk about arrays. Given an array of integers, find two sums.")
        );
        assert!(turn.is_empty());
    }

    #[test]
    fn turn_assembler_does_not_repeat_a_caption_when_the_piece_becomes_final() {
        let mut turn = TurnAssembler::new(Duration::from_millis(500));
        let now = Instant::now();
        assert_eq!(
            turn.on_interim("What is a heap?").as_deref(),
            Some("What is a heap?")
        );
        assert_eq!(turn.on_final("What is a heap?", now), None);
        assert_eq!(turn.flush().as_deref(), Some("What is a heap?"));
        // After the turn ends, the same words in a new turn are shown again.
        assert_eq!(
            turn.on_interim("What is a heap?").as_deref(),
            Some("What is a heap?")
        );
    }

    #[test]
    fn turn_assembler_closes_an_open_piece_after_a_session_ends() {
        let mut turn = TurnAssembler::new(Duration::from_millis(500));
        let now = Instant::now();
        turn.on_activity_start();
        turn.on_interim("Design a rate");
        turn.close_open_piece();
        // The quiet timer waits for the next session, so buffered speech can still join.
        assert_eq!(turn.deadline(), None);
        turn.on_session_ready(now);
        assert_eq!(turn.deadline(), Some(now + Duration::from_millis(500)));
        // New speech in the next session joins the same turn.
        turn.on_activity_start();
        assert_eq!(
            turn.on_interim("limiter").as_deref(),
            Some("Design a rate limiter")
        );
        turn.close_open_piece();
        turn.on_session_ready(now);
        assert_eq!(
            turn.poll(now + Duration::from_millis(500)).as_deref(),
            Some("Design a rate limiter")
        );
    }

    #[test]
    fn turn_assembler_flush_keeps_a_hypothesis_without_final_text() {
        let mut turn = TurnAssembler::new(Duration::from_millis(500));
        turn.on_interim("What is the time");
        assert!(turn.has_open_piece());
        assert_eq!(turn.flush().as_deref(), Some("What is the time"));
        assert_eq!(turn.flush(), None);
    }

    #[test]
    fn adaptive_eot_fast_tracks_questions_and_protects_trailing_pauses() {
        let mut q = TurnAssembler::with_adaptive_eot(Duration::from_millis(1_000), true);
        let t0 = Instant::now();
        q.on_final("How would you shard a database?", t0);
        assert_eq!(q.poll(t0 + Duration::from_millis(170)), None);
        assert_eq!(
            q.poll(t0 + Duration::from_millis(185)).as_deref(),
            Some("How would you shard a database?")
        );

        let mut inc = TurnAssembler::with_adaptive_eot(Duration::from_millis(400), true);
        inc.on_final("Walk me through that outage because", t0);
        assert_eq!(inc.poll(t0 + Duration::from_millis(600)), None);
        assert_eq!(
            inc.poll(t0 + Duration::from_millis(1_000)).as_deref(),
            Some("Walk me through that outage because")
        );
    }

    async fn collect_events(
        config: GeminiLiveConfig,
        feed: impl FnOnce(mpsc::UnboundedSender<LiveInput>) + Send + 'static,
    ) -> Vec<LiveEvent> {
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let mut events = Vec::new();
        let stream = run_stream(config, input_rx, |event| events.push(event));
        feed(input_tx);
        tokio::time::timeout(Duration::from_secs(20), stream)
            .await
            .expect("stream must end");
        events
    }

    /// One question in two spoken pieces, then a stop request.
    async fn two_piece_question_events(live_captions: bool) -> Vec<LiveEvent> {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(2),
            interim("Let's talk"),
            final_piece("Let's talk about arrays."),
            interim("Given an array"),
            final_piece("Given an array of integers, find two sums."),
            MockStep::ExpectStreamEnd,
            MockStep::WaitForClose,
        ])
        .await;
        let config = GeminiLiveConfig {
            live_captions,
            ..test_config(endpoint)
        };
        let events = collect_events(config, |tx| {
            tokio::spawn(async move {
                for _ in 0..3 {
                    let _ = tx.send(LiveInput::Audio(vec![0.1; CHUNK_SAMPLES]));
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
                let _ = tx.send(LiveInput::Finish);
            });
        })
        .await;
        let report = server.await.unwrap();
        assert_eq!(report.keys, vec!["test-key"]);
        assert_eq!(report.setups, vec!["models/gemini-3.5-transcribe-live"]);
        assert_eq!(report.stream_ends, 1);
        assert_eq!(report.client_closes, 1);
        events
    }

    #[tokio::test]
    async fn stream_joins_pieces_into_one_turn_and_finishes_cleanly() {
        let events = two_piece_question_events(true).await;
        let finals: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                LiveEvent::Final(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            finals,
            vec!["Let's talk about arrays. Given an array of integers, find two sums."]
        );
        assert!(events.contains(&LiveEvent::Caption(
            "Let's talk about arrays. Given an array".to_string()
        )));
        assert!(!events.iter().any(|e| matches!(e, LiveEvent::Fatal(_))));
    }

    #[tokio::test]
    async fn stream_with_live_captions_off_sends_only_the_final_turn() {
        assert_eq!(
            two_piece_question_events(false).await,
            vec![LiveEvent::Final(
                "Let's talk about arrays. Given an array of integers, find two sums.".to_string()
            )]
        );
    }

    #[tokio::test]
    async fn invalid_key_close_is_fatal_without_reconnecting() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            MockStep::Close(1007, "API key not valid. Please pass a valid API key."),
        ])
        .await;
        let events = collect_events(test_config(endpoint), |tx| {
            let _ = tx.send(LiveInput::Audio(vec![0.0; CHUNK_SAMPLES]));
            std::mem::forget(tx);
        })
        .await;
        let report = server.await.unwrap();
        assert_eq!(report.connections, 1);
        assert!(matches!(
            events.as_slice(),
            [LiveEvent::Fatal(message)] if message.contains("API key not valid")
        ));
    }

    #[tokio::test]
    async fn lost_session_reconnects_and_keeps_the_open_hypothesis() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(1),
            interim("Design a rate"),
            MockStep::Drop,
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(1),
            final_piece("limiter for an API."),
            MockStep::ExpectStreamEnd,
            MockStep::WaitForClose,
        ])
        .await;
        let events = collect_events(test_config(endpoint), |tx| {
            tokio::spawn(async move {
                for _ in 0..40 {
                    if tx.send(LiveInput::Audio(vec![0.1; CHUNK_SAMPLES])).is_err() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                let _ = tx.send(LiveInput::Finish);
            });
        })
        .await;
        let report = server.await.unwrap();
        assert_eq!(report.connections, 2);
        assert_eq!(report.keys, vec!["test-key", "test-key"]);
        assert!(events.contains(&LiveEvent::Final(
            "Design a rate limiter for an API.".to_string()
        )));
        assert!(!events.iter().any(|e| matches!(e, LiveEvent::Fatal(_))));
    }

    /// Reads a 16 kHz mono 16-bit PCM WAV file.
    fn read_pcm16_mono_wav(path: &str) -> Vec<f32> {
        let bytes = std::fs::read(path).expect("read the WAV file");
        assert!(bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE");
        let mut offset = 12;
        let mut format_ok = false;
        while offset + 8 <= bytes.len() {
            let id = &bytes[offset..offset + 4];
            let size =
                u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
            let body = &bytes[offset + 8..(offset + 8 + size).min(bytes.len())];
            if id == b"fmt " {
                let channels = u16::from_le_bytes([body[2], body[3]]);
                let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                let bits = u16::from_le_bytes([body[14], body[15]]);
                assert_eq!(
                    (channels, rate, bits),
                    (1, 16_000, 16),
                    "need 16 kHz mono 16-bit PCM"
                );
                format_ok = true;
            } else if id == b"data" {
                assert!(format_ok, "fmt chunk must come before data");
                return body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32_768.0)
                    .collect();
            }
            offset += 8 + size + (size & 1);
        }
        panic!("no data chunk in {path}");
    }

    /// Live check against the real service. It needs network access, a Gemini API key, and a
    /// 16 kHz mono 16-bit WAV file with speech:
    /// `GEMINI_API_KEY=<key> GEMINI_LIVE_TEST_WAV=question.wav cargo test live_service -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs network, GEMINI_API_KEY, and GEMINI_LIVE_TEST_WAV"]
    async fn live_service_transcribes_a_wav_file_in_real_time() {
        let key = std::env::var("GEMINI_API_KEY").expect("set GEMINI_API_KEY");
        let path = std::env::var("GEMINI_LIVE_TEST_WAV").expect("set GEMINI_LIVE_TEST_WAV");
        let samples = read_pcm16_mono_wav(&path);
        let config = GeminiLiveConfig::from_settings(key, &AppSettings::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let feeder = tokio::spawn(async move {
            for chunk in samples.chunks(CHUNK_SAMPLES) {
                let _ = tx.send(LiveInput::Audio(chunk.to_vec()));
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            // Trailing quiet, as a listener who keeps the mic open would send.
            for _ in 0..30 {
                let _ = tx.send(LiveInput::Audio(vec![0.0; CHUNK_SAMPLES]));
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let _ = tx.send(LiveInput::Finish);
        });
        let started = Instant::now();
        let mut events = Vec::new();
        run_stream(config, rx, |event| {
            println!("{:>6} ms  {event:?}", started.elapsed().as_millis());
            events.push(event);
        })
        .await;
        feeder.await.unwrap();
        assert!(
            !events.iter().any(|e| matches!(e, LiveEvent::Fatal(_))),
            "{events:?}"
        );
        assert!(events.iter().any(|e| matches!(e, LiveEvent::Caption(_))));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LiveEvent::Final(text) if !text.is_empty()))
        );
    }
}
