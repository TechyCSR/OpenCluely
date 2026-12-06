use crate::platform::traits::StealthConfig;
use crate::stt::gemini_live::DEFAULT_GEMINI_LIVE_MODEL;
use crate::stt::whisper::is_custom_model_file_name;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AudioSourceMode {
    Mic,
    Loopback,
    Dual,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LlmProviderId {
    Gemini,
    Groq,
    Openrouter,
    Openai,
    Anthropic,
    Ollama,
    Custom,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SttEngineMode {
    LocalWhisper,
    GroqWhisper,
    Deepgram,
    AzureRest,
    /// Real-time streaming transcription through the Gemini Live API.
    GeminiLive,
    /// A speech-to-text server on this PC or network (whisper.cpp server or an OpenAI-style one).
    LocalServer,
}

/// A built-in offline Whisper model, or a whisper.cpp GGML file that the user added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhisperModelId {
    BaseEnQ5,
    SmallQ5,
    LargeV3TurboQ5,
    /// File name of an added model in the models folder. Stored as `custom:<file name>`.
    Custom(String),
}

const CUSTOM_MODEL_ID_PREFIX: &str = "custom:";

impl WhisperModelId {
    pub const BUILT_IN: [WhisperModelId; 3] = [Self::BaseEnQ5, Self::SmallQ5, Self::LargeV3TurboQ5];

    /// The id that settings and the UI use.
    pub fn as_id(&self) -> String {
        match self {
            Self::BaseEnQ5 => "base.en.q5_1".to_string(),
            Self::SmallQ5 => "small.q5_0".to_string(),
            Self::LargeV3TurboQ5 => "large-v3-turbo-q5_0".to_string(),
            Self::Custom(name) => format!("{CUSTOM_MODEL_ID_PREFIX}{name}"),
        }
    }

    /// Reads an id. An added model needs a plain `.bin` file name, so an id cannot point
    /// outside the models folder.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "base.en.q5_1" => Some(Self::BaseEnQ5),
            "small.q5_0" => Some(Self::SmallQ5),
            "large-v3-turbo-q5_0" => Some(Self::LargeV3TurboQ5),
            other => other
                .strip_prefix(CUSTOM_MODEL_ID_PREFIX)
                .filter(|name| is_custom_model_file_name(name))
                .map(|name| Self::Custom(name.to_string())),
        }
    }
}

impl Serialize for WhisperModelId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_id())
    }
}

impl<'de> Deserialize<'de> for WhisperModelId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown Whisper model `{raw}`")))
    }
}

/// A bad model id in settings.json selects the default model, so the other settings stay.
fn whisper_model_or_default<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<WhisperModelId, D::Error> {
    let raw = String::deserialize(deserializer)?;
    Ok(WhisperModelId::parse(&raw).unwrap_or(WhisperModelId::SmallQ5))
}

/// whisper.cpp server defaults: `whisper-server` listens on 127.0.0.1:8080 at `/inference`.
pub const DEFAULT_LOCAL_STT_URL: &str = "http://127.0.0.1:8080/inference";

fn default_local_stt_url() -> String {
    DEFAULT_LOCAL_STT_URL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRoute {
    pub provider: LlmProviderId,
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
    pub enabled: bool,
}

fn default_typer_delay_secs() -> u8 {
    5
}

fn default_gemini_live_model() -> String {
    DEFAULT_GEMINI_LIVE_MODEL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub coding_language: String,
    pub active_skill: String,
    pub audio_source_mode: AudioSourceMode,
    pub stt_engine: SttEngineMode,
    #[serde(deserialize_with = "whisper_model_or_default")]
    pub whisper_model: WhisperModelId,
    pub whisper_language: String,
    pub vad_silence_ms: u32,
    /// Live API model for the Gemini Live voice engine.
    #[serde(default = "default_gemini_live_model")]
    pub gemini_live_model: String,
    /// Send each finished speaker (interviewer) turn to the AI without a click.
    #[serde(default)]
    pub voice_auto_answer: bool,
    /// Transcription address of the local speech-to-text server.
    #[serde(default = "default_local_stt_url")]
    pub local_stt_url: String,
    /// Model name sent to the local server. Empty sends no model field.
    #[serde(default)]
    pub local_stt_model: String,
    pub ocr_prefer_text_fast_path: bool,
    pub live_watch_enabled: bool,
    pub live_watch_interval_ms: u32,
    pub stealth: StealthConfig,
    pub window_gap_px: u32,
    pub routes: Vec<ProviderRoute>,
    pub typer_wpm: u16,
    pub typer_trim_indent: bool,
    #[serde(default = "default_typer_delay_secs")]
    pub typer_delay_secs: u8,
    #[serde(default)]
    pub typer_tap_enabled: bool,
    pub onboarding_completed: bool,
}

impl AppSettings {
    /// True when a running voice listener must restart: it reads these settings once at start.
    pub fn listener_settings_differ(&self, other: &AppSettings) -> bool {
        self.stt_engine != other.stt_engine
            || self.whisper_model != other.whisper_model
            || self.whisper_language != other.whisper_language
            || self.audio_source_mode != other.audio_source_mode
            || self.vad_silence_ms != other.vad_silence_ms
            || self.gemini_live_model != other.gemini_live_model
            // A Gemini Live session takes its word list from the coding language at start.
            || (other.stt_engine == SttEngineMode::GeminiLive
                && self.coding_language != other.coding_language)
            || (other.stt_engine == SttEngineMode::LocalServer
                && (self.local_stt_url != other.local_stt_url
                    || self.local_stt_model != other.local_stt_model))
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            coding_language: "cpp".to_string(),
            active_skill: "dsa".to_string(),
            audio_source_mode: AudioSourceMode::Dual,
            stt_engine: SttEngineMode::LocalWhisper,
            whisper_model: WhisperModelId::SmallQ5,
            whisper_language: "en".to_string(),
            vad_silence_ms: 1800,
            gemini_live_model: default_gemini_live_model(),
            voice_auto_answer: false,
            local_stt_url: default_local_stt_url(),
            local_stt_model: String::new(),
            ocr_prefer_text_fast_path: true,
            live_watch_enabled: false,
            live_watch_interval_ms: 2500,
            stealth: StealthConfig::default(),
            window_gap_px: 10,
            routes: vec![
                ProviderRoute {
                    provider: LlmProviderId::Gemini,
                    model: "gemini-2.5-flash".to_string(),
                    base_url: None,
                    enabled: true,
                },
                ProviderRoute {
                    provider: LlmProviderId::Groq,
                    model: DEFAULT_GROQ_MODEL.to_string(),
                    base_url: None,
                    enabled: false,
                },
                ProviderRoute {
                    provider: LlmProviderId::Openrouter,
                    model: "openrouter/auto".to_string(),
                    base_url: None,
                    enabled: false,
                },
                ProviderRoute {
                    provider: LlmProviderId::Openai,
                    model: "gpt-4.1-mini".to_string(),
                    base_url: None,
                    enabled: false,
                },
                ProviderRoute {
                    provider: LlmProviderId::Anthropic,
                    model: "claude-sonnet-4-20250514".to_string(),
                    base_url: None,
                    enabled: false,
                },
                ProviderRoute {
                    provider: LlmProviderId::Ollama,
                    model: "qwen2.5-coder:7b".to_string(),
                    base_url: Some("http://127.0.0.1:11434".to_string()),
                    enabled: false,
                },
                ProviderRoute {
                    provider: LlmProviderId::Custom,
                    model: "llama-3.3-70b-instruct".to_string(),
                    base_url: Some("https://api.example.com/v1".to_string()),
                    enabled: false,
                },
            ],
            typer_wpm: 88,
            typer_trim_indent: true,
            typer_delay_secs: default_typer_delay_secs(),
            typer_tap_enabled: false,
            onboarding_completed: false,
        }
    }
}

/// Groq model for new Groq routes. Groq names it as the replacement for the retired model.
const DEFAULT_GROQ_MODEL: &str = "openai/gpt-oss-120b";
/// Groq shut this model down on 2026-08-16, so a route that names it gets only errors.
const RETIRED_GROQ_MODEL: &str = "llama-3.3-70b-versatile";

/// Ensures missing default provider presets are present and never boots locked in click-through mode.
pub fn normalize_loaded_settings(mut settings: AppSettings) -> AppSettings {
    for route in &mut settings.routes {
        if route.provider == LlmProviderId::Groq && route.model.trim() == RETIRED_GROQ_MODEL {
            route.model = DEFAULT_GROQ_MODEL.to_string();
        }
    }
    settings.stealth.click_through = false;
    settings.typer_delay_secs = settings.typer_delay_secs.min(15);
    if settings.gemini_live_model.trim().is_empty() {
        settings.gemini_live_model = default_gemini_live_model();
    }
    settings.local_stt_url = settings.local_stt_url.trim().to_string();
    if settings.local_stt_url.is_empty() {
        settings.local_stt_url = default_local_stt_url();
    }
    settings.local_stt_model = settings.local_stt_model.trim().to_string();
    for preset in AppSettings::default().routes {
        if !settings
            .routes
            .iter()
            .any(|existing| existing.provider == preset.provider)
        {
            settings.routes.push(preset);
        }
    }
    settings
}

pub fn settings_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config directory: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed creating config directory: {e}"))?;
    Ok(dir.join("settings.json"))
}

pub fn load_settings(app: &AppHandle) -> AppSettings {
    let Ok(path) = settings_file_path(app) else {
        return AppSettings::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings::default();
    };
    let parsed: AppSettings = serde_json::from_str(&raw).unwrap_or_default();
    normalize_loaded_settings(parsed)
}

pub fn save_settings(app: &AppHandle, settings: &AppSettings) -> Result<(), String> {
    let path = settings_file_path(app)?;
    let serialized = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("failed serializing settings: {e}"))?;
    fs::write(path, serialized).map_err(|e| format!("failed saving settings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_restarts_only_for_voice_settings() {
        let base = AppSettings::default();
        let voice_changes: [fn(&mut AppSettings); 6] = [
            |s| s.stt_engine = SttEngineMode::GroqWhisper,
            |s| s.whisper_model = WhisperModelId::BaseEnQ5,
            |s| s.whisper_language = "hi".to_string(),
            |s| s.audio_source_mode = AudioSourceMode::Mic,
            |s| s.vad_silence_ms = 900,
            |s| s.gemini_live_model = "gemini-live-test".to_string(),
        ];
        for change in voice_changes {
            let mut next = base.clone();
            change(&mut next);
            assert!(base.listener_settings_differ(&next), "{next:?}");
        }
        let mut other = base.clone();
        other.active_skill = "system_design".to_string();
        other.stealth.opacity = 0.5;
        other.live_watch_enabled = true;
        assert!(!base.listener_settings_differ(&other));

        // The coding language matters only to a Gemini Live session (its word list).
        let mut whisper = base.clone();
        whisper.stt_engine = SttEngineMode::LocalWhisper;
        let mut whisper_lang = whisper.clone();
        whisper_lang.coding_language = "rust".to_string();
        assert!(!whisper.listener_settings_differ(&whisper_lang));
        let mut live = base.clone();
        live.stt_engine = SttEngineMode::GeminiLive;
        let mut live_lang = live.clone();
        live_lang.coding_language = "rust".to_string();
        assert!(live.listener_settings_differ(&live_lang));

        // The local server address and model matter only to the Local Server engine.
        let mut whisper_url = whisper.clone();
        whisper_url.local_stt_url = "http://127.0.0.1:8000/v1/audio/transcriptions".to_string();
        assert!(!whisper.listener_settings_differ(&whisper_url));
        let mut server = base.clone();
        server.stt_engine = SttEngineMode::LocalServer;
        let mut server_url = server.clone();
        server_url.local_stt_url = "http://127.0.0.1:8000/v1/audio/transcriptions".to_string();
        assert!(server.listener_settings_differ(&server_url));
        let mut server_model = server.clone();
        server_model.local_stt_model = "Systran/faster-whisper-small".to_string();
        assert!(server.listener_settings_differ(&server_model));
    }

    #[test]
    fn whisper_model_ids_round_trip_and_added_models_stay_in_the_models_folder() {
        for id in WhisperModelId::BUILT_IN {
            assert_eq!(WhisperModelId::parse(&id.as_id()), Some(id.clone()));
        }
        let custom = WhisperModelId::Custom("ggml-medium.en-q5_0.bin".to_string());
        assert_eq!(custom.as_id(), "custom:ggml-medium.en-q5_0.bin");
        let json = serde_json::to_string(&custom).expect("serialize id");
        assert_eq!(json, "\"custom:ggml-medium.en-q5_0.bin\"");
        let parsed: WhisperModelId = serde_json::from_str(&json).expect("deserialize id");
        assert_eq!(parsed, custom);

        for bad in [
            "custom:../ggml-medium.bin",
            "custom:C:\\models\\ggml-medium.bin",
            "custom:ggml-medium.gguf",
            "custom:",
            "medium",
        ] {
            assert_eq!(WhisperModelId::parse(bad), None, "{bad}");
            assert!(serde_json::from_str::<WhisperModelId>(&format!("{bad:?}")).is_err());
        }
    }

    #[test]
    fn a_bad_whisper_model_id_keeps_the_other_settings() {
        let mut value = serde_json::to_value(AppSettings {
            coding_language: "rust".to_string(),
            ..Default::default()
        })
        .expect("serialize settings");
        let object = value.as_object_mut().expect("settings object");
        object.insert(
            "whisperModel".to_string(),
            serde_json::json!("custom:../x.bin"),
        );
        object.remove("localSttUrl");
        object.remove("localSttModel");
        let parsed: AppSettings = serde_json::from_value(value).expect("deserialize settings");
        assert_eq!(parsed.whisper_model, WhisperModelId::SmallQ5);
        assert_eq!(parsed.coding_language, "rust");
        assert_eq!(parsed.local_stt_url, DEFAULT_LOCAL_STT_URL);
        assert_eq!(parsed.local_stt_model, "");

        let blank = AppSettings {
            local_stt_url: "  ".to_string(),
            local_stt_model: " whisper-1 ".to_string(),
            ..Default::default()
        };
        let normalized = normalize_loaded_settings(blank);
        assert_eq!(normalized.local_stt_url, DEFAULT_LOCAL_STT_URL);
        assert_eq!(normalized.local_stt_model, "whisper-1");
    }

    #[test]
    fn settings_round_trip_preserves_stealth_and_routes() {
        let mut s = AppSettings {
            coding_language: "rust".to_string(),
            ..Default::default()
        };
        s.stealth.opaque_mode = true;
        s.stealth.opacity = 0.85;

        let json = serde_json::to_string(&s).expect("serialize settings");
        let parsed: AppSettings = serde_json::from_str(&json).expect("deserialize settings");
        assert_eq!(parsed.coding_language, "rust");
        assert!(parsed.stealth.opaque_mode);
        assert!((parsed.stealth.opacity - 0.85).abs() < f32::EPSILON);
    }

    #[test]
    fn settings_without_gemini_live_fields_load_with_defaults() {
        let mut value = serde_json::to_value(AppSettings::default()).expect("serialize settings");
        let object = value.as_object_mut().expect("settings object");
        object.remove("geminiLiveModel");
        object.remove("voiceAutoAnswer");
        object.insert("sttEngine".to_string(), serde_json::json!("gemini_live"));
        let parsed: AppSettings = serde_json::from_value(value).expect("deserialize settings");
        assert_eq!(parsed.stt_engine, SttEngineMode::GeminiLive);
        assert_eq!(parsed.gemini_live_model, DEFAULT_GEMINI_LIVE_MODEL);
        assert!(!parsed.voice_auto_answer);

        let blank = AppSettings {
            gemini_live_model: "  ".to_string(),
            ..Default::default()
        };
        assert_eq!(
            normalize_loaded_settings(blank).gemini_live_model,
            DEFAULT_GEMINI_LIVE_MODEL
        );
    }

    #[test]
    fn normalize_loaded_settings_resets_click_through_and_backfills_providers() {
        let mut partial = AppSettings::default();
        partial.stealth.click_through = true;
        partial
            .routes
            .retain(|r| r.provider == LlmProviderId::Gemini);

        let normalized = normalize_loaded_settings(partial);
        assert!(!normalized.stealth.click_through);
        assert!(
            normalized
                .routes
                .iter()
                .any(|r| r.provider == LlmProviderId::Openai)
        );
        assert!(
            normalized
                .routes
                .iter()
                .any(|r| r.provider == LlmProviderId::Anthropic)
        );
        assert!(
            normalized
                .routes
                .iter()
                .any(|r| r.provider == LlmProviderId::Custom)
        );
    }

    #[test]
    fn a_saved_groq_route_with_the_retired_model_gets_the_replacement() {
        let mut saved = AppSettings::default();
        for route in &mut saved.routes {
            match route.provider {
                LlmProviderId::Groq => route.model = RETIRED_GROQ_MODEL.to_string(),
                LlmProviderId::Gemini => route.model = "gemini-3.8-flash".to_string(),
                _ => {}
            }
        }
        let normalized = normalize_loaded_settings(saved);
        let model_of = |provider: LlmProviderId| {
            normalized
                .routes
                .iter()
                .find(|r| r.provider == provider)
                .map(|r| r.model.clone())
        };
        assert_eq!(
            model_of(LlmProviderId::Groq).as_deref(),
            Some(DEFAULT_GROQ_MODEL)
        );
        // Other saved models stay as the user set them.
        assert_eq!(
            model_of(LlmProviderId::Gemini).as_deref(),
            Some("gemini-3.8-flash")
        );

        // A Groq model that the user picked is not changed.
        let mut own = AppSettings::default();
        for route in &mut own.routes {
            if route.provider == LlmProviderId::Groq {
                route.model = "qwen/qwen3.6-27b".to_string();
            }
        }
        let kept = normalize_loaded_settings(own);
        assert!(
            kept.routes
                .iter()
                .any(|r| r.provider == LlmProviderId::Groq && r.model == "qwen/qwen3.6-27b")
        );
    }
}
