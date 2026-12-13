//! Gemini Live streaming speech-to-text.
//!
//! Message format of the Gemini Live API (`BidiGenerateContent` over a WebSocket): the session
//! setup, the audio messages, and the server's transcription messages.
//!
//! Server behavior this module relies on (checked against the live service, December 2026):
//! - Server messages are JSON, usually sent in binary frames.
//! - `interimInputTranscription.text` holds the whole hypothesis for the piece in progress.
//! - `inputTranscription.text` arrives at each short pause (about one second), together with a
//!   `voiceActivity` `ACTIVITY_END`. One spoken question with pauses therefore arrives in pieces.

use base64::Engine as _;
use serde_json::{Value, json};

/// Dedicated low-latency transcription model of the Live API.
pub const DEFAULT_GEMINI_LIVE_MODEL: &str = "gemini-3.5-transcribe-live";
pub const GEMINI_LIVE_ENDPOINT: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

/// Settings for one Gemini Live stream. `Debug` hides the API key.
#[derive(Clone)]
pub struct GeminiLiveConfig {
    pub endpoint: String,
    pub api_key: String,
    /// Model resource name, for example `models/gemini-3.5-transcribe-live`.
    pub model: String,
    /// BCP-47 hints. Empty means automatic language detection.
    pub language_codes: Vec<String>,
}

impl std::fmt::Debug for GeminiLiveConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeminiLiveConfig")
            .field("endpoint", &self.endpoint)
            .field("api_key", &"<hidden>")
            .field("model", &self.model)
            .field("language_codes", &self.language_codes)
            .finish()
    }
}

impl GeminiLiveConfig {
    pub fn from_settings(api_key: String, model: &str, language: &str) -> Self {
        Self {
            endpoint: GEMINI_LIVE_ENDPOINT.to_string(),
            api_key,
            model: normalize_model_name(model),
            language_codes: language_hints(language),
        }
    }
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

/// First client message: model, text output, and input transcription settings.
pub fn setup_message(config: &GeminiLiveConfig) -> String {
    json!({
        "setup": {
            "model": normalize_model_name(&config.model),
            "generationConfig": { "responseModalities": ["TEXT"] },
            "inputAudioTranscription": { "languageCodes": config.language_codes },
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

/// Test helpers.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) fn test_config(endpoint: String) -> GeminiLiveConfig {
        GeminiLiveConfig {
            endpoint,
            api_key: "test-key".to_string(),
            model: normalize_model_name(""),
            language_codes: language_hints("en"),
        }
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
    }
}
