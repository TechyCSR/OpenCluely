pub mod ai;
pub mod config;
pub mod documents;
pub mod logger;
pub mod pipeline;
pub mod platform;
pub mod skills;
pub mod stt;
pub mod updater;
pub mod window_coordinator;

use ai::providers::verify_provider_api_key;
use ai::router::{StreamDelta, ai_routes_readiness_error, run_with_failover_cancelable};
use config::chats::{
    ChatSession, ChatStore, StoredAnswerEntry, load_chats, now_ms, replay_prompt_text, save_chats,
};
use config::secrets;
use config::settings::{
    AppSettings, LlmProviderId, ResponseSpeedMode, WhisperModelId, load_settings, save_settings,
};
use documents::ParsedDocument;
use logger::LogEntry;
use pipeline::live_dialogue::DialogueTurn;
use pipeline::{CaptureSummary, PipelineRuntime, PromptRunInput, read_dropped_text_file};
use platform::traits::{CaptureRect, KeyTyper, StealthConfig, StealthStatus, TyperOptions};
use serde::Serialize;
use skills::loader::save_custom_skill;
use skills::profile::{CandidateProfile, load_profile, save_profile};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use stt::vad::SILERO_VAD_MODEL_URL;
use stt::whisper::{
    DownloadControl, ModelDownloadProgress, WhisperModelSpec, download_file_atomic,
};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tracing::{error, info, warn};
use tracing_subscriber::prelude::*;
use updater::{AppUpdateState, UpdaterRuntime};
use window_coordinator::{HudVisibilitySnapshot, WindowCoordinator, stealth_hw_changed};

#[cfg(target_os = "macos")]
use platform::macos::permissions::{self as macos_permissions, MacosPermissions};
#[cfg(target_os = "macos")]
use platform::macos::typer::MacosKeyTyper as PlatformKeyTyper;
#[cfg(target_os = "windows")]
use platform::windows::typer::WindowsKeyTyper as PlatformKeyTyper;

#[cfg(not(target_os = "macos"))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacosPermissions {
    pub screen_recording: bool,
    pub accessibility: bool,
    pub microphone: String,
}

pub struct AppState {
    pub settings: Mutex<AppSettings>,
    pub profile: Mutex<CandidateProfile>,
    pub chats: Mutex<ChatStore>,
    pub github_stats_cache: Mutex<Option<(std::time::Instant, GitHubRepoStats)>>,
    pub coordinator: WindowCoordinator,
    pub pipeline: Arc<PipelineRuntime>,
    pub download_control: DownloadControl,
    pub active_download: AtomicBool,
    pub panic_generation: AtomicU64,
    pub updater: UpdaterRuntime,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub typer: PlatformKeyTyper,
}

struct ActiveFlagGuard<'a>(&'a AtomicBool);

impl Drop for ActiveFlagGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepoStats {
    pub stars: u64,
    pub downloads: u64,
    pub forks: u64,
    pub repo_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrapPayload {
    pub os: &'static str,
    pub settings: AppSettings,
    pub stealth: StealthStatus,
    pub visibility: HudVisibilitySnapshot,
    pub api_keys_configured: HashMap<String, bool>,
    pub chats: Vec<ChatSession>,
    pub active_chat_id: String,
}

/// Whether the overlay's `WS_EX_LAYERED` bit is stripped for this config. `compute_ex_style_bits`
/// (platform::windows::stealth) sets that bit only while `click_through` is on, regardless of
/// `opaque_mode` - `click_through` and `opaque_mode` can both be on at once (see its own test
/// `click_through_enables_transparent_layered_and_focus_unlock_drops_noactivate`). Before, the
/// bootstrap payload folded `opaque_mode` into this flag too, so that combination was reported
/// as "layered stripped" here while the real applied style, and `update_settings`'s own
/// no-hardware-change branch, both agreed `WS_EX_LAYERED` was still set.
fn layered_stripped_for(cfg: &StealthConfig) -> bool {
    !cfg.click_through
}

fn key_presence_map() -> HashMap<String, bool> {
    let mut map = HashMap::new();
    for provider in [
        "gemini",
        "groq",
        "openrouter",
        "openai",
        "anthropic",
        "custom",
        "deepgram",
        "azure_speech",
        "azure_region",
    ] {
        map.insert(
            provider.to_string(),
            secrets::load_api_key(provider).is_some(),
        );
    }
    map
}

fn build_bootstrap_payload(state: &AppState) -> AppBootstrapPayload {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let mut stealth = platform::current_stealth_status();
    stealth.non_activating = settings.stealth.non_activating;
    stealth.capture_excluded = settings.stealth.exclude_from_capture;
    stealth.layered_stripped = layered_stripped_for(&settings.stealth);
    let (chats, active_chat_id) = state
        .chats
        .lock()
        .map(|c| (c.sessions.clone(), c.active_session_id.clone()))
        .unwrap_or_else(|_| {
            let def = ChatStore::default();
            (def.sessions, def.active_session_id)
        });
    AppBootstrapPayload {
        os: std::env::consts::OS,
        settings,
        stealth,
        visibility: state.coordinator.snapshot(),
        api_keys_configured: key_presence_map(),
        chats,
        active_chat_id,
    }
}

#[tauri::command]
fn get_app_state(_app: AppHandle, state: State<AppState>) -> AppBootstrapPayload {
    build_bootstrap_payload(&state)
}

const GITHUB_STATS_TTL: std::time::Duration = std::time::Duration::from_secs(300);
const GITHUB_REPO_API: &str = "https://api.github.com/repos/TechyCSR/OpenCluely";
const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/TechyCSR/OpenCluely/releases?per_page=100";

#[tauri::command]
async fn get_github_repo_stats(state: State<'_, AppState>) -> Result<GitHubRepoStats, String> {
    if let Ok(cache) = state.github_stats_cache.lock()
        && let Some((fetched_at, ref cached)) = *cache
        && fetched_at.elapsed() < GITHUB_STATS_TTL
    {
        return Ok(cached.clone());
    }

    let client = state.pipeline.http_client.clone();
    let repo_req = client
        .get(GITHUB_REPO_API)
        .header("User-Agent", "OpenCluely-App")
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(6))
        .send();
    let releases_req = client
        .get(GITHUB_RELEASES_API)
        .header("User-Agent", "OpenCluely-App")
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(6))
        .send();

    let (repo_res, releases_res) = tokio::join!(repo_req, releases_req);
    let repo_resp = repo_res.map_err(|e| format!("GitHub repo request failed: {e}"))?;
    if !repo_resp.status().is_success() {
        return Err(format!("GitHub repo HTTP {}", repo_resp.status()));
    }
    let repo_json: serde_json::Value = repo_resp
        .json()
        .await
        .map_err(|e| format!("GitHub repo JSON error: {e}"))?;

    let stars = repo_json["stargazers_count"].as_u64().unwrap_or(0);
    let forks = repo_json["forks_count"].as_u64().unwrap_or(0);

    let mut downloads = 0u64;
    if let Ok(rel_resp) = releases_res
        && rel_resp.status().is_success()
        && let Ok(rel_json) = rel_resp.json::<serde_json::Value>().await
        && let Some(arr) = rel_json.as_array()
    {
        for rel in arr {
            if let Some(assets) = rel["assets"].as_array() {
                for asset in assets {
                    downloads =
                        downloads.saturating_add(asset["download_count"].as_u64().unwrap_or(0));
                }
            }
        }
    }

    let stats = GitHubRepoStats {
        stars,
        downloads,
        forks,
        repo_url: "https://github.com/TechyCSR/OpenCluely".to_string(),
    };
    if let Ok(mut cache) = state.github_stats_cache.lock() {
        *cache = Some((std::time::Instant::now(), stats.clone()));
    }
    Ok(stats)
}

#[tauri::command]
fn reset_settings_to_defaults(
    app: AppHandle,
    state: State<AppState>,
) -> Result<AppBootstrapPayload, String> {
    let next = AppSettings {
        onboarding_completed: true,
        ..Default::default()
    };
    save_settings(&app, &next)?;
    state.pipeline.sync_live_flags(&next);
    {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        *guard = next.clone();
    }
    state.pipeline.clear_dialogue();
    state.pipeline.cancel_active_auto_answer();
    let _ = app.emit("hud:dialogue-updated", Vec::<DialogueTurn>::new());
    let _ = state
        .coordinator
        .apply_stealth_to_all(&app, &next.stealth)?;
    let _ = app.emit("hud:settings-updated", &next);
    restart_listener_with(&app, &state, &next);
    info!("all settings restored to defaults");
    Ok(build_bootstrap_payload(&state))
}

#[tauri::command]
fn restart_onboarding(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let next = {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        guard.onboarding_completed = false;
        guard.clone()
    };
    save_settings(&app, &next)?;
    let _ = app.emit("hud:settings-updated", &next);
    let _ = state
        .coordinator
        .set_window_visible(&app, "settings", false, false, &next.stealth);
    if let Some(onboarding) = app.get_webview_window("onboarding") {
        let _ = onboarding.center();
    }
    state
        .coordinator
        .set_window_visible(&app, "onboarding", true, true, &next.stealth)?;
    let _ = app.emit_to("onboarding", "hud:onboarding-reset", ());
    info!("onboarding wizard restarted from preferences");
    Ok(())
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<AppState>,
    next: AppSettings,
) -> Result<StealthStatus, String> {
    save_settings(&app, &next)?;
    state.pipeline.sync_live_flags(&next);
    if !next.live_auto_answer {
        state.pipeline.cancel_active_auto_answer();
    }
    let prev = {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        std::mem::replace(&mut *guard, next.clone())
    };
    let stealth = if stealth_hw_changed(&prev.stealth, &next.stealth) {
        state
            .coordinator
            .apply_stealth_to_all(&app, &next.stealth)?
    } else {
        let mut status = platform::current_stealth_status();
        status.non_activating = next.stealth.non_activating;
        status.capture_excluded = next.stealth.exclude_from_capture;
        status.layered_stripped = layered_stripped_for(&next.stealth);
        status
    };
    let _ = app.emit("hud:settings-updated", &next);
    if prev.listener_settings_differ(&next) {
        restart_listener_with(&app, &state, &next);
    }
    Ok(stealth)
}

/// A running listener reads its voice settings once at start, so a change made in any window
/// (engine, model, language, audio source, pause time, live captions) restarts it with the new
/// settings.
fn restart_listener_with(app: &AppHandle, state: &AppState, next: &AppSettings) {
    if !state.pipeline.is_listening() {
        return;
    }
    // start_listening stops the old listener first (its trailing speech still drains).
    match state.pipeline.start_listening(app.clone(), next.clone()) {
        Ok(()) => info!("live audio listening restarted with new voice settings"),
        Err(err) => {
            warn!(error = %err, "voice listener restart failed");
            let _ = state.pipeline.stop_listening();
            let _ = app.emit("hud:audio-error", &err);
            let _ = app.emit("hud:listening-changed", false);
        }
    }
}

#[tauri::command]
fn set_provider_api_key(
    app: AppHandle,
    provider: String,
    api_key: String,
) -> Result<HashMap<String, bool>, String> {
    secrets::store_api_key(&provider, &api_key)?;
    let status = key_presence_map();
    let _ = app.emit("hud:keys-updated", &status);
    Ok(status)
}

#[tauri::command]
fn toggle_hud_visibility(
    app: AppHandle,
    state: State<AppState>,
) -> Result<HudVisibilitySnapshot, String> {
    let stealth = state
        .settings
        .lock()
        .map(|s| s.stealth.clone())
        .unwrap_or_default();
    state.coordinator.toggle_all_visibility(&app, &stealth)
}

/// Panic turns Auto-Watch off, so the next tick does not capture the screen and show the deck.
fn stop_auto_watch(app: &AppHandle, state: &AppState) {
    let updated = match state.settings.lock() {
        Ok(mut settings) if settings.live_watch_enabled => {
            settings.live_watch_enabled = false;
            settings.clone()
        }
        _ => return,
    };
    let _ = save_settings(app, &updated);
    let _ = app.emit("hud:settings-updated", &updated);
}

fn execute_panic_wipe(app: &AppHandle, state: &AppState) -> Result<HudVisibilitySnapshot, String> {
    state.panic_generation.fetch_add(1, Ordering::SeqCst);
    // Drop queued audio instead of the graceful drain, which can send speech to a cloud STT.
    let _ = state.pipeline.abort_listening();
    stop_auto_watch(app, state);
    state.pipeline.clear_history();
    let _ = app.emit("hud:dialogue-updated", Vec::<DialogueTurn>::new());
    if let Ok(mut chats) = state.chats.lock() {
        chats.reset_all_sessions();
        let _ = save_chats(app, &chats);
        let _ = app.emit("hud:chats-updated", &*chats);
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    state.typer.cancel();
    // Panic also stops an update: a finished install would restart the app and show it again.
    let _ = state.updater.cancel_download(app);
    let result = state.coordinator.panic_wipe(app);
    let whisper = Arc::clone(&state.pipeline.whisper);
    tauri::async_runtime::spawn_blocking(move || whisper.unload());
    result
}

#[tauri::command]
fn panic_wipe_hud(app: AppHandle, state: State<AppState>) -> Result<HudVisibilitySnapshot, String> {
    execute_panic_wipe(&app, &state)
}

#[tauri::command]
fn toggle_click_through(app: AppHandle, state: State<AppState>) -> Result<StealthStatus, String> {
    let updated = {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        guard.stealth.click_through = !guard.stealth.click_through;
        guard.clone()
    };
    save_settings(&app, &updated)?;
    let status = state
        .coordinator
        .apply_stealth_to_all(&app, &updated.stealth)?;
    let _ = app.emit("hud:settings-updated", &updated);
    Ok(status)
}

#[tauri::command]
fn set_pill_popover(app: AppHandle, state: State<AppState>, expanded: bool) -> Result<(), String> {
    state.coordinator.set_pill_popover(&app, expanded)
}

#[tauri::command]
fn set_pill_banner(app: AppHandle, state: State<AppState>, open: bool) -> Result<(), String> {
    state.coordinator.set_pill_banner(&app, open)
}

#[tauri::command]
fn open_answer_deck(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let gap = state.settings.lock().map(|s| s.window_gap_px).unwrap_or(10);
    state.coordinator.open_answer_deck(&app, gap)
}

#[tauri::command]
fn close_answer_deck(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    state.coordinator.close_answer_deck(&app)
}

#[tauri::command]
fn open_snipper(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    state.coordinator.open_snipper(&app, &settings.stealth)
}

#[tauri::command]
fn close_snipper(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let stealth = state
        .settings
        .lock()
        .map(|s| s.stealth.clone())
        .unwrap_or_default();
    state.coordinator.close_snipper(&app, &stealth)
}

static SETTINGS_HOTKEY_REGISTERED: AtomicBool = AtomicBool::new(false);

fn toggle_settings_surface(
    app: &AppHandle,
    state: &AppState,
    open: Option<bool>,
) -> Result<(), String> {
    let tracked_open = state.coordinator.snapshot().settings_open;
    let actually_visible = state
        .coordinator
        .is_window_actually_visible(app, "settings");
    let is_focused = app
        .get_webview_window("settings")
        .and_then(|w| w.is_focused().ok())
        .unwrap_or(false);
    // Only close on toggle when Settings is genuinely open, OS-visible, and focused.
    let currently_active = tracked_open && actually_visible && is_focused;
    let next_open = open.unwrap_or(!currently_active);
    let stealth = state
        .settings
        .lock()
        .map(|s| s.stealth.clone())
        .unwrap_or_default();
    state
        .coordinator
        .set_window_visible(app, "settings", next_open, next_open, &stealth)
}

#[tauri::command]
fn toggle_settings_window(
    app: AppHandle,
    state: State<AppState>,
    open: Option<bool>,
    tab: Option<String>,
) -> Result<(), String> {
    if let Some(target_tab) = tab.filter(|t| !t.trim().is_empty()) {
        let _ = app.emit_to("settings", "hud:settings-tab", target_tab);
    }
    toggle_settings_surface(&app, &state, open)
}

#[tauri::command]
fn is_settings_shortcut_registered() -> bool {
    SETTINGS_HOTKEY_REGISTERED.load(Ordering::Acquire)
}

#[tauri::command]
fn set_input_focus_unlock(
    app: AppHandle,
    state: State<AppState>,
    window_label: String,
    unlocked: bool,
) -> Result<StealthStatus, String> {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    state
        .coordinator
        .set_input_focus_unlock(&app, &window_label, &settings, unlocked)
}

#[tauri::command]
fn begin_window_drag(window: WebviewWindow, state: State<AppState>) -> Result<(), String> {
    state.coordinator.begin_window_drag(&window)
}

#[tauri::command]
fn complete_onboarding(
    app: AppHandle,
    state: State<AppState>,
    next: AppSettings,
) -> Result<(), String> {
    let mut final_settings = next;
    final_settings.onboarding_completed = true;
    save_settings(&app, &final_settings)?;
    state.pipeline.sync_live_flags(&final_settings);
    if let Ok(mut guard) = state.settings.lock() {
        *guard = final_settings.clone();
    }
    state.coordinator.set_window_visible(
        &app,
        "onboarding",
        false,
        false,
        &final_settings.stealth,
    )?;
    let _ = state
        .coordinator
        .apply_stealth_to_all(&app, &final_settings.stealth);
    let _ = app.emit("hud:settings-updated", &final_settings);
    Ok(())
}

#[tauri::command]
fn start_listening(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    state
        .pipeline
        .start_listening(app.clone(), settings.clone())?;
    if let Err(err) = state
        .coordinator
        .open_answer_deck(&app, settings.window_gap_px)
    {
        warn!(error = %err, "failed opening answer deck on voice capture start");
    }
    let _ = app.emit("hud:listening-changed", true);
    info!("live audio listening started");
    Ok(())
}

#[tauri::command]
fn stop_listening(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    state.pipeline.stop_listening()?;
    let _ = app.emit("hud:listening-changed", false);
    info!("live audio listening stopped");
    Ok(())
}

fn sync_active_chat_history(state: &AppState, store: &ChatStore) {
    state.pipeline.set_history(store.active_history_messages());
}

/// After the active chat changes, Auto-Watch may send the current screen to that chat once.
fn switch_active_chat_history(state: &AppState, store: &ChatStore) {
    sync_active_chat_history(state, store);
    state.pipeline.reset_watch_baseline();
}

#[tauri::command]
fn create_chat_session(app: AppHandle, state: State<AppState>) -> Result<ChatStore, String> {
    let snapshot = {
        let mut guard = state
            .chats
            .lock()
            .map_err(|_| "chats lock poisoned".to_string())?;
        guard.create_session();
        save_chats(&app, &guard)?;
        switch_active_chat_history(&state, &guard);
        guard.clone()
    };
    let _ = app.emit("hud:chats-updated", &snapshot);
    info!(session_id = %snapshot.active_session_id, "created new chat session");
    Ok(snapshot)
}

#[tauri::command]
fn select_chat_session(
    app: AppHandle,
    state: State<AppState>,
    session_id: String,
) -> Result<ChatStore, String> {
    let snapshot = {
        let mut guard = state
            .chats
            .lock()
            .map_err(|_| "chats lock poisoned".to_string())?;
        guard.select_session(&session_id)?;
        save_chats(&app, &guard)?;
        switch_active_chat_history(&state, &guard);
        guard.clone()
    };
    let _ = app.emit("hud:chats-updated", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn delete_chat_session(
    app: AppHandle,
    state: State<AppState>,
    session_id: String,
) -> Result<ChatStore, String> {
    let snapshot = {
        let mut guard = state
            .chats
            .lock()
            .map_err(|_| "chats lock poisoned".to_string())?;
        guard.delete_session(&session_id)?;
        save_chats(&app, &guard)?;
        switch_active_chat_history(&state, &guard);
        guard.clone()
    };
    let _ = app.emit("hud:chats-updated", &snapshot);
    info!(deleted = %session_id, active = %snapshot.active_session_id, "deleted chat session");
    Ok(snapshot)
}

#[tauri::command]
fn clear_session_history(app: AppHandle, state: State<AppState>) {
    // Starts a fresh active chat while keeping previous stored chats accessible via < >.
    if let Ok(mut guard) = state.chats.lock() {
        guard.create_session();
        let _ = save_chats(&app, &guard);
        switch_active_chat_history(&state, &guard);
        let _ = app.emit("hud:chats-updated", &*guard);
    } else {
        state.pipeline.clear_history();
        let _ = app.emit("hud:history-cleared", ());
    }
    info!("started new chat session");
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionDeltaEvent<'a> {
    session_id: &'a str,
    #[serde(flatten)]
    delta: &'a StreamDelta,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn begin_chat_stream_card(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
    request_id: &str,
    preview_prompt: &str,
    model_prompt: &str,
    source: &str,
    skill_id: &str,
    ocr_elapsed_ms: Option<u64>,
    open_if_visible: bool,
    window_gap_px: u32,
) -> Result<Vec<ai::providers::ChatMessage>, String> {
    let history_for_session = if let Ok(mut chats) = state.chats.lock() {
        let hist = chats.history_messages_for(session_id);
        chats.upsert_entry_init(
            session_id,
            StoredAnswerEntry {
                id: request_id.to_string(),
                prompt: preview_prompt.to_string(),
                model_prompt: model_prompt.to_string(),
                source: source.to_string(),
                skill_id: skill_id.to_string(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms,
                content: String::new(),
                streaming: true,
                superseded: false,
                error: None,
                created_at: now_ms(),
            },
        );
        let _ = app.emit("hud:chats-updated", &*chats);
        hist
    } else {
        state.pipeline.snapshot_history()
    };

    if open_if_visible {
        state
            .coordinator
            .open_answer_deck_if_visible(app, window_gap_px)?;
    } else {
        let _ = state.coordinator.open_answer_deck(app, window_gap_px);
    }

    let mut init_payload = serde_json::json!({
        "sessionId": session_id,
        "requestId": request_id,
        "prompt": preview_prompt,
        "source": source,
        "skillId": skill_id,
    });
    if let Some(ms) = ocr_elapsed_ms {
        init_payload["ocrElapsedMs"] = serde_json::json!(ms);
    }
    let _ = app.emit_to("answer", "hud:answer-init", init_payload);
    Ok(history_for_session)
}

pub(crate) fn emit_chat_stream_delta(app: &AppHandle, session_id: &str, delta: &StreamDelta) {
    let _ = app.emit_to(
        "answer",
        "hud:answer-delta",
        SessionDeltaEvent { session_id, delta },
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_chat_stream_card(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
    request_id: &str,
    provider: Option<String>,
    model: Option<String>,
    latency_ms: Option<u64>,
    content: Option<String>,
    error: Option<String>,
) {
    if let Ok(mut chats) = state.chats.lock() {
        chats.finalize_entry(
            session_id, request_id, provider, model, latency_ms, content, error,
        );
        let _ = save_chats(app, &chats);
        sync_active_chat_history(state, &chats);
        let _ = app.emit("hud:chats-updated", &*chats);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_superseded_chat_stream_card(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
    request_id: &str,
    provider: Option<String>,
    model: Option<String>,
    latency_ms: Option<u64>,
    content: Option<String>,
) {
    if let Ok(mut chats) = state.chats.lock() {
        chats.mark_superseded(session_id, request_id);
        chats.finalize_entry(
            session_id, request_id, provider, model, latency_ms, content, None,
        );
        let _ = save_chats(app, &chats);
        sync_active_chat_history(state, &chats);
        let _ = app.emit("hud:chats-updated", &*chats);
    }
}

fn emit_loading_answer_card(
    app: &AppHandle,
    state: &AppState,
    settings: &AppSettings,
    session_id: &str,
    request_id: &str,
    source: &str,
    preview_prompt: &str,
) {
    if let Ok(mut chats) = state.chats.lock() {
        chats.upsert_entry_init(
            session_id,
            StoredAnswerEntry {
                id: request_id.to_string(),
                prompt: preview_prompt.to_string(),
                model_prompt: String::new(),
                source: source.to_string(),
                skill_id: settings.active_skill.clone(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms: None,
                content: String::new(),
                streaming: true,
                superseded: false,
                error: None,
                created_at: now_ms(),
            },
        );
        let _ = app.emit("hud:chats-updated", &*chats);
    }
    let _ = state
        .coordinator
        .open_answer_deck(app, settings.window_gap_px);
    let payload = serde_json::json!({
        "sessionId": session_id,
        "requestId": request_id,
        "prompt": preview_prompt,
        "source": source,
        "skillId": settings.active_skill,
    });
    let _ = app.emit_to("answer", "hud:answer-init", payload);
}

fn emit_answer_error_delta(
    app: &AppHandle,
    state: &AppState,
    session_id: &str,
    request_id: &str,
    err: &str,
) {
    if let Ok(mut chats) = state.chats.lock() {
        chats.finalize_entry(
            session_id,
            request_id,
            None,
            None,
            None,
            None,
            Some(err.to_string()),
        );
        let _ = save_chats(app, &chats);
        let _ = app.emit("hud:chats-updated", &*chats);
    }
    let delta = StreamDelta {
        request_id: request_id.to_string(),
        kind: "error",
        provider: None,
        model: None,
        text: None,
        error: Some(err.to_string()),
        latency_ms: None,
    };
    let _ = app.emit_to(
        "answer",
        "hud:answer-delta",
        SessionDeltaEvent {
            session_id,
            delta: &delta,
        },
    );
}

struct StreamDispatchRequest {
    session_id: String,
    request_id: String,
    preview_prompt: String,
    prompt: String,
    source: String,
    ocr_elapsed_ms: Option<u64>,
    image_jpeg: Option<Vec<u8>>,
}

async fn dispatch_answer_prompt(
    app: &AppHandle,
    state: &State<'_, AppState>,
    req: StreamDispatchRequest,
) -> Result<(), String> {
    let start_panic_gen = state.panic_generation.load(Ordering::Acquire);
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let profile = state
        .profile
        .lock()
        .map_err(|_| "profile lock poisoned".to_string())?
        .clone();

    let history_for_session = begin_chat_stream_card(
        app,
        state,
        &req.session_id,
        &req.request_id,
        &req.preview_prompt,
        &replay_prompt_text(&req.prompt, req.image_jpeg.is_some()),
        &req.source,
        &settings.active_skill,
        req.ocr_elapsed_ms,
        true,
        settings.window_gap_px,
    )?;

    if state.panic_generation.load(Ordering::Acquire) != start_panic_gen {
        return Err("Cancelled by panic wipe".to_string());
    }

    let target_session_id = req.session_id.clone();
    let request_id_copy = req.request_id.clone();
    let mut last_provider: Option<String> = None;
    let mut last_model: Option<String> = None;
    let mut last_latency: Option<u64> = None;
    let mut last_error: Option<String> = None;
    let mut partial_answer = String::new();

    let stream_res = state
        .pipeline
        .run_prompt_with_stream(
            app,
            &settings,
            &profile,
            PromptRunInput {
                request_id: req.request_id,
                prompt: req.prompt,
                image_jpeg: req.image_jpeg,
                history_override: Some(history_for_session),
            },
            |delta| {
                if app
                    .state::<AppState>()
                    .panic_generation
                    .load(Ordering::Acquire)
                    != start_panic_gen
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
                if delta.kind == "chunk"
                    && let Some(text) = &delta.text
                {
                    partial_answer.push_str(text);
                }
                emit_chat_stream_delta(app, &target_session_id, &delta);
            },
        )
        .await;

    if state.panic_generation.load(Ordering::Acquire) != start_panic_gen {
        return Err("Cancelled by panic wipe".to_string());
    }

    let (final_content, final_error) = match &stream_res {
        Ok(answer) => (Some(answer.clone()), None),
        // Keep the text that already streamed; a stream cut mid-answer used to blank the entry.
        Err(err) => (
            (!partial_answer.is_empty()).then_some(partial_answer),
            last_error.or_else(|| Some(err.clone())),
        ),
    };

    finalize_chat_stream_card(
        app,
        state,
        &target_session_id,
        &request_id_copy,
        last_provider,
        last_model,
        last_latency,
        final_content,
        final_error,
    );

    stream_res.map(|_| ())
}

#[tauri::command]
async fn capture_and_solve(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    rect: Option<CaptureRect>,
    custom_prompt: Option<String>,
    skip_if_unchanged: bool,
) -> Result<CaptureSummary, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        if rect.is_some() {
            let _ = app.emit_to("pill", "hud:feature-error", &err);
        }
        return Err(err);
    }
    let (scale, origin_override) = if rect.is_some() {
        app.get_webview_window("snipper")
            .map(|w| {
                let s = w.scale_factor().unwrap_or(1.0);
                let pos = w.outer_position().ok().map(|p| (p.x, p.y));
                (s, pos)
            })
            .unwrap_or_else(|| {
                let s = app
                    .get_webview_window("pill")
                    .and_then(|w| w.scale_factor().ok())
                    .unwrap_or(1.0);
                (s, None)
            })
    } else {
        let s = app
            .get_webview_window("pill")
            .and_then(|w| w.scale_factor().ok())
            .unwrap_or(1.0);
        (s, None)
    };

    let panic_gen = state.panic_generation.load(Ordering::Acquire);
    let target_session_id = state
        .chats
        .lock()
        .map(|c| c.active_session_id.clone())
        .unwrap_or_default();

    let source_kind = if rect.is_some() { "snip" } else { "screen" };
    if !skip_if_unchanged {
        let initial_preview = if rect.is_some() {
            "Capturing selected region and analyzing..."
        } else {
            "Capturing screen and analyzing..."
        };
        emit_loading_answer_card(
            &app,
            &state,
            &settings,
            &target_session_id,
            &request_id,
            source_kind,
            initial_preview,
        );
    }

    let pipeline = Arc::clone(&state.pipeline);
    let settings_for_cap = settings.clone();
    let capture_res = tokio::task::spawn_blocking(move || {
        pipeline.capture_screen_for_solve(
            scale,
            rect,
            origin_override,
            &settings_for_cap,
            skip_if_unchanged,
        )
    })
    .await
    .map_err(|e| format!("capture worker panicked: {e}"))
    .and_then(|r| r);

    if state.panic_generation.load(Ordering::Acquire) != panic_gen {
        return Err("Cancelled by panic wipe".to_string());
    }

    let (summary, base_prompt, jpeg) = match capture_res {
        Ok(val) => val,
        Err(err) => {
            error!(source = source_kind, error = %err, "screen capture/OCR failed");
            if !skip_if_unchanged {
                emit_answer_error_delta(&app, &state, &target_session_id, &request_id, &err);
            }
            return Err(err);
        }
    };

    if summary.skipped_unchanged {
        return Ok(summary);
    }

    let final_prompt = match custom_prompt.filter(|p| !p.trim().is_empty()) {
        Some(custom) => format!("{custom}\n\n{base_prompt}"),
        None => base_prompt,
    };

    if let Err(err) = dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
            session_id: target_session_id,
            request_id: request_id.clone(),
            preview_prompt: summary.ocr_preview.clone(),
            prompt: final_prompt,
            source: source_kind.to_string(),
            ocr_elapsed_ms: summary.ocr_elapsed_ms,
            image_jpeg: jpeg,
        },
    )
    .await
    {
        error!(source = source_kind, error = %err, "AI solve dispatch failed");
        return Err(err);
    }

    Ok(summary)
}

#[tauri::command]
async fn ask_ai_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    prompt: String,
    source: Option<String>,
) -> Result<(), String> {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    let target_session_id = state
        .chats
        .lock()
        .map(|c| c.active_session_id.clone())
        .unwrap_or_default();
    dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
            session_id: target_session_id,
            request_id,
            preview_prompt: prompt.clone(),
            prompt,
            source: source.unwrap_or_else(|| "chat".to_string()),
            ocr_elapsed_ms: None,
            image_jpeg: None,
        },
    )
    .await
}

#[tauri::command]
async fn solve_dropped_file(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    path: String,
) -> Result<(), String> {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    let panic_gen = state.panic_generation.load(Ordering::Acquire);
    let target_session_id = state
        .chats
        .lock()
        .map(|c| c.active_session_id.clone())
        .unwrap_or_default();
    emit_loading_answer_card(
        &app,
        &state,
        &settings,
        &target_session_id,
        &request_id,
        "screen",
        "Reading dropped file...",
    );
    let pipeline = Arc::clone(&state.pipeline);
    let drop_path = PathBuf::from(path);
    let prepared = tokio::task::spawn_blocking(move || {
        pipeline.prepare_dropped_file_for_solve(&drop_path, &settings)
    })
    .await
    .map_err(|e| format!("drop worker panicked: {e}"))
    .and_then(|r| r);

    if state.panic_generation.load(Ordering::Acquire) != panic_gen {
        return Err("Cancelled by panic wipe".to_string());
    }

    let prepared = match prepared {
        Ok(p) => p,
        Err(err) => {
            error!(error = %err, "dropped file solve failed");
            emit_answer_error_delta(&app, &state, &target_session_id, &request_id, &err);
            return Err(err);
        }
    };

    dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
            session_id: target_session_id,
            request_id,
            preview_prompt: prepared.preview,
            prompt: prepared.prompt,
            source: "screen".to_string(),
            ocr_elapsed_ms: prepared.ocr_elapsed_ms,
            image_jpeg: prepared.image_jpeg,
        },
    )
    .await
}

#[tauri::command]
fn read_dropped_text(path: String) -> Result<String, String> {
    read_dropped_text_file(&PathBuf::from(path))
}

#[tauri::command]
fn parse_dropped_document(path: String) -> Result<ParsedDocument, String> {
    documents::parse_document_path(&PathBuf::from(path))
}

#[tauri::command]
fn parse_document_bytes(file_name: String, bytes: Vec<u8>) -> Result<ParsedDocument, String> {
    documents::parse_document_bytes(&file_name, &bytes)
}

#[tauri::command]
fn list_whisper_models(state: State<AppState>) -> Vec<WhisperModelSpec> {
    state.pipeline.whisper.list_models()
}

#[tauri::command]
async fn download_whisper_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: WhisperModelId,
    on_progress: Channel<ModelDownloadProgress>,
) -> Result<String, String> {
    if state
        .active_download
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("Another Whisper model download is already in progress.".to_string());
    }
    let _download_guard = ActiveFlagGuard(&state.active_download);

    let vad_dest = state.pipeline.models_dir.join("ggml-silero-v5.1.2.bin");
    if !vad_dest.is_file() {
        let _ = download_file_atomic(
            &state.pipeline.download_client,
            SILERO_VAD_MODEL_URL,
            &vad_dest,
            |_, _| {},
        )
        .await;
    }

    info!(?model_id, "starting whisper model download");
    let path = state
        .pipeline
        .whisper
        .download_model(
            &state.pipeline.download_client,
            model_id,
            &state.download_control,
            |prog| {
                let _ = on_progress.send(prog);
            },
        )
        .await?;
    info!(?model_id, path = %path.display(), "whisper model download complete");
    let _ = app.emit(
        "hud:whisper-models-updated",
        state.pipeline.whisper.list_models(),
    );
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
fn pause_whisper_download(state: State<AppState>) {
    state.download_control.pause();
    info!("whisper model download paused");
}

#[tauri::command]
fn resume_whisper_download(state: State<AppState>) {
    state.download_control.resume();
    info!("whisper model download resumed");
}

#[tauri::command]
fn cancel_whisper_download(state: State<AppState>) {
    state.download_control.cancel();
    info!("whisper model download cancelled");
}

/// Sends one short prompt through a route (Settings -> AI Models -> Test). A key typed in the
/// field is used before it is saved; otherwise the stored key.
#[tauri::command]
async fn test_ai_route(
    state: State<'_, AppState>,
    route: config::settings::ProviderRoute,
    api_key: Option<String>,
) -> Result<ai::route_test::RouteTestReport, String> {
    let key = api_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| secrets::load_api_key(ai::router::provider_name(route.provider)));
    ai::route_test::test_route(&state.pipeline.http_client, &route, key.as_deref()).await
}

#[tauri::command]
async fn verify_provider_key(
    state: State<'_, AppState>,
    provider: LlmProviderId,
    api_key: Option<String>,
    base_url: Option<String>,
) -> Result<String, String> {
    let provider_str = match provider {
        LlmProviderId::Gemini => "gemini",
        LlmProviderId::Groq => "groq",
        LlmProviderId::Openrouter => "openrouter",
        LlmProviderId::Openai => "openai",
        LlmProviderId::Anthropic => "anthropic",
        LlmProviderId::Ollama => "ollama",
        LlmProviderId::Custom => "custom",
    };
    let effective_key = api_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| secrets::load_api_key(provider_str))
        .unwrap_or_default();

    verify_provider_api_key(
        &state.pipeline.http_client,
        provider,
        base_url.as_deref(),
        &effective_key,
    )
    .await
}

#[tauri::command]
fn get_app_logs() -> Vec<LogEntry> {
    logger::list_entries()
}

#[tauri::command]
fn clear_app_logs() {
    logger::clear_entries();
}

#[tauri::command]
fn log_frontend_event(level: String, source: String, message: String) {
    logger::record(&level, &source, &message);
}

/// Accepts only valid `http(s)` URLs with a non-empty host and no control characters,
/// preventing local file, protocol, or shell-control injection.
fn checked_web_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("Only http/https URLs are permitted".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Only http/https URLs are permitted".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return Err("Only http/https URLs are permitted".to_string());
    }
    Ok(parsed.into())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let safe_url = checked_web_url(&url)?;
    #[cfg(target_os = "windows")]
    {
        // ShellExecuteW passes the URL directly to the default browser handler without invoking cmd.exe,
        // so `&`, `|`, and `^` in query strings cannot be interpreted as shell command separators.
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR, w};

        let link = HSTRING::from(safe_url.as_str());
        // SAFETY: `open` literal and `HSTRING` remain valid NUL-terminated UTF-16 strings across the call.
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &link,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result.0 as usize;
        if code <= 32 {
            return Err(format!(
                "failed opening browser (ShellExecute error {code})"
            ));
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("failed opening browser: {e}"))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("failed opening browser: {e}"))?;
    }
    Ok(())
}

/// Model ids that the provider lists, for the model picker of a route. A key typed in the
/// field is used before it is saved; otherwise the stored key.
#[tauri::command]
async fn list_provider_models(
    state: State<'_, AppState>,
    provider: LlmProviderId,
    api_key: Option<String>,
    base_url: Option<String>,
) -> Result<Vec<String>, String> {
    let key = api_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| secrets::load_api_key(ai::router::provider_name(provider)));
    ai::model_list::list_provider_models(
        &state.pipeline.http_client,
        provider,
        base_url.as_deref(),
        key.as_deref(),
    )
    .await
}

#[tauri::command]
async fn list_gemini_live_models(
    state: State<'_, AppState>,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let key = api_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| secrets::load_api_key("gemini"));
    ai::model_list::list_gemini_live_models(&state.pipeline.http_client, key.as_deref()).await
}

#[tauri::command]
fn set_live_auto_answer(
    app: AppHandle,
    state: State<AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let current = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();

    if enabled && let Some(err) = ai_routes_readiness_error(&current.routes) {
        return Err(err);
    }

    let updated = {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        guard.live_auto_answer = enabled;
        guard.clone()
    };
    save_settings(&app, &updated)?;
    state.pipeline.sync_live_flags(&updated);
    if !enabled {
        state.pipeline.cancel_active_auto_answer();
    }
    let _ = app.emit("hud:settings-updated", &updated);
    Ok(enabled)
}

#[tauri::command]
fn get_live_dialogue(state: State<AppState>) -> Vec<DialogueTurn> {
    state.pipeline.snapshot_dialogue()
}

#[tauri::command]
fn clear_live_dialogue(app: AppHandle, state: State<AppState>) {
    state.pipeline.clear_dialogue();
    state.pipeline.cancel_active_auto_answer();
    let _ = app.emit("hud:dialogue-updated", Vec::<DialogueTurn>::new());
}

#[tauri::command]
fn get_candidate_profile(state: State<AppState>) -> CandidateProfile {
    state.profile.lock().map(|p| p.clone()).unwrap_or_default()
}

#[tauri::command]
fn save_candidate_profile(
    app: AppHandle,
    state: State<AppState>,
    profile: CandidateProfile,
) -> Result<(), String> {
    save_profile(&app, &profile)?;
    if let Ok(mut guard) = state.profile.lock() {
        *guard = profile.clone();
    }
    let _ = app.emit("hud:profile-updated", &profile);
    Ok(())
}

#[tauri::command]
async fn distill_candidate_profile(
    state: State<'_, AppState>,
    profile: CandidateProfile,
) -> Result<String, String> {
    let raw_input = profile.to_distiller_input();
    if raw_input.trim().is_empty() {
        return Err(
            "Add your Target Role, Resume, Job Description, or attached documents before generating a context brief."
                .to_string(),
        );
    }
    let settings = state
        .settings
        .lock()
        .map_err(|_| "settings lock poisoned".to_string())?
        .clone();
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    let req = ai::providers::InferenceRequest {
        system_prompt: "You distill a candidate's resume, role, job description, and project documents into a dense, ultra-scannable factual brief for real-time interview answering.\n\
            Rules:\n\
            - Output concise Markdown bullets under clear headings: Role Fit, Key Projects & Metrics, Core Stack Matching JD, Behavioral Story Hooks.\n\
            - Keep exact project names, numbers, latency/scale figures, and ownership verbs.\n\
            - Stay under 450 words so every live answer keeps sub-second latency.\n\
            - Never invent companies, numbers, or technologies absent from the input."
            .to_string(),
        history: Vec::new(),
        user_prompt: format!("Distill this candidate profile into a compact factual brief:\n\n{raw_input}"),
        image_jpeg: None,
        speed_mode: ResponseSpeedMode::Instant,
    };
    let req_id = format!("distill-{}", now_ms());
    let mut distilled = String::new();
    let mut stream_err = None;
    run_with_failover_cancelable(
        &state.pipeline.stream_client,
        &settings.routes,
        &req_id,
        &req,
        None,
        |delta| match delta.kind {
            "chunk" => {
                if let Some(text) = delta.text {
                    distilled.push_str(&text);
                }
            }
            "error" => {
                if let Some(err) = delta.error {
                    stream_err = Some(err);
                }
            }
            _ => {}
        },
    )
    .await?;
    if let Some(err) = stream_err
        && distilled.trim().is_empty()
    {
        return Err(err);
    }
    let clean = distilled.trim().to_string();
    if clean.is_empty() {
        return Err("AI returned an empty context brief".to_string());
    }
    Ok(clean)
}

#[tauri::command]
fn save_skill_prompt(app: AppHandle, skill_id: String, markdown: String) -> Result<String, String> {
    let path = save_custom_skill(&app, &skill_id, &markdown)?;
    Ok(path.to_string_lossy().into_owned())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TyperStateEvent {
    state: &'static str,
    typed_chars: usize,
    total_chars: usize,
    remaining_secs: Option<u8>,
}

#[tauri::command]
async fn auto_type_text(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), String> {
    let (wpm, trim_indent, delay_secs) = state
        .settings
        .lock()
        .map(|s| (s.typer_wpm, s.typer_trim_indent, s.typer_delay_secs.min(15)))
        .unwrap_or((88, true, 5));

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        use platform::typer_common::build_typer_steps;

        let total_chars = build_typer_steps(&text).len();
        if total_chars == 0 {
            return Err("Code snippet is empty: nothing to auto-type.".to_string());
        }
        if state.typer.is_active() {
            return Err("Auto-typer is already active.".to_string());
        }

        let typer = state.typer.clone();
        let app_handle = app.clone();
        let text_for_fallback = text.clone();
        let expected_gen = typer.reset();

        if delay_secs > 0 {
            let mut aborted = false;
            for rem in (1..=delay_secs).rev() {
                let _ = app.emit(
                    "hud:typer-state",
                    TyperStateEvent {
                        state: "countdown",
                        typed_chars: 0,
                        total_chars,
                        remaining_secs: Some(rem),
                    },
                );
                // Check Esc every 10 ms, so a short tap during the countdown is not missed.
                for _ in 0..100 {
                    if typer.current_generation() != expected_gen || typer.is_aborted() {
                        aborted = true;
                        break;
                    }
                    if typer.should_skip_countdown() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                if aborted || typer.should_skip_countdown() {
                    break;
                }
            }
            if aborted || typer.current_generation() != expected_gen || typer.is_aborted() {
                typer.finish_if_gen(expected_gen);
                if typer.current_generation() == expected_gen {
                    let _ = app.emit(
                        "hud:typer-state",
                        TyperStateEvent {
                            state: "cancelled",
                            typed_chars: 0,
                            total_chars,
                            remaining_secs: None,
                        },
                    );
                }
                return Err("Auto-typing stopped".to_string());
            }
        }

        let res = tokio::task::spawn_blocking(move || {
            let mut last_state = "";
            let mut last_emit_chars = 0usize;
            typer.type_armed_with_gen(
                &text,
                &TyperOptions {
                    wpm,
                    trim_auto_indent: trim_indent,
                },
                expected_gen,
                |state_str, typed_chars, total_chars| {
                    // Emit on every state transition and periodically during typing to keep UI snappy.
                    if state_str != last_state
                        || typed_chars == total_chars
                        || typed_chars.saturating_sub(last_emit_chars) >= 8
                    {
                        last_state = state_str;
                        last_emit_chars = typed_chars;
                        let _ = app_handle.emit(
                            "hud:typer-state",
                            TyperStateEvent {
                                state: state_str,
                                typed_chars,
                                total_chars,
                                remaining_secs: None,
                            },
                        );
                    }
                },
            )
        })
        .await
        .map_err(|e| format!("typer task error: {e}"))?;

        if let Err(err) = res {
            return handle_typer_result(&app, err, &text_for_fallback);
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (app, text, wpm, trim_indent, delay_secs);
        Err("Auto-typer implemented for Windows and macOS".to_string())
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn handle_typer_result(app: &AppHandle, err: String, fallback_text: &str) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    if err.contains("Administrator") {
        let _ = app.clipboard().write_text(fallback_text);
        return Err(
            "Target window is running as Administrator (Windows UIPI blocks typing from standard apps). Snippet copied to clipboard: press Ctrl+V to paste, or run OpenCluely V2 as Administrator."
                .to_string(),
        );
    }
    if err.contains("Accessibility") {
        let _ = app.clipboard().write_text(fallback_text);
        return Err(
            "Accessibility permission required for Auto-Type on macOS. Snippet copied to clipboard: press Cmd+V to paste, or enable OpenCluely in System Settings > Privacy & Security > Accessibility."
                .to_string(),
        );
    }
    Err(err)
}

#[tauri::command]
async fn start_tap_type(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), String> {
    let trim_indent = state
        .settings
        .lock()
        .map(|s| s.typer_trim_indent)
        .unwrap_or(true);

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        use platform::typer_common::build_typer_steps;
        if build_typer_steps(&text).is_empty() {
            return Err("Code snippet is empty: nothing to tap-type.".to_string());
        }
        if state.typer.is_active() {
            state.typer.cancel();
        }
        let typer = state.typer.clone();
        let app_handle = app.clone();
        let text_for_fallback = text.clone();
        let res = tokio::task::spawn_blocking(move || {
            typer.run_tap_session(&text, trim_indent, |state_str, typed_chars, total_chars| {
                let _ = app_handle.emit(
                    "hud:typer-state",
                    TyperStateEvent {
                        state: state_str,
                        typed_chars,
                        total_chars,
                        remaining_secs: None,
                    },
                );
            })
        })
        .await
        .map_err(|e| format!("tap-typer task error: {e}"))?;

        if let Err(err) = res {
            return handle_typer_result(&app, err, &text_for_fallback);
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (app, text, trim_indent);
        Err("Tap-to-Type implemented for Windows and macOS".to_string())
    }
}

#[tauri::command]
fn pause_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        state.typer.pause();
        if state.typer.is_active() {
            let _ = app.emit(
                "hud:typer-state",
                TyperStateEvent {
                    state: "paused",
                    typed_chars: 0,
                    total_chars: 0,
                    remaining_secs: None,
                },
            );
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = (app, state);
}

#[tauri::command]
fn resume_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let was_paused = state.typer.is_paused();
        state.typer.skip_countdown();
        state.typer.resume();
        if was_paused && state.typer.is_active() {
            let _ = app.emit(
                "hud:typer-state",
                TyperStateEvent {
                    state: "typing",
                    typed_chars: 0,
                    total_chars: 0,
                    remaining_secs: None,
                },
            );
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = (app, state);
}

#[tauri::command]
fn cancel_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        state.typer.cancel();
        let _ = app.emit(
            "hud:typer-state",
            TyperStateEvent {
                state: "cancelled",
                typed_chars: 0,
                total_chars: 0,
                remaining_secs: None,
            },
        );
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = (app, state);
}

#[tauri::command]
fn check_macos_permissions() -> MacosPermissions {
    #[cfg(target_os = "macos")]
    {
        macos_permissions::check_permissions()
    }
    #[cfg(not(target_os = "macos"))]
    {
        MacosPermissions {
            screen_recording: true,
            accessibility: true,
            microphone: "granted".to_string(),
        }
    }
}

#[tauri::command]
fn request_macos_permission(kind: String) -> Result<MacosPermissions, String> {
    #[cfg(target_os = "macos")]
    {
        macos_permissions::request_permission(&kind)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        Ok(MacosPermissions {
            screen_recording: true,
            accessibility: true,
            microphone: "granted".to_string(),
        })
    }
}

#[tauri::command]
fn quit_app(app: AppHandle, state: State<AppState>) {
    let _ = state.pipeline.stop_listening();
    app.exit(0);
}

#[tauri::command]
fn get_update_state(state: State<AppState>) -> AppUpdateState {
    state.updater.snapshot()
}

#[tauri::command]
async fn check_for_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateState, String> {
    Ok(state.updater.check_for_update(&app, false).await)
}

#[tauri::command]
async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateState, String> {
    let pipeline = Arc::clone(&state.pipeline);
    let install_attempted = AtomicBool::new(false);
    let result = state
        .updater
        .install_update(&app, || {
            install_attempted.store(true, Ordering::SeqCst);
            let _ = pipeline.stop_listening();
            let _ = app.emit("hud:listening-changed", false);
        })
        .await;
    // Once the installer starts, the plugin exits the app. Back here after `before_install`
    // means the installer did not start, but the plugin had already hidden every window.
    if install_attempted.load(Ordering::SeqCst) {
        let stealth = state
            .settings
            .lock()
            .map(|s| s.stealth.clone())
            .unwrap_or_default();
        let _ = state.coordinator.reshow_after_external_hide(&app, &stealth);
    }
    result
}

#[tauri::command]
fn cancel_app_update(app: AppHandle, state: State<AppState>) -> AppUpdateState {
    state.updater.cancel_download(&app)
}

fn register_global_shortcuts(app: &AppHandle) {
    let gs = app.global_shortcut();
    #[cfg(target_os = "macos")]
    let specs: &[(&str, &str)] = &[
        ("Control+Shift+V", "visibility"),
        ("Control+Alt+Q", "panic"),
        ("Control+Alt+A", "click_through"),
        ("Control+Shift+S", "snap"),
        ("Control+Shift+A", "snip"),
        ("Control+Alt+R", "mic_toggle"),
        ("Control+Shift+C", "chat_focus"),
        ("Control+Comma", "settings"),
    ];
    #[cfg(not(target_os = "macos"))]
    let specs: &[(&str, &str)] = &[
        ("CommandOrControl+Shift+V", "visibility"),
        ("CommandOrControl+Alt+Q", "panic"),
        ("Alt+A", "click_through"),
        ("CommandOrControl+Shift+S", "snap"),
        ("CommandOrControl+Shift+A", "snip"),
        ("Alt+R", "mic_toggle"),
        ("CommandOrControl+Shift+C", "chat_focus"),
        ("CommandOrControl+Comma", "settings"),
    ];

    for (accelerator, action) in specs {
        let action_name = (*action).to_string();
        if let Err(err) = gs.on_shortcut(*accelerator, move |app_handle, _shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            let state = app_handle.state::<AppState>();
            match action_name.as_str() {
                "visibility" => {
                    let stealth = state
                        .settings
                        .lock()
                        .map(|s| s.stealth.clone())
                        .unwrap_or_default();
                    let _ = state
                        .coordinator
                        .toggle_all_visibility(app_handle, &stealth);
                }
                "panic" => {
                    // Windows reports AltGr as Ctrl+Alt, and AltGr+Q types "@" on German
                    // layouts: type the character instead of wiping the session.
                    #[cfg(windows)]
                    if platform::windows::altgr::retype_altgr_q() {
                        return;
                    }
                    let _ = execute_panic_wipe(app_handle, &state);
                }
                "click_through" => {
                    if let Ok(mut settings) = state.settings.lock() {
                        settings.stealth.click_through = !settings.stealth.click_through;
                        let clone = settings.clone();
                        drop(settings);
                        let _ = save_settings(app_handle, &clone);
                        let _ = state
                            .coordinator
                            .apply_stealth_to_all(app_handle, &clone.stealth);
                        let _ = app_handle.emit("hud:settings-updated", &clone);
                    }
                }
                "snap" => {
                    let _ = app_handle.emit("hud:shortcut-snap", ());
                }
                "snip" => {
                    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
                    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
                        let _ = app_handle.emit_to("pill", "hud:feature-error", &err);
                    } else {
                        let _ = state
                            .coordinator
                            .open_snipper(app_handle, &settings.stealth);
                        let _ = app_handle.emit("hud:shortcut-snip", ());
                    }
                }
                "mic_toggle" => {
                    let _ = app_handle.emit("hud:shortcut-mic", ());
                }
                "chat_focus" => {
                    let settings_clone =
                        state.settings.lock().map(|s| s.clone()).unwrap_or_default();
                    let _ = state
                        .coordinator
                        .open_answer_deck(app_handle, settings_clone.window_gap_px);
                    let _ = state.coordinator.set_input_focus_unlock(
                        app_handle,
                        "answer",
                        &settings_clone,
                        true,
                    );
                    let _ = app_handle.emit("hud:focus-followup", ());
                }
                "settings" => {
                    let _ = toggle_settings_surface(app_handle, &state, None);
                }
                _ => {}
            }
        }) {
            warn!(shortcut = %accelerator, error = %err, "failed registering global shortcut");
            if *action == "settings" {
                SETTINGS_HOTKEY_REGISTERED.store(false, Ordering::Release);
            }
        } else if *action == "settings" {
            SETTINGS_HOTKEY_REGISTERED.store(true, Ordering::Release);
        }
    }
}

pub fn run() {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "opencluely=info".into());
    tracing_subscriber::registry()
        .with(env_filter)
        .with(tracing_subscriber::fmt::layer())
        .with(logger::CaptureLogLayer)
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(state) = app.try_state::<AppState>() {
                let stealth = state
                    .settings
                    .lock()
                    .map(|s| s.stealth.clone())
                    .unwrap_or_default();
                let restored = state
                    .coordinator
                    .ensure_hud_visible_on_relaunch(app, &stealth)
                    .unwrap_or(false);
                if restored {
                    info!("second instance suppressed; restored hidden HUD cleanly");
                    return;
                }
            }
            info!("second instance suppressed cleanly without stealing focus");
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let loaded = load_settings(app.handle());
            let profile = load_profile(app.handle());
            let chats = load_chats(app.handle());
            let local_data = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("OpenCluely"));
            logger::init_log_file(local_data.join("logs").join("opencluely.log"));
            let models_dir = local_data.join("models");

            let coordinator = WindowCoordinator::default();
            if let Err(err) = coordinator.initialize_hud(app.handle(), &loaded) {
                warn!(error = %err, "HUD initialization warning");
            }

            let pipeline = Arc::new(PipelineRuntime::new(models_dir));
            pipeline.sync_live_flags(&loaded);
            pipeline.set_history(chats.active_history_messages());
            app.manage(AppState {
                settings: Mutex::new(loaded),
                profile: Mutex::new(profile),
                chats: Mutex::new(chats),
                github_stats_cache: Mutex::new(None),
                coordinator,
                pipeline,
                download_control: DownloadControl::default(),
                active_download: AtomicBool::new(false),
                panic_generation: AtomicU64::new(0),
                updater: UpdaterRuntime::new(env!("CARGO_PKG_VERSION")),
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                typer: PlatformKeyTyper::default(),
            });
            register_global_shortcuts(app.handle());
            let startup_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(220)).await;
                let st = startup_handle.state::<AppState>();
                let current = st.settings.lock().map(|s| s.clone()).unwrap_or_default();
                st.coordinator
                    .ensure_startup_surfaces(&startup_handle, &current);

                tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
                let _ = st.updater.check_for_update(&startup_handle, true).await;
            });
            let whisper_idle = Arc::clone(&app.state::<AppState>().pipeline.whisper);
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                interval.tick().await;
                loop {
                    interval.tick().await;
                    whisper_idle.unload_if_idle();
                }
            });
            info!("OpenCluely V2 HUD & Native Core active");
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let label = window.label();
                if matches!(label, "settings" | "answer" | "snipper" | "onboarding") {
                    api.prevent_close();
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    let stealth = state
                        .settings
                        .lock()
                        .map(|s| s.stealth.clone())
                        .unwrap_or_default();
                    let _ = state
                        .coordinator
                        .set_window_visible(app, label, false, false, &stealth);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_app_state,
            get_github_repo_stats,
            update_settings,
            reset_settings_to_defaults,
            restart_onboarding,
            set_provider_api_key,
            toggle_hud_visibility,
            panic_wipe_hud,
            toggle_click_through,
            set_pill_popover,
            set_pill_banner,
            open_answer_deck,
            close_answer_deck,
            open_snipper,
            close_snipper,
            toggle_settings_window,
            is_settings_shortcut_registered,
            set_input_focus_unlock,
            begin_window_drag,
            complete_onboarding,
            start_listening,
            stop_listening,
            set_live_auto_answer,
            get_live_dialogue,
            clear_live_dialogue,
            create_chat_session,
            select_chat_session,
            delete_chat_session,
            clear_session_history,
            capture_and_solve,
            ask_ai_prompt,
            solve_dropped_file,
            read_dropped_text,
            parse_dropped_document,
            parse_document_bytes,
            list_whisper_models,
            download_whisper_model,
            pause_whisper_download,
            resume_whisper_download,
            cancel_whisper_download,
            verify_provider_key,
            get_app_logs,
            clear_app_logs,
            log_frontend_event,
            open_external_url,
            test_ai_route,
            get_candidate_profile,
            save_candidate_profile,
            distill_candidate_profile,
            list_provider_models,
            list_gemini_live_models,
            save_skill_prompt,
            auto_type_text,
            start_tap_type,
            pause_auto_type,
            resume_auto_type,
            cancel_auto_type,
            check_macos_permissions,
            request_macos_permission,
            quit_app,
            get_update_state,
            check_for_update,
            install_app_update,
            cancel_app_update
        ])
        .build(tauri::generate_context!())
        .expect("error while building OpenCluely")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event
                && let Some(state) = app.try_state::<AppState>()
            {
                let stealth = state
                    .settings
                    .lock()
                    .map(|s| s.stealth.clone())
                    .unwrap_or_default();
                let _ = state
                    .coordinator
                    .ensure_hud_visible_on_relaunch(app, &stealth);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layered_stripped_tracks_click_through_only_not_opaque_mode() {
        // Before, opaque_mode=true + click_through=true reported layered_stripped=true here even
        // though compute_ex_style_bits sets WS_EX_LAYERED whenever click_through is on, regardless
        // of opaque_mode, so the style actually applied was not stripped at all.
        let mut cfg = StealthConfig {
            opaque_mode: true,
            click_through: true,
            ..StealthConfig::default()
        };
        assert!(!layered_stripped_for(&cfg));
        cfg.click_through = false;
        assert!(layered_stripped_for(&cfg));
    }

    #[test]
    fn links_must_be_web_links() {
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "C:\\Windows\\notepad.exe",
            "https://",
            "http://",
            "https://example.com/\r\ncalc",
            "https://example.com/\0calc",
            "",
            "   ",
        ] {
            assert!(
                open_external_url(url.to_string()).is_err(),
                "{url:?} was accepted"
            );
        }
    }

    #[test]
    fn web_links_keep_query_parameters_and_shell_metacharacters_intact() {
        assert_eq!(
            checked_web_url("  https://github.com/TechyCSR/OpenCluely/issues?q=is%3Aopen&page=2 ")
                .as_deref(),
            Ok("https://github.com/TechyCSR/OpenCluely/issues?q=is%3Aopen&page=2")
        );
        assert_eq!(
            checked_web_url("https://example.com/?a=1&calc").as_deref(),
            Ok("https://example.com/?a=1&calc")
        );
        assert_eq!(
            checked_web_url("http://127.0.0.1:1420/").as_deref(),
            Ok("http://127.0.0.1:1420/")
        );
    }
}
