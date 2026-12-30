//! Real-time streaming transcription via Deepgram WebSocket API (Flux v2 for English semantic
//! turn detection, Nova-3 v1 streaming for multilingual / auto language).

use crate::config::settings::{AppSettings, ResponseSpeedMode};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{
    self, Message, client::IntoClientRequest, http::HeaderValue, http::StatusCode,
};
use tracing::warn;

const SAMPLE_RATE: usize = 16_000;
/// 80 ms per raw linear16 frame, matching Deepgram Flux recommendations.
const CHUNK_SAMPLES: usize = (SAMPLE_RATE * 80) / 1000;
const MAX_BACKLOG_SAMPLES: usize = SAMPLE_RATE * 15;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DRAIN_WAIT: Duration = Duration::from_millis(1_800);
const MAX_RECONNECT_ATTEMPTS: u32 = 4;
const HEALTHY_SESSION: Duration = Duration::from_secs(20);
const CLOSE_STREAM_JSON: &str = r#"{"type":"CloseStream"}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeepgramStreamMode {
    Flux,
    Nova3,
}

#[derive(Clone)]
pub struct DeepgramLiveConfig {
    pub endpoint: String,
    pub api_key: String,
    pub mode: DeepgramStreamMode,
    pub live_captions: bool,
}

impl DeepgramLiveConfig {
    pub fn from_settings(api_key: String, settings: &AppSettings) -> Self {
        let lang = settings.whisper_language.trim().to_ascii_lowercase();
        let use_flux = lang.is_empty() || lang == "en" || lang.starts_with("en-");
        if use_flux {
            let eot = match settings.response_speed {
                ResponseSpeedMode::Instant => "0.72",
                ResponseSpeedMode::Balanced => "0.76",
                ResponseSpeedMode::Deep => "0.84",
            };
            let eager = if settings.response_speed == ResponseSpeedMode::Instant {
                "&eager_eot_threshold=0.48"
            } else {
                ""
            };
            let endpoint = format!(
                "wss://api.deepgram.com/v2/listen?model=flux-general-en&encoding=linear16&sample_rate=16000&eot_threshold={eot}{eager}&eot_timeout_ms=3200"
            );
            Self {
                endpoint,
                api_key,
                mode: DeepgramStreamMode::Flux,
                live_captions: settings.live_captions,
            }
        } else {
            let lang_param = if lang == "auto" {
                "multi"
            } else {
                lang.as_str()
            };
            let endpointing_ms = match settings.response_speed {
                ResponseSpeedMode::Instant => 320,
                ResponseSpeedMode::Balanced => 480,
                ResponseSpeedMode::Deep => 800,
            };
            let endpoint = format!(
                "wss://api.deepgram.com/v1/listen?model=nova-3&encoding=linear16&sample_rate=16000&interim_results=true&endpointing={endpointing_ms}&utterance_end_ms=900&smart_format=true&language={lang_param}"
            );
            Self {
                endpoint,
                api_key,
                mode: DeepgramStreamMode::Nova3,
                live_captions: settings.live_captions,
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeepgramEvent {
    Caption(String),
    EagerTurn(String),
    TurnResumed,
    Final(String),
    Fatal(String),
}

#[derive(Debug)]
pub enum DeepgramInput {
    Audio(Vec<f32>),
    Finish,
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

enum CloseOutcome {
    Finished,
    Lost(String),
    Fatal(String),
}

pub fn encode_pcm16_le_bytes(samples: &[f32]) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let v = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    pcm
}

fn append_clean(buffer: &mut String, piece: &str) {
    let p = piece.trim();
    if p.is_empty() {
        return;
    }
    if !buffer.is_empty() {
        buffer.push(' ');
    }
    buffer.push_str(p);
}

pub struct NovaTurnBuffer {
    committed: String,
    interim: String,
}

impl NovaTurnBuffer {
    fn new() -> Self {
        Self {
            committed: String::new(),
            interim: String::new(),
        }
    }

    fn apply(
        &mut self,
        transcript: &str,
        is_final: bool,
        speech_final: bool,
    ) -> Vec<DeepgramEvent> {
        let mut out = Vec::new();
        let text = transcript.trim();
        if is_final {
            self.interim.clear();
            append_clean(&mut self.committed, text);
            if speech_final {
                let done = std::mem::take(&mut self.committed);
                if !done.is_empty() {
                    out.push(DeepgramEvent::Final(done));
                }
            } else if !self.committed.is_empty() {
                out.push(DeepgramEvent::Caption(self.committed.clone()));
            }
        } else if !text.is_empty() {
            self.interim = text.to_string();
            let mut full = self.committed.clone();
            append_clean(&mut full, &self.interim);
            if !full.is_empty() {
                out.push(DeepgramEvent::Caption(full));
            }
        }
        out
    }

    fn flush(&mut self) -> Option<DeepgramEvent> {
        let interim = std::mem::take(&mut self.interim);
        append_clean(&mut self.committed, &interim);
        let done = std::mem::take(&mut self.committed);
        (!done.is_empty()).then_some(DeepgramEvent::Final(done))
    }
}

pub fn parse_flux_message(raw: &str) -> Vec<DeepgramEvent> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    if val.get("type").and_then(Value::as_str) != Some("TurnInfo") {
        return Vec::new();
    }
    let event = val.get("event").and_then(Value::as_str).unwrap_or_default();
    let transcript = val
        .get("transcript")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();

    match event {
        "Update" | "StartOfTurn" if !transcript.is_empty() => {
            vec![DeepgramEvent::Caption(transcript)]
        }
        "EagerEndOfTurn" if !transcript.is_empty() => vec![
            DeepgramEvent::Caption(transcript.clone()),
            DeepgramEvent::EagerTurn(transcript),
        ],
        "TurnResumed" => vec![DeepgramEvent::TurnResumed],
        "EndOfTurn" if !transcript.is_empty() => vec![DeepgramEvent::Final(transcript)],
        _ => Vec::new(),
    }
}

pub fn parse_nova_message(raw: &str, buf: &mut NovaTurnBuffer) -> Vec<DeepgramEvent> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    match val.get("type").and_then(Value::as_str) {
        Some("UtteranceEnd") => buf.flush().into_iter().collect(),
        Some("Results") => {
            let transcript = val
                .pointer("/channel/alternatives/0/transcript")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let is_final = val
                .get("is_final")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let speech_final = val
                .get("speech_final")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            buf.apply(transcript, is_final, speech_final)
        }
        _ => Vec::new(),
    }
}

fn classify_ws_connect_err(err: tungstenite::Error) -> CloseOutcome {
    if let tungstenite::Error::Http(resp) = &err {
        let status = resp.status();
        let body = resp
            .body()
            .as_deref()
            .map(String::from_utf8_lossy)
            .map(|s| s.chars().take(180).collect::<String>())
            .unwrap_or_default();
        let msg = format!("Deepgram WebSocket rejected (HTTP {status}): {body}");
        if matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::PAYMENT_REQUIRED
        ) {
            return CloseOutcome::Fatal(format!(
                "{msg} Check your Deepgram API key in Settings -> Audio & Whisper."
            ));
        }
        return CloseOutcome::Lost(msg);
    }
    CloseOutcome::Lost(err.to_string())
}

async fn connect_deepgram(config: &DeepgramLiveConfig) -> Result<Socket, CloseOutcome> {
    let mut req = config
        .endpoint
        .as_str()
        .into_client_request()
        .map_err(|e| CloseOutcome::Fatal(format!("Invalid Deepgram endpoint: {e}")))?;
    let auth = HeaderValue::from_str(&format!("Token {}", config.api_key)).map_err(|_| {
        CloseOutcome::Fatal("Invalid Deepgram API key characters. Re-save key in Settings.".into())
    })?;
    req.headers_mut().insert("Authorization", auth);
    // Ensure ring TLS provider is installed once before wss:// connect.
    let _ = rustls::crypto::ring::default_provider().install_default();

    match timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(req)).await {
        Err(_) => Err(CloseOutcome::Lost(
            "Deepgram connection timed out".to_string(),
        )),
        Ok(Err(err)) => Err(classify_ws_connect_err(err)),
        Ok(Ok((ws, _))) => Ok(ws),
    }
}

struct DeepgramState {
    backlog: VecDeque<f32>,
    nova_buf: NovaTurnBuffer,
    finishing: bool,
}

impl DeepgramState {
    fn accept(&mut self, item: Option<DeepgramInput>) {
        match item {
            Some(DeepgramInput::Audio(samples)) => {
                self.backlog.extend(samples);
                let excess = self.backlog.len().saturating_sub(MAX_BACKLOG_SAMPLES);
                if excess > 0 {
                    self.backlog.drain(..excess);
                }
            }
            Some(DeepgramInput::Finish) | None => self.finishing = true,
        }
    }

    fn take_chunk(&mut self, all: bool) -> Option<Vec<f32>> {
        if self.backlog.len() >= CHUNK_SAMPLES || (all && !self.backlog.is_empty()) {
            let count = self.backlog.len().min(CHUNK_SAMPLES);
            Some(self.backlog.drain(..count).collect())
        } else {
            None
        }
    }
}

async fn run_one_session<F: FnMut(DeepgramEvent)>(
    config: &DeepgramLiveConfig,
    socket: Socket,
    input: &mut mpsc::UnboundedReceiver<DeepgramInput>,
    state: &mut DeepgramState,
    emit: &mut F,
) -> (CloseOutcome, bool) {
    let (mut sink, mut stream) = socket.split();
    let mut drain_until: Option<Instant> = None;

    loop {
        if drain_until.is_none() {
            while let Some(chunk) = state.take_chunk(state.finishing) {
                let bytes = encode_pcm16_le_bytes(&chunk);
                if let Err(e) = sink.send(Message::Binary(bytes.into())).await {
                    return (CloseOutcome::Lost(format!("audio send failed: {e}")), true);
                }
            }
            if state.finishing {
                let _ = sink.send(Message::text(CLOSE_STREAM_JSON)).await;
                drain_until = Some(Instant::now() + DRAIN_WAIT);
            }
        }

        if let Some(until) = drain_until
            && Instant::now() >= until
        {
            let _ = sink.send(Message::Close(None)).await;
            return (CloseOutcome::Finished, true);
        }

        let wait_fut =
            sleep_until(drain_until.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600)));
        tokio::select! {
            frame = stream.next() => {
                match frame {
                    Some(Ok(Message::Text(txt))) => {
                        let events = match config.mode {
                            DeepgramStreamMode::Flux => parse_flux_message(&txt),
                            DeepgramStreamMode::Nova3 => parse_nova_message(&txt, &mut state.nova_buf),
                        };
                        for ev in events {
                            emit(ev);
                        }
                    }
                    Some(Ok(Message::Close(cf))) => {
                        let reason = cf.map(|f| f.reason.to_string()).unwrap_or_default();
                        if state.finishing || drain_until.is_some() {
                            return (CloseOutcome::Finished, true);
                        }
                        return (CloseOutcome::Lost(format!("closed: {reason}")), true);
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        return (CloseOutcome::Lost(format!("socket error: {e}")), true);
                    }
                    None => {
                        if state.finishing || drain_until.is_some() {
                            return (CloseOutcome::Finished, true);
                        }
                        return (CloseOutcome::Lost("stream ended unexpectedly".to_string()), true);
                    }
                }
            }
            item = input.recv(), if drain_until.is_none() && !state.finishing => state.accept(item),
            _ = wait_fut, if drain_until.is_some() => {}
        }
    }
}

pub async fn run_deepgram_stream<F>(
    config: DeepgramLiveConfig,
    mut input: mpsc::UnboundedReceiver<DeepgramInput>,
    mut emit: F,
) where
    F: FnMut(DeepgramEvent),
{
    let live_captions = config.live_captions;
    let mut emit = |ev: DeepgramEvent| {
        if live_captions || !matches!(ev, DeepgramEvent::Caption(_)) {
            emit(ev);
        }
    };
    let mut state = DeepgramState {
        backlog: VecDeque::new(),
        nova_buf: NovaTurnBuffer::new(),
        finishing: false,
    };
    let mut failures = 0u32;

    loop {
        let started = Instant::now();
        let (outcome, ready) = match connect_deepgram(&config).await {
            Ok(sock) => run_one_session(&config, sock, &mut input, &mut state, &mut emit).await,
            Err(outcome) => (outcome, false),
        };
        if ready && started.elapsed() >= HEALTHY_SESSION {
            failures = 0;
        }
        match outcome {
            CloseOutcome::Finished => break,
            CloseOutcome::Fatal(msg) => {
                if let Some(ev) = state.nova_buf.flush() {
                    emit(ev);
                }
                emit(DeepgramEvent::Fatal(msg));
                return;
            }
            CloseOutcome::Lost(reason) => {
                if state.finishing {
                    break;
                }
                failures += 1;
                if failures > MAX_RECONNECT_ATTEMPTS {
                    if let Some(ev) = state.nova_buf.flush() {
                        emit(ev);
                    }
                    emit(DeepgramEvent::Fatal(format!(
                        "Deepgram stream stopped after {MAX_RECONNECT_ATTEMPTS} reconnect failures: {reason}"
                    )));
                    return;
                }
                warn!(%reason, attempt = failures, "Deepgram live stream lost, reconnecting");
                let deadline =
                    Instant::now() + Duration::from_millis((400u64 << (failures - 1)).min(4_000));
                while !state.finishing {
                    tokio::select! {
                        item = input.recv() => state.accept(item),
                        _ = sleep_until(deadline) => break,
                    }
                }
            }
        }
        if state.finishing && state.backlog.is_empty() {
            break;
        }
    }
    if let Some(ev) = state.nova_buf.flush() {
        emit(ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flux_turn_info_lifecycle_cleanly() {
        let eager = parse_flux_message(
            r#"{"type":"TurnInfo","event":"EagerEndOfTurn","transcript":"How do you shard PostgreSQL?"}"#,
        );
        assert_eq!(
            eager,
            vec![
                DeepgramEvent::Caption("How do you shard PostgreSQL?".into()),
                DeepgramEvent::EagerTurn("How do you shard PostgreSQL?".into()),
            ]
        );
        assert_eq!(
            parse_flux_message(
                r#"{"type":"TurnInfo","event":"TurnResumed","transcript":"and handle lag"}"#
            ),
            vec![DeepgramEvent::TurnResumed]
        );
        assert_eq!(
            parse_flux_message(
                r#"{"type":"TurnInfo","event":"EndOfTurn","transcript":"How do you shard PostgreSQL and handle lag?"}"#
            ),
            vec![DeepgramEvent::Final(
                "How do you shard PostgreSQL and handle lag?".into()
            )]
        );
    }

    #[test]
    fn parses_nova3_interim_and_final_turns() {
        let mut buf = NovaTurnBuffer::new();
        assert_eq!(
            parse_nova_message(
                r#"{"type":"Results","is_final":false,"speech_final":false,"channel":{"alternatives":[{"transcript":"What is"}]}}"#,
                &mut buf
            ),
            vec![DeepgramEvent::Caption("What is".into())]
        );
        assert_eq!(
            parse_nova_message(
                r#"{"type":"Results","is_final":true,"speech_final":true,"channel":{"alternatives":[{"transcript":"What is Redis?"}]}}"#,
                &mut buf
            ),
            vec![DeepgramEvent::Final("What is Redis?".into())]
        );
    }

    #[test]
    fn config_selects_flux_for_english_and_nova3_for_multilingual() {
        let flux_balanced = DeepgramLiveConfig::from_settings(
            "k".into(),
            &AppSettings {
                whisper_language: "en".into(),
                ..Default::default()
            },
        );
        assert_eq!(flux_balanced.mode, DeepgramStreamMode::Flux);
        assert!(flux_balanced.endpoint.contains("v2/listen"));
        assert!(flux_balanced.endpoint.contains("eot_threshold=0.76"));
        assert!(!flux_balanced.endpoint.contains("eager_eot_threshold="));

        let flux_instant = DeepgramLiveConfig::from_settings(
            "k".into(),
            &AppSettings {
                whisper_language: "en".into(),
                response_speed: ResponseSpeedMode::Instant,
                ..Default::default()
            },
        );
        assert_eq!(flux_instant.mode, DeepgramStreamMode::Flux);
        assert!(flux_instant.endpoint.contains("eager_eot_threshold=0.48"));

        let nova = DeepgramLiveConfig::from_settings(
            "k".into(),
            &AppSettings {
                whisper_language: "hi".into(),
                ..Default::default()
            },
        );
        assert_eq!(nova.mode, DeepgramStreamMode::Nova3);
        assert!(nova.endpoint.contains("v1/listen"));
        assert!(nova.endpoint.contains("language=hi"));
    }
}
