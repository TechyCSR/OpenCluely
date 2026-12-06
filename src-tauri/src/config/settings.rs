use crate::platform::traits::StealthConfig;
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
                    model: "llama-3.3-70b-versatile".to_string(),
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

/// Ensures missing default provider presets are present and never boots locked in click-through mode.
pub fn normalize_loaded_settings(mut settings: AppSettings) -> AppSettings {
    settings.stealth.click_through = false;
    settings.typer_delay_secs = settings.typer_delay_secs.min(15);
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
        let voice_changes: [fn(&mut AppSettings); 5] = [
            |s| s.stt_engine = SttEngineMode::GroqWhisper,
            |s| s.whisper_model = WhisperModelId::BaseEnQ5,
            |s| s.whisper_language = "hi".to_string(),
            |s| s.audio_source_mode = AudioSourceMode::Mic,
            |s| s.vad_silence_ms = 900,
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
}
