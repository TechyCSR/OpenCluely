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
//! - Voice-chat Live models such as `gemini-3.8-live` accept the setup, then close the session
//!   about one second later: "The requested combination of response modalities (TEXT) is not
//!   supported by the model". Only transcription models give the text output that captions need.
//! - Transcription sessions end after 10 minutes, so the stream opens a new session in time.

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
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
pub const GEMINI_LIVE_ENDPOINT: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

const SAMPLE_RATE: usize = 16_000;
/// 100 ms of audio per message, as the Live API guide advises.
const CHUNK_SAMPLES: usize = SAMPLE_RATE / 10;
/// Audio kept while a session connects or reconnects. Older audio is dropped first.
const MAX_BACKLOG_SAMPLES: usize = SAMPLE_RATE * 20;
/// Part of the pause that passes before the quiet timer starts. Measured on the live service:
/// the final piece arrives 0.7 to 1.6 s after speech ends, and new speech is reported 0.4 to
/// 1.1 s after it starts. A shorter wait would split one question with a short pause in two.
const SERVER_FINAL_DELAY_MS: u64 = 600;
const MIN_TURN_SILENCE_MS: u64 = 250;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Open a new session at the next pause after this session age.
const SESSION_SOFT_LIMIT: Duration = Duration::from_secs(8 * 60 + 30);
/// Open a new session at once after this age. The server ends transcription sessions at 10 min.
const SESSION_HARD_LIMIT: Duration = Duration::from_secs(9 * 60 + 30);
/// Longest wait for the final piece of open speech when a session ends on purpose.
const DRAIN_WAIT: Duration = Duration::from_millis(3_000);
/// Wait for late pieces when a session ends on purpose and no speech was open.
const IDLE_DRAIN_WAIT: Duration = Duration::from_millis(600);
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
/// A session that stays up this long counts as healthy, so the retry count starts again.
const HEALTHY_SESSION: Duration = Duration::from_secs(30);
const AUDIO_STREAM_END: &str = r#"{"realtimeInput":{"audioStreamEnd":true}}"#;

/// Common interview terms that the recognizer must not miss. The guide advises 100 terms or fewer.
const INTERVIEW_TERMS: &[&str] = &[
    "LeetCode",
    "HackerRank",
    "Big O",
    "time complexity",
    "space complexity",
    "hash map",
    "hash set",
    "linked list",
    "binary search",
    "binary tree",
    "BST",
    "BFS",
    "DFS",
    "trie",
    "heap",
    "priority queue",
    "deque",
    "DAG",
    "topological sort",
    "Dijkstra",
    "dynamic programming",
    "memoization",
    "backtracking",
    "two pointers",
    "sliding window",
    "union find",
    "segment tree",
    "bit manipulation",
    "API",
    "REST",
    "GraphQL",
    "gRPC",
    "microservices",
    "Kubernetes",
    "Docker",
    "Kafka",
    "Redis",
    "PostgreSQL",
    "MongoDB",
    "SQL",
    "NoSQL",
    "sharding",
    "load balancer",
    "CDN",
    "latency",
    "throughput",
    "CI/CD",
    "AWS",
    "GCP",
    "Azure",
    "OOP",
    "SOLID",
    "mutex",
    "deadlock",
    "race condition",
    "multithreading",
    "React",
    "Node.js",
    "STAR method",
];

/// Settings for one Gemini Live stream. `Debug` hides the API key.
#[derive(Clone)]
pub struct GeminiLiveConfig {
    pub endpoint: String,
    pub api_key: String,
    /// Model resource name, for example `models/gemini-3.5-transcribe-live`.
    pub model: String,
    /// BCP-47 hints. Empty means automatic language detection.
    pub language_codes: Vec<String>,
    pub custom_vocabulary: Vec<String>,
    /// Quiet time after the server's final piece before the joined turn becomes final.
    pub turn_silence: Duration,
}

impl std::fmt::Debug for GeminiLiveConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeminiLiveConfig")
            .field("endpoint", &self.endpoint)
            .field("api_key", &"<hidden>")
            .field("model", &self.model)
            .field("language_codes", &self.language_codes)
            .field("custom_vocabulary", &self.custom_vocabulary.len())
            .field("turn_silence", &self.turn_silence)
            .finish()
    }
}

impl GeminiLiveConfig {
    pub fn from_settings(
        api_key: String,
        model: &str,
        language: &str,
        vad_silence_ms: u32,
        coding_language: &str,
    ) -> Self {
        Self {
            endpoint: GEMINI_LIVE_ENDPOINT.to_string(),
            api_key,
            model: normalize_model_name(model),
            language_codes: language_hints(language),
            custom_vocabulary: interview_vocabulary(coding_language),
            turn_silence: turn_silence_for(vad_silence_ms),
        }
    }
}

/// Output of a Gemini Live stream.
#[derive(Debug, Clone, PartialEq, Eq)]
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
pub fn turn_silence_for(vad_silence_ms: u32) -> Duration {
    Duration::from_millis(
        u64::from(vad_silence_ms)
            .saturating_sub(SERVER_FINAL_DELAY_MS)
            .max(MIN_TURN_SILENCE_MS),
    )
}

/// Returns `models/<name>`, with the default model for an empty value.
pub fn normalize_model_name(model: &str) -> String {
    let name = model.trim().trim_start_matches("models/").trim();
    let name = if name.is_empty() {
        DEFAULT_GEMINI_LIVE_MODEL
    } else {
        name
    };
    format!("models/{name}")
}

/// Model list of the Gemini API.
pub const GEMINI_MODELS_URL: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const MAX_MODEL_LIST_PAGES: usize = 10;
const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(20);

/// One Live API model for the model list in Settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiLiveModelInfo {
    /// Model id without `models/`, for example `gemini-3.5-transcribe-live`.
    pub id: String,
    pub display_name: String,
    /// True for transcription models. Voice-chat Live models reply only with audio, and Google
    /// closes their session when the setup asks for text.
    pub captions: bool,
}

/// Transcription models give the text output that captions need.
pub fn gives_captions(model_id: &str) -> bool {
    model_id.to_ascii_lowercase().contains("transcribe")
}

/// Lists the models of this key that support the Live API (`bidiGenerateContent`).
/// Transcription models come first, and the default model is always in the list.
pub async fn list_live_models(
    client: &reqwest::Client,
    models_url: &str,
    api_key: &str,
) -> Result<Vec<GeminiLiveModelInfo>, String> {
    let mut models: Vec<GeminiLiveModelInfo> = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..MAX_MODEL_LIST_PAGES {
        let mut page_url = reqwest::Url::parse(models_url)
            .map_err(|e| format!("Bad model list address {models_url}: {e}"))?;
        {
            let mut query = page_url.query_pairs_mut();
            query.append_pair("pageSize", "1000");
            if let Some(token) = &page_token {
                query.append_pair("pageToken", token);
            }
        }
        let response = client
            .get(page_url)
            .timeout(MODEL_LIST_TIMEOUT)
            .header("x-goog-api-key", api_key)
            .send()
            .await
            .map_err(|e| format!("Could not get the model list from Google: {e}"))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| format!("Could not read the model list from Google: {e}"))?;
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| body.trim().chars().take(160).collect());
            return Err(format!(
                "Google refused the model list (HTTP {status}): {detail}"
            ));
        }
        let page: Value = serde_json::from_str(&body)
            .map_err(|e| format!("The model list from Google is not JSON: {e}"))?;
        for model in page
            .get("models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let live = model
                .get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .is_some_and(|methods| {
                    methods
                        .iter()
                        .any(|m| m.as_str() == Some("bidiGenerateContent"))
                });
            let id = model
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .trim_start_matches("models/")
                .to_string();
            if !live || id.is_empty() || models.iter().any(|m| m.id == id) {
                continue;
            }
            let display_name = model
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(&id)
                .to_string();
            models.push(GeminiLiveModelInfo {
                captions: gives_captions(&id),
                id,
                display_name,
            });
        }
        page_token = page
            .get("nextPageToken")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_string);
        if page_token.is_none() {
            break;
        }
    }
    if !models.iter().any(|m| m.id == DEFAULT_GEMINI_LIVE_MODEL) {
        models.push(GeminiLiveModelInfo {
            id: DEFAULT_GEMINI_LIVE_MODEL.to_string(),
            display_name: DEFAULT_GEMINI_LIVE_MODEL.to_string(),
            captions: true,
        });
    }
    models.sort_by(|a, b| b.captions.cmp(&a.captions).then_with(|| a.id.cmp(&b.id)));
    Ok(models)
}

/// Maps the voice language setting ("en", "auto", "hi", "pt-BR", ...) to BCP-47 hints.
/// An empty list tells the server to detect the language.
pub fn language_hints(language: &str) -> Vec<String> {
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

/// Interview vocabulary plus the spoken name of the selected coding language.
pub fn interview_vocabulary(coding_language: &str) -> Vec<String> {
    let mut terms: Vec<String> = INTERVIEW_TERMS.iter().map(|t| (*t).to_string()).collect();
    let spoken = match coding_language.trim().to_ascii_lowercase().as_str() {
        "cpp" => Some("C++"),
        "csharp" => Some("C#"),
        "python" => Some("Python"),
        "java" => Some("Java"),
        "javascript" => Some("JavaScript"),
        "typescript" => Some("TypeScript"),
        "go" => Some("Golang"),
        "rust" => Some("Rust"),
        "kotlin" => Some("Kotlin"),
        "swift" => Some("Swift"),
        "php" => Some("PHP"),
        "ruby" => Some("Ruby"),
        "bash" => Some("Bash"),
        _ => None,
    };
    if let Some(name) = spoken
        && !terms.iter().any(|t| t == name)
    {
        terms.push(name.to_string());
    }
    terms
}

/// First client message: model, text output, and input transcription settings.
pub fn setup_message(config: &GeminiLiveConfig) -> String {
    let mut transcription = Map::new();
    transcription.insert("languageCodes".into(), json!(config.language_codes));
    if !config.custom_vocabulary.is_empty() {
        transcription.insert("customVocabulary".into(), json!(config.custom_vocabulary));
    }
    json!({
        "setup": {
            "model": normalize_model_name(&config.model),
            "generationConfig": { "responseModalities": ["TEXT"] },
            "inputAudioTranscription": Value::Object(transcription),
        }
    })
    .to_string()
}

/// One `realtimeInput` audio message with little-endian 16-bit PCM at 16 kHz.
pub fn audio_message(samples: &[f32]) -> String {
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

/// The parts of one server message that the stream uses.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServerUpdate {
    pub setup_complete: bool,
    pub interim: Option<String>,
    pub final_text: Option<String>,
    pub activity_start: bool,
    pub activity_end: bool,
    pub go_away: bool,
}

/// Parses one server message. Returns `None` for text that is not JSON.
pub fn parse_server_message(raw: &str) -> Option<ServerUpdate> {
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
pub struct TurnAssembler {
    committed: String,
    interim: String,
    speaking: bool,
    quiet_since: Option<Instant>,
    silence: Duration,
    /// Last caption sent, so that a piece made final with the same words is not sent again.
    shown: String,
}

impl TurnAssembler {
    pub fn new(silence: Duration) -> Self {
        Self {
            committed: String::new(),
            interim: String::new(),
            speaking: false,
            quiet_since: None,
            silence,
            shown: String::new(),
        }
    }

    /// New hypothesis for the piece in progress. Returns the caption when it changed.
    pub fn on_interim(&mut self, text: &str) -> Option<String> {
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
    pub fn on_final(&mut self, text: &str, now: Instant) -> Option<String> {
        self.interim.clear();
        append_piece(&mut self.committed, text);
        self.speaking = false;
        self.quiet_since = Some(now);
        self.changed_caption()
    }

    pub fn on_activity_start(&mut self) {
        self.speaking = true;
        self.quiet_since = None;
    }

    pub fn on_activity_end(&mut self, now: Instant) {
        self.speaking = false;
        if self.quiet_since.is_none() {
            self.quiet_since = Some(now);
        }
    }

    /// True while speech is open: activity started, or a hypothesis waits for its final text.
    pub fn has_open_piece(&self) -> bool {
        self.speaking || !self.interim.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.committed.is_empty() && self.interim.is_empty()
    }

    /// Time at which the turn becomes final if no new speech starts.
    pub fn deadline(&self) -> Option<Instant> {
        if self.is_empty() || self.has_open_piece() {
            return None;
        }
        self.quiet_since.map(|since| since + self.silence)
    }

    /// Returns the final text of the turn when its quiet time has passed.
    pub fn poll(&mut self, now: Instant) -> Option<String> {
        match self.deadline() {
            Some(deadline) if now >= deadline => self.flush(),
            _ => None,
        }
    }

    /// Ends the turn now. A hypothesis without a final text is kept.
    pub fn flush(&mut self) -> Option<String> {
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
    pub fn close_open_piece(&mut self) {
        self.commit_interim();
        self.speaking = false;
    }

    /// Starts the quiet timer of a turn that a closed session left without one.
    pub fn on_session_ready(&mut self, now: Instant) {
        if !self.is_empty() && !self.has_open_piece() && self.quiet_since.is_none() {
            self.quiet_since = Some(now);
        }
    }

    /// Keeps the hypothesis of a piece whose session was lost, so that the words are not dropped.
    pub fn commit_interim(&mut self) {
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionEnd {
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

type LiveSocket =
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
/// error occurs. `emit` receives captions, final turns, and at most one fatal error.
pub async fn run_stream<F>(
    config: GeminiLiveConfig,
    mut input: mpsc::UnboundedReceiver<LiveInput>,
    mut emit: F,
) where
    F: FnMut(LiveEvent),
{
    let mut state = StreamState {
        backlog: VecDeque::new(),
        assembler: TurnAssembler::new(config.turn_silence),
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
                        "Gemini Live lost the connection {MAX_RECONNECT_ATTEMPTS} times in a row: {reason}"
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

fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_millis((500u64 << attempt.saturating_sub(1).min(4)).min(8_000))
}

async fn connect(config: &GeminiLiveConfig) -> Result<LiveSocket, SessionEnd> {
    let mut request = config
        .endpoint
        .as_str()
        .into_client_request()
        .map_err(|err| SessionEnd::Fatal(format!("Gemini Live endpoint is not valid: {err}")))?;
    let mut key = HeaderValue::from_str(config.api_key.trim()).map_err(|_| {
        SessionEnd::Fatal(
            "The stored Gemini API key cannot be sent. Save the key again in Settings -> AI Models."
                .to_string(),
        )
    })?;
    key.set_sensitive(true);
    request.headers_mut().insert("x-goog-api-key", key);
    match timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request)).await {
        Err(_) => Err(SessionEnd::Lost("connection timed out".to_string())),
        Ok(Err(err)) => Err(classify_connect_error(err)),
        Ok(Ok((socket, _response))) => Ok(socket),
    }
}

fn classify_connect_error(err: tungstenite::Error) -> SessionEnd {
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
/// unknown model) and quota errors do not recover by connecting again.
fn classify_close(code: u16, reason: &str) -> SessionEnd {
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
    SessionEnd::Lost(format!("server closed the session ({code}): {detail}"))
}

fn with_settings_hint(message: String) -> String {
    let lower = message.to_ascii_lowercase();
    if lower.contains("api key") || lower.contains("401") || lower.contains("403") {
        format!("{message} Check the Gemini key in Settings -> AI Models.")
    } else if lower.contains("response modalit") {
        // Voice-chat Live models (for example gemini-3.8-live) reply only with audio.
        format!(
            "{message} This model does not give text, and captions need text. Set the Gemini Live \
             Model in Settings -> Audio & Whisper to {DEFAULT_GEMINI_LIVE_MODEL} (an empty field \
             restores it)."
        )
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
            custom_vocabulary: vec!["BFS".to_string()],
            turn_silence: Duration::from_millis(250),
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
    fn setup_message_selects_text_output_hints_and_vocabulary() {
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
        assert_eq!(
            value["setup"]["inputAudioTranscription"]["customVocabulary"],
            json!(["BFS"])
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
        assert!(interview_vocabulary("cpp").iter().any(|t| t == "C++"));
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
    }

    #[test]
    fn a_model_without_text_output_names_the_transcription_model() {
        // The close reason that gemini-3.8-live sent on 2026-12-06.
        let reason = "The requested combination of response modalities (TEXT) is not supported by \
                      the model. models/gemini_api_beyond_live_rev25_";
        match classify_close(1007, reason) {
            SessionEnd::Fatal(message) => {
                assert!(message.contains("response modalities (TEXT)"), "{message}");
                assert!(message.contains("does not give text"), "{message}");
                assert!(message.contains(DEFAULT_GEMINI_LIVE_MODEL), "{message}");
                assert!(
                    !message.contains("Check the Gemini Live model"),
                    "{message}"
                );
            }
            _ => panic!("a model without text output must stop the stream"),
        }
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

    #[tokio::test]
    async fn stream_joins_pieces_into_one_turn_and_finishes_cleanly() {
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
        let events = collect_events(test_config(endpoint), |tx| {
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

    /// Live check against the real service. It needs network access, a Gemini key saved by the app
    /// in Windows Credential Manager, and a 16 kHz mono 16-bit WAV file with speech:
    /// `GEMINI_LIVE_TEST_WAV=question.wav cargo test live_service -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs network, a stored Gemini key, and GEMINI_LIVE_TEST_WAV"]
    async fn live_service_transcribes_a_wav_file_in_real_time() {
        let key = crate::config::secrets::load_api_key("gemini").expect("no Gemini key stored");
        let path = std::env::var("GEMINI_LIVE_TEST_WAV").expect("set GEMINI_LIVE_TEST_WAV");
        let samples = read_pcm16_mono_wav(&path);
        let config = GeminiLiveConfig::from_settings(key, "", "en", 1_800, "cpp");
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

    /// Serves one JSON page per request, in order, and returns the URL and the requests.
    async fn serve_json_pages(
        pages: Vec<(u16, String)>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in pages {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    request.extend_from_slice(&buf[..n]);
                    if n == 0 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                requests.push(String::from_utf8_lossy(&request).into_owned());
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
                let _ = socket.shutdown().await;
            }
            requests
        });
        (format!("http://{addr}/v1beta/models"), server)
    }

    #[tokio::test]
    async fn the_model_list_keeps_live_models_and_puts_transcription_first() {
        let first = json!({
            "models": [
                {"name": "models/gemini-3.8-flash", "displayName": "Gemini 3.8 Flash",
                 "supportedGenerationMethods": ["generateContent", "countTokens"]},
                {"name": "models/gemini-3.8-live", "displayName": "Gemini 3.8 Live",
                 "supportedGenerationMethods": ["bidiGenerateContent", "countTokens"]}
            ],
            "nextPageToken": "page-2"
        });
        let second = json!({
            "models": [
                {"name": "models/gemini-3.5-transcribe-live", "displayName": "Gemini 3.5 Transcribe Live",
                 "supportedGenerationMethods": ["bidiGenerateContent"]}
            ]
        });
        let (url, server) =
            serve_json_pages(vec![(200, first.to_string()), (200, second.to_string())]).await;
        let models = list_live_models(&reqwest::Client::new(), &url, "test-key")
            .await
            .unwrap();
        let ids: Vec<(&str, bool)> = models.iter().map(|m| (m.id.as_str(), m.captions)).collect();
        assert_eq!(
            ids,
            vec![
                ("gemini-3.5-transcribe-live", true),
                ("gemini-3.8-live", false)
            ]
        );
        assert_eq!(models[0].display_name, "Gemini 3.5 Transcribe Live");
        let requests = server.await.unwrap();
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("x-goog-api-key: test-key")
        );
        assert!(!requests[0].contains("test-key&") && !requests[0].contains("key=test-key"));
        assert!(requests[1].contains("pageToken=page-2"), "{}", requests[1]);
    }

    #[tokio::test]
    async fn the_model_list_adds_the_default_model_and_shows_google_errors() {
        let page = json!({
            "models": [
                {"name": "models/gemini-3.8-live", "supportedGenerationMethods": ["bidiGenerateContent"]}
            ]
        });
        let (url, _server) = serve_json_pages(vec![(200, page.to_string())]).await;
        let models = list_live_models(&reqwest::Client::new(), &url, "k")
            .await
            .unwrap();
        assert_eq!(models[0].id, DEFAULT_GEMINI_LIVE_MODEL);
        assert!(models[0].captions);
        assert_eq!(models[1].display_name, "gemini-3.8-live");
        assert!(!models[1].captions);

        let error = json!({"error": {"code": 400, "status": "INVALID_ARGUMENT",
            "message": "API key not valid. Please pass a valid API key."}});
        let (url, _server) = serve_json_pages(vec![(400, error.to_string())]).await;
        let err = list_live_models(&reqwest::Client::new(), &url, "bad")
            .await
            .unwrap_err();
        assert!(err.contains("HTTP 400"), "{err}");
        assert!(err.contains("API key not valid"), "{err}");
    }
}
