use crate::platform::traits::StealthConfig;
use crate::stt::gemini_live::DEFAULT_GEMINI_LIVE_MODEL;
use serde::{Deserialize, Serialize};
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
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum WhisperModelId {
    #[serde(rename = "base.en.q5_1")]
    BaseEnQ5,
    #[serde(rename = "small.q5_0")]
    SmallQ5,
    #[serde(rename = "large-v3-turbo-q5_0")]
    LargeV3TurboQ5,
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
    pub whisper_model: WhisperModelId,
    pub whisper_language: String,
    pub vad_silence_ms: u32,
    /// Live API model for the Gemini Live voice engine.
    #[serde(default = "default_gemini_live_model")]
    pub gemini_live_model: String,
    /// Send each finished speaker (interviewer) turn to the AI without a click.
    #[serde(default)]
    pub voice_auto_answer: bool,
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
