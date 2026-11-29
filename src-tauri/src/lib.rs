pub mod ai;
pub mod config;
pub mod pipeline;
pub mod platform;
pub mod skills;
pub mod stt;
pub mod window_coordinator;

use config::secrets;
use config::settings::{AppSettings, WhisperModelId, load_settings, save_settings};
use pipeline::{CaptureSummary, PipelineRuntime, PromptRunInput, read_dropped_text_file};
use platform::traits::{CaptureRect, KeyTyper, StealthStatus, TyperOptions};
use serde::Serialize;
use skills::loader::save_custom_skill;
use skills::profile::{CandidateProfile, load_profile, save_profile};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use stt::vad::SILERO_VAD_MODEL_URL;
use stt::whisper::{ModelDownloadProgress, WhisperModelSpec, download_file_atomic};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tracing::{info, warn};
use window_coordinator::{HudVisibilitySnapshot, WindowCoordinator, stealth_hw_changed};

#[cfg(target_os = "windows")]
use platform::windows::typer::WindowsKeyTyper;

pub struct AppState {
    pub settings: Mutex<AppSettings>,
    pub profile: Mutex<CandidateProfile>,
    pub coordinator: WindowCoordinator,
    pub pipeline: Arc<PipelineRuntime>,
    #[cfg(target_os = "windows")]
    pub typer: WindowsKeyTyper,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrapPayload {
    pub os: &'static str,
    pub settings: AppSettings,
    pub stealth: StealthStatus,
    pub visibility: HudVisibilitySnapshot,
    pub api_keys_configured: HashMap<String, bool>,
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
    ] {
        map.insert(
            provider.to_string(),
            secrets::load_api_key(provider).is_some(),
        );
    }
    map
}

#[tauri::command]
fn get_app_state(_app: AppHandle, state: State<AppState>) -> AppBootstrapPayload {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let mut stealth = platform::current_stealth_status();
    stealth.non_activating = settings.stealth.non_activating;
    stealth.capture_excluded = settings.stealth.exclude_from_capture;
    stealth.layered_stripped = settings.stealth.opaque_mode || !settings.stealth.click_through;
    AppBootstrapPayload {
        os: std::env::consts::OS,
        settings,
        stealth,
        visibility: state.coordinator.snapshot(),
        api_keys_configured: key_presence_map(),
    }
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<AppState>,
    next: AppSettings,
) -> Result<StealthStatus, String> {
    save_settings(&app, &next)?;
    let prev_stealth = {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| "settings lock poisoned".to_string())?;
        let old = guard.stealth.clone();
        *guard = next.clone();
        old
    };
    let stealth = if stealth_hw_changed(&prev_stealth, &next.stealth) {
        state
            .coordinator
            .apply_stealth_to_all(&app, &next.stealth)?
    } else {
        let mut status = platform::current_stealth_status();
        status.non_activating = next.stealth.non_activating;
        status.capture_excluded = next.stealth.exclude_from_capture;
        status.layered_stripped = next.stealth.opaque_mode || !next.stealth.click_through;
        status
    };
    let _ = app.emit("hud:settings-updated", &next);
    Ok(stealth)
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
    state.coordinator.toggle_all_visibility(&app)
}

#[tauri::command]
fn panic_wipe_hud(app: AppHandle, state: State<AppState>) -> Result<HudVisibilitySnapshot, String> {
    let _ = state.pipeline.stop_listening();
    state.pipeline.clear_history();
    #[cfg(target_os = "windows")]
    state.typer.cancel();
    state.coordinator.panic_wipe(&app)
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
    let stealth = state
        .settings
        .lock()
        .map(|s| s.stealth.clone())
        .unwrap_or_default();
    state.coordinator.open_snipper(&app, &stealth)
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
) -> Result<(), String> {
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
    state.pipeline.start_listening(app, settings)
}

#[tauri::command]
fn stop_listening(state: State<AppState>) -> Result<(), String> {
    state.pipeline.stop_listening()
}

#[tauri::command]
fn clear_session_history(state: State<AppState>) {
    state.pipeline.clear_history();
}

struct StreamDispatchRequest {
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
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let profile = state
        .profile
        .lock()
        .map_err(|_| "profile lock poisoned".to_string())?
        .clone();

    state
        .coordinator
        .open_answer_deck(app, settings.window_gap_px)?;
    let mut init_payload = serde_json::json!({
        "requestId": req.request_id,
        "prompt": req.preview_prompt,
        "source": req.source,
        "skillId": settings.active_skill,
    });
    if let Some(ms) = req.ocr_elapsed_ms {
        init_payload["ocrElapsedMs"] = serde_json::json!(ms);
    }
    let _ = app.emit_to("answer", "hud:answer-init", init_payload);

    let _ = state
        .pipeline
        .run_prompt_with_stream(
            app,
            &settings,
            &profile,
            PromptRunInput {
                request_id: req.request_id,
                prompt: req.prompt,
                image_jpeg: req.image_jpeg,
            },
            |delta| {
                let _ = app.emit_to("answer", "hud:answer-delta", &delta);
            },
        )
        .await?;
    Ok(())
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

    let pipeline = Arc::clone(&state.pipeline);
    let settings_for_cap = settings.clone();
    let (summary, base_prompt, jpeg) = tokio::task::spawn_blocking(move || {
        pipeline.capture_screen_for_solve(
            scale,
            rect,
            origin_override,
            &settings_for_cap,
            skip_if_unchanged,
        )
    })
    .await
    .map_err(|e| format!("capture worker panicked: {e}"))??;

    if summary.skipped_unchanged {
        return Ok(summary);
    }

    let final_prompt = match custom_prompt.filter(|p| !p.trim().is_empty()) {
        Some(custom) => format!("{custom}\n\n{base_prompt}"),
        None => base_prompt,
    };

    dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
            request_id,
            preview_prompt: summary.ocr_preview.clone(),
            prompt: final_prompt,
            source: if rect.is_some() {
                "snip".to_string()
            } else {
                "screen".to_string()
            },
            ocr_elapsed_ms: summary.ocr_elapsed_ms,
            image_jpeg: jpeg,
        },
    )
    .await?;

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
    dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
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
    let pipeline = Arc::clone(&state.pipeline);
    let drop_path = PathBuf::from(path);
    let prepared = tokio::task::spawn_blocking(move || {
        pipeline.prepare_dropped_file_for_solve(&drop_path, &settings)
    })
    .await
    .map_err(|e| format!("drop worker panicked: {e}"))??;

    dispatch_answer_prompt(
        &app,
        &state,
        StreamDispatchRequest {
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
fn list_whisper_models(state: State<AppState>) -> Vec<WhisperModelSpec> {
    state.pipeline.whisper.list_models()
}

#[tauri::command]
async fn download_whisper_model(
    state: State<'_, AppState>,
    model_id: WhisperModelId,
    on_progress: Channel<ModelDownloadProgress>,
) -> Result<String, String> {
    let vad_dest = state.pipeline.models_dir.join("ggml-silero-v5.1.2.bin");
    if !vad_dest.is_file() {
        let _ = download_file_atomic(
            &state.pipeline.http_client,
            SILERO_VAD_MODEL_URL,
            &vad_dest,
            |_, _| {},
        )
        .await;
    }

    let path = state
        .pipeline
        .whisper
        .download_model(&state.pipeline.http_client, model_id, |prog| {
            let _ = on_progress.send(prog);
        })
        .await?;
    Ok(path.to_string_lossy().into_owned())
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
        *guard = profile;
    }
    Ok(())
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
}

#[tauri::command]
async fn auto_type_text(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), String> {
    let (wpm, trim_indent) = state
        .settings
        .lock()
        .map(|s| (s.typer_wpm, s.typer_trim_indent))
        .unwrap_or((88, true));

    #[cfg(target_os = "windows")]
    {
        let typer = state.typer.clone();
        let app_handle = app.clone();
        // Dispatch after short delay so cursor stays cleanly in foreground editor.
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
        tokio::task::spawn_blocking(move || {
            let mut last_state = "";
            let mut last_emit_chars = 0usize;
            typer.type_text_with_progress(
                &text,
                &TyperOptions {
                    wpm,
                    trim_auto_indent: trim_indent,
                },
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
                            },
                        );
                    }
                },
            )
        })
        .await
        .map_err(|e| format!("typer task error: {e}"))?
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, text, wpm, trim_indent);
        Err("Auto-typer implemented for Windows in Milestone 1".to_string())
    }
}

#[tauri::command]
fn pause_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(target_os = "windows")]
    {
        state.typer.pause();
        if state.typer.is_active() {
            let _ = app.emit(
                "hud:typer-state",
                TyperStateEvent {
                    state: "paused",
                    typed_chars: 0,
                    total_chars: 0,
                },
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (app, state);
}

#[tauri::command]
fn resume_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(target_os = "windows")]
    {
        state.typer.resume();
        if state.typer.is_active() {
            let _ = app.emit(
                "hud:typer-state",
                TyperStateEvent {
                    state: "typing",
                    typed_chars: 0,
                    total_chars: 0,
                },
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (app, state);
}

#[tauri::command]
fn cancel_auto_type(app: AppHandle, state: State<AppState>) {
    #[cfg(target_os = "windows")]
    {
        state.typer.cancel();
        let _ = app.emit(
            "hud:typer-state",
            TyperStateEvent {
                state: "cancelled",
                typed_chars: 0,
                total_chars: 0,
            },
        );
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (app, state);
}

#[tauri::command]
fn quit_app(app: AppHandle, state: State<AppState>) {
    let _ = state.pipeline.stop_listening();
    app.exit(0);
}

fn register_global_shortcuts(app: &AppHandle) {
    let gs = app.global_shortcut();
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
                    let _ = state.coordinator.toggle_all_visibility(app_handle);
                }
                "panic" => {
                    let _ = state.pipeline.stop_listening();
                    state.pipeline.clear_history();
                    #[cfg(target_os = "windows")]
                    state.typer.cancel();
                    let _ = state.coordinator.panic_wipe(app_handle);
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
                    let stealth = state
                        .settings
                        .lock()
                        .map(|s| s.stealth.clone())
                        .unwrap_or_default();
                    let _ = state.coordinator.open_snipper(app_handle, &stealth);
                    let _ = app_handle.emit("hud:shortcut-snip", ());
                }
                "mic_toggle" => {
                    let _ = app_handle.emit("hud:shortcut-mic", ());
                }
                "chat_focus" => {
                    let gap = state.settings.lock().map(|s| s.window_gap_px).unwrap_or(10);
                    let _ = state.coordinator.open_answer_deck(app_handle, gap);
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
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "opencluely=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {
            info!("second instance suppressed cleanly without stealing focus");
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let loaded = load_settings(app.handle());
            let profile = load_profile(app.handle());
            let models_dir = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("OpenCluely"))
                .join("models");

            let coordinator = WindowCoordinator::default();
            if let Err(err) = coordinator.initialize_hud(app.handle(), &loaded) {
                warn!(error = %err, "HUD initialization warning");
            }

            let pipeline = Arc::new(PipelineRuntime::new(models_dir));
            let boot_settings = loaded.clone();
            app.manage(AppState {
                settings: Mutex::new(loaded),
                profile: Mutex::new(profile),
                coordinator,
                pipeline,
                #[cfg(target_os = "windows")]
                typer: WindowsKeyTyper::default(),
            });
            register_global_shortcuts(app.handle());
            let startup_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(220)).await;
                let st = startup_handle.state::<AppState>();
                st.coordinator
                    .ensure_startup_surfaces(&startup_handle, &boot_settings);
            });
            info!("OpenCluely v2 HUD & Native Core active");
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
            update_settings,
            set_provider_api_key,
            toggle_hud_visibility,
            panic_wipe_hud,
            toggle_click_through,
            set_pill_popover,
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
            clear_session_history,
            capture_and_solve,
            ask_ai_prompt,
            solve_dropped_file,
            read_dropped_text,
            list_whisper_models,
            download_whisper_model,
            get_candidate_profile,
            save_candidate_profile,
            save_skill_prompt,
            auto_type_text,
            pause_auto_type,
            resume_auto_type,
            cancel_auto_type,
            quit_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenCluely");
}
