use crate::platform::traits::StealthConfig;
use crate::stt::gemini_live::DEFAULT_GEMINI_LIVE_MODEL;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
use tracing::warn;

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResponseSpeedMode {
    Instant,
    #[default]
    Balanced,
    Deep,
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

fn default_true() -> bool {
    true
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
    /// Live API model for the Gemini Live voice engine.
    #[serde(default = "default_gemini_live_model")]
    pub gemini_live_model: String,
    pub whisper_language: String,
    pub vad_silence_ms: u32,
    /// Transcribe speech while it is spoken, for live captions. Off: each utterance is
    /// transcribed once, when it ends, which costs the speech engine (and GPU) far less.
    #[serde(default = "default_true")]
    pub live_captions: bool,
    /// Automatically answer qualifying interviewer questions detected during live listening.
    #[serde(default = "default_true")]
    pub live_auto_answer: bool,
    /// Format auto-answers as concise speakable teleprompter hooks + short bullets.
    #[serde(default = "default_true")]
    pub live_teleprompter_style: bool,
    /// Controls reasoning budget vs Time-To-First-Token across all AI providers and live EOT.
    #[serde(default)]
    pub response_speed: ResponseSpeedMode,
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
            || self.gemini_live_model != other.gemini_live_model
            || self.whisper_language != other.whisper_language
            || self.audio_source_mode != other.audio_source_mode
            || self.vad_silence_ms != other.vad_silence_ms
            || self.live_captions != other.live_captions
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
            gemini_live_model: default_gemini_live_model(),
            whisper_language: "en".to_string(),
            vad_silence_ms: 1200,
            live_captions: true,
            live_auto_answer: true,
            live_teleprompter_style: true,
            response_speed: ResponseSpeedMode::Balanced,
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
    normalize_loaded_settings(parse_saved_settings(&raw))
}

/// Reads the text of a saved settings file.
///
/// A saved value that this version cannot read, such as a model id that only a newer
/// version knows, gets its default. All other saved values stay, and a list such as
/// `routes` keeps each item that this version can read. So a hand edit, or a return to
/// an older version, does not reset every setting.
pub fn parse_saved_settings(raw: &str) -> AppSettings {
    if let Ok(settings) = serde_json::from_str::<AppSettings>(raw) {
        return settings;
    }
    let (Ok(Value::Object(saved)), Ok(Value::Object(mut merged))) = (
        serde_json::from_str::<Value>(raw),
        serde_json::to_value(AppSettings::default()),
    ) else {
        warn!("the settings file is not a JSON object; using the default settings");
        return AppSettings::default();
    };
    for (key, value) in saved {
        keep_readable_value(&mut merged, &key, value);
    }
    AppSettings::deserialize(&merged).unwrap_or_default()
}

fn settings_readable(fields: &Map<String, Value>) -> bool {
    AppSettings::deserialize(fields).is_ok()
}

/// Puts one saved value into `merged` if the settings can still be read. A list
/// keeps each item that can be read. Otherwise the default value stays.
fn keep_readable_value(merged: &mut Map<String, Value>, key: &str, value: Value) {
    let items = value.as_array().cloned();
    let default = merged.insert(key.to_owned(), value);
    if settings_readable(merged) {
        return;
    }
    if let Some(items) = items {
        merged.insert(key.to_owned(), Value::Array(Vec::new()));
        if settings_readable(merged) {
            let mut kept = Vec::new();
            for item in items {
                kept.push(item);
                merged.insert(key.to_owned(), Value::Array(kept.clone()));
                if !settings_readable(merged) {
                    kept.pop();
                }
            }
            merged.insert(key.to_owned(), Value::Array(kept));
            warn!(setting = %key, "dropped saved items that this version cannot read");
            return;
        }
    }
    match default {
        Some(default) => merged.insert(key.to_owned(), default),
        None => merged.remove(key),
    };
    warn!(setting = %key, "this version cannot read a saved setting; using its default");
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
        let voice_changes: [fn(&mut AppSettings); 7] = [
            |s| s.stt_engine = SttEngineMode::GroqWhisper,
            |s| s.whisper_model = WhisperModelId::BaseEnQ5,
            |s| s.gemini_live_model = "gemini-transcribe-live-1".to_string(),
            |s| s.whisper_language = "hi".to_string(),
            |s| s.audio_source_mode = AudioSourceMode::Mic,
            |s| s.vad_silence_ms = 900,
            |s| s.live_captions = false,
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
        other.live_auto_answer = !base.live_auto_answer;
        other.live_teleprompter_style = false;
        other.response_speed = ResponseSpeedMode::Deep;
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

    /// A saved settings file with a few values that differ from the defaults, changed by `edit`.
    fn saved_settings_json(edit: impl FnOnce(&mut Value)) -> String {
        let mut saved = AppSettings {
            coding_language: "rust".to_string(),
            vad_silence_ms: 2400,
            ..Default::default()
        };
        for route in &mut saved.routes {
            match route.provider {
                LlmProviderId::Gemini => route.model = "gemini-3.8-flash".to_string(),
                LlmProviderId::Custom => route.model = "my-model".to_string(),
                _ => {}
            }
        }
        let mut json = serde_json::to_value(saved).expect("serialize settings");
        edit(&mut json);
        json.to_string()
    }

    fn model_of(settings: &AppSettings, provider: LlmProviderId) -> Option<&str> {
        settings
            .routes
            .iter()
            .find(|r| r.provider == provider)
            .map(|r| r.model.as_str())
    }

    fn assert_saved_values_kept(loaded: &AppSettings) {
        assert_eq!(loaded.coding_language, "rust");
        assert_eq!(loaded.vad_silence_ms, 2400);
        assert_eq!(
            model_of(loaded, LlmProviderId::Gemini),
            Some("gemini-3.8-flash")
        );
        assert_eq!(model_of(loaded, LlmProviderId::Custom), Some("my-model"));
    }

    #[test]
    fn a_readable_settings_file_loads_as_saved() {
        assert_saved_values_kept(&parse_saved_settings(&saved_settings_json(|_| {})));
    }

    #[test]
    fn a_value_this_version_cannot_read_gets_its_default_and_the_rest_stays() {
        let raw = saved_settings_json(|json| {
            json["whisperModel"] = "a-model-from-a-newer-version".into();
            json["typerWpm"] = "fast".into();
        });
        let loaded = parse_saved_settings(&raw);
        let defaults = AppSettings::default();
        assert_eq!(loaded.whisper_model, defaults.whisper_model);
        assert_eq!(loaded.typer_wpm, defaults.typer_wpm);
        assert_saved_values_kept(&loaded);
    }

    #[test]
    fn a_route_this_version_cannot_read_is_dropped_and_the_other_routes_stay() {
        let raw = saved_settings_json(|json| {
            let routes = json["routes"].as_array_mut().expect("routes");
            routes.insert(
                1,
                serde_json::json!({
                    "provider": "a-provider-from-a-newer-version",
                    "model": "m",
                    "baseUrl": null,
                    "enabled": true
                }),
            );
        });
        let loaded = normalize_loaded_settings(parse_saved_settings(&raw));
        assert_eq!(loaded.routes.len(), AppSettings::default().routes.len());
        assert_saved_values_kept(&loaded);
    }

    #[test]
    fn a_missing_setting_gets_its_default_and_the_rest_stays() {
        let raw = saved_settings_json(|json| {
            json.as_object_mut()
                .expect("settings object")
                .remove("windowGapPx");
        });
        let loaded = parse_saved_settings(&raw);
        assert_eq!(loaded.window_gap_px, AppSettings::default().window_gap_px);
        assert_saved_values_kept(&loaded);
    }

    #[test]
    fn text_that_is_not_a_settings_object_gives_the_defaults() {
        for raw in ["", "not json", "[]", "{\"codingLanguage\":"] {
            let loaded = parse_saved_settings(raw);
            assert_eq!(loaded.coding_language, "cpp", "{raw:?}");
        }
    }

    #[test]
    fn settings_saved_before_live_captions_keep_them_on() {
        let mut value = serde_json::to_value(AppSettings {
            live_captions: false,
            ..Default::default()
        })
        .expect("serialize settings");
        value.as_object_mut().unwrap().remove("liveCaptions");

        let parsed: AppSettings = serde_json::from_value(value).expect("deserialize old settings");
        assert!(parsed.live_captions);
    }

    #[test]
    fn gemini_live_loads_and_a_file_without_its_model_gets_the_default_model() {
        let raw = saved_settings_json(|json| {
            json["sttEngine"] = "gemini_live".into();
            json.as_object_mut()
                .expect("settings object")
                .remove("geminiLiveModel");
        });
        let loaded = parse_saved_settings(&raw);
        assert_eq!(loaded.stt_engine, SttEngineMode::GeminiLive);
        assert_eq!(loaded.gemini_live_model, DEFAULT_GEMINI_LIVE_MODEL);
        assert_saved_values_kept(&loaded);
    }

    #[test]
    fn default_settings_enable_auto_balanced_1200ms_and_keep_tap_disabled() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.response_speed, ResponseSpeedMode::Balanced);
        assert_eq!(defaults.vad_silence_ms, 1200);
        assert!(defaults.live_auto_answer);
        assert!(!defaults.typer_tap_enabled);

        let mut legacy = serde_json::to_value(&defaults).expect("serialize settings");
        legacy.as_object_mut().unwrap().remove("liveAutoAnswer");
        let parsed_legacy: AppSettings =
            serde_json::from_value(legacy).expect("deserialize legacy");
        assert!(parsed_legacy.live_auto_answer);

        let mut opted_out = serde_json::to_value(&defaults).expect("serialize settings");
        opted_out["liveAutoAnswer"] = serde_json::json!(false);
        let parsed_opt_out: AppSettings =
            serde_json::from_value(opted_out).expect("deserialize opted out");
        assert!(!parsed_opt_out.live_auto_answer);
    }
}
