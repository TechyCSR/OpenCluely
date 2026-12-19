use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Error as UpdaterError, Update, Updater, UpdaterExt};
use tokio::sync::oneshot;
use tracing::{info, warn};

const UPDATE_STATE_EVENT: &str = "hud:update-state";
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Serialized updater state synchronized across all HUD windows (`pill`, `settings`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    pub current_version: String,
    pub status: &'static str,
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
    pub pub_date: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: u8,
    pub error: Option<String>,
    pub can_cancel: bool,
}

impl AppUpdateState {
    pub fn initial(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            status: "idle",
            available_version: None,
            release_notes: None,
            pub_date: None,
            downloaded_bytes: 0,
            total_bytes: None,
            percent: 0,
            error: None,
            can_cancel: false,
        }
    }
}

pub struct UpdaterRuntime {
    state: Mutex<AppUpdateState>,
    pending_update: Mutex<Option<Update>>,
    cancel_tx: Mutex<Option<oneshot::Sender<()>>>,
    /// Counts stop requests (Cancel, Panic). An install that sees a new one does not run.
    stop_requests: AtomicU64,
}

impl UpdaterRuntime {
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            state: Mutex::new(AppUpdateState::initial(current_version)),
            pending_update: Mutex::new(None),
            cancel_tx: Mutex::new(None),
            stop_requests: AtomicU64::new(0),
        }
    }

    pub fn snapshot(&self) -> AppUpdateState {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| AppUpdateState::initial(env!("CARGO_PKG_VERSION")))
    }

    fn update_and_emit<F>(&self, app: &AppHandle, mutate: F) -> AppUpdateState
    where
        F: FnOnce(&mut AppUpdateState),
    {
        let snapshot = if let Ok(mut guard) = self.state.lock() {
            mutate(&mut guard);
            guard.clone()
        } else {
            AppUpdateState::initial(env!("CARGO_PKG_VERSION"))
        };
        let _ = app.emit(UPDATE_STATE_EVENT, &snapshot);
        snapshot
    }

    /// Atomically transitions into `next_status` unless an active check, download, or install is
    /// already running. Returns `Some(busy_snapshot)` if busy, or `None` once acquired.
    fn try_begin_transition<F>(&self, app: &AppHandle, mutate: F) -> Option<AppUpdateState>
    where
        F: FnOnce(&mut AppUpdateState),
    {
        let acquired = if let Ok(mut guard) = self.state.lock() {
            if matches!(guard.status, "checking" | "downloading" | "installing") {
                return Some(guard.clone());
            }
            mutate(&mut guard);
            guard.clone()
        } else {
            return Some(AppUpdateState::initial(env!("CARGO_PKG_VERSION")));
        };
        let _ = app.emit(UPDATE_STATE_EVENT, &acquired);
        None
    }

    fn build_check_updater(app: &AppHandle) -> Result<Updater, String> {
        app.updater_builder()
            .timeout(CHECK_TIMEOUT)
            .build()
            .map_err(|err| format!("Updater unavailable: {err}"))
    }

    /// Checks for a newer signed release. When `silent` is true (background startup check),
    /// transient offline or unpublished-manifest errors leave status `idle` instead of alarming the UI.
    pub async fn check_for_update(&self, app: &AppHandle, silent: bool) -> AppUpdateState {
        if let Some(busy) = self.try_begin_transition(app, |s| {
            s.status = "checking";
            s.error = None;
        }) {
            return busy;
        }

        let updater = match Self::build_check_updater(app) {
            Ok(u) => u,
            Err(msg) => {
                if silent {
                    warn!(error = %msg, "background updater init skipped");
                    return self.update_and_emit(app, |s| {
                        s.status = "idle";
                        s.error = None;
                    });
                }
                return self.update_and_emit(app, |s| {
                    s.status = "error";
                    s.error = Some(msg);
                    s.can_cancel = false;
                });
            }
        };

        self.apply_check_result(app, updater.check().await, silent)
    }

    fn apply_check_result(
        &self,
        app: &AppHandle,
        result: tauri_plugin_updater::Result<Option<Update>>,
        silent: bool,
    ) -> AppUpdateState {
        match result {
            Ok(Some(update)) => {
                let version = update.version.clone();
                let notes = update.body.clone().filter(|b| !b.trim().is_empty());
                let pub_date = update.date.map(|d| d.to_string());
                if let Ok(mut slot) = self.pending_update.lock() {
                    *slot = Some(update);
                }
                info!(version = %version, "new OpenCluely release available");
                self.update_and_emit(app, |s| {
                    s.status = "available";
                    s.available_version = Some(version);
                    s.release_notes = notes;
                    s.pub_date = pub_date;
                    s.downloaded_bytes = 0;
                    s.total_bytes = None;
                    s.percent = 0;
                    s.error = None;
                    s.can_cancel = false;
                })
            }
            Ok(None) => {
                if let Ok(mut slot) = self.pending_update.lock() {
                    *slot = None;
                }
                self.update_and_emit(app, |s| {
                    s.status = "up_to_date";
                    s.available_version = None;
                    s.release_notes = None;
                    s.pub_date = None;
                    s.downloaded_bytes = 0;
                    s.total_bytes = None;
                    s.percent = 0;
                    s.error = None;
                    s.can_cancel = false;
                })
            }
            Err(err) => {
                let friendly = format_check_error(&err);
                if silent {
                    warn!(error = %friendly, "background update check skipped");
                    return self.update_and_emit(app, |s| {
                        s.status = "idle";
                        s.error = None;
                    });
                }
                if let Ok(mut slot) = self.pending_update.lock() {
                    *slot = None;
                }
                self.update_and_emit(app, |s| {
                    s.status = "error";
                    s.available_version = None;
                    s.release_notes = None;
                    s.pub_date = None;
                    s.downloaded_bytes = 0;
                    s.total_bytes = None;
                    s.percent = 0;
                    s.error = Some(friendly);
                    s.can_cancel = false;
                })
            }
        }
    }

    /// Cancels an active update download if one is running. An update that is still being
    /// checked, or whose download just finished, is then not installed either.
    pub fn cancel_download(&self, app: &AppHandle) -> AppUpdateState {
        self.stop_requests.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.cancel_tx.lock()
            && let Some(tx) = guard.take()
        {
            let _ = tx.send(());
        }
        let has_pending = self
            .pending_update
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        let mut changed = false;
        let snapshot = if let Ok(mut guard) = self.state.lock() {
            if guard.status == "downloading" {
                apply_cancelled_state(&mut guard, has_pending);
                changed = true;
            }
            guard.clone()
        } else {
            AppUpdateState::initial(env!("CARGO_PKG_VERSION"))
        };
        if changed {
            let _ = app.emit(UPDATE_STATE_EVENT, &snapshot);
        }
        snapshot
    }

    /// Re-verifies update availability against the server/endpoint, downloads the installer
    /// (cancellably), and launches installation after invoking `before_install`.
    pub async fn install_update<F>(
        &self,
        app: &AppHandle,
        before_install: F,
    ) -> Result<AppUpdateState, String>
    where
        F: FnOnce(),
    {
        if let Some(busy) = self.try_begin_transition(app, |s| {
            s.status = "checking";
            s.error = None;
        }) {
            return Ok(busy);
        }
        let stop_mark = self.stop_requests.load(Ordering::SeqCst);

        // Always re-verify right before downloading so a server-side rollout pause (HTTP 204)
        // stops even clients that already saw the update earlier.
        let updater = match Self::build_check_updater(app) {
            Ok(u) => u,
            Err(msg) => {
                return Ok(self.update_and_emit(app, |s| {
                    s.status = "error";
                    s.error = Some(msg);
                    s.can_cancel = false;
                }));
            }
        };

        let checked = self.apply_check_result(app, updater.check().await, false);
        if checked.status != "available" {
            return Ok(checked);
        }
        if self.stop_requests.load(Ordering::SeqCst) != stop_mark {
            info!("update stopped while it was checked; download not started");
            return Ok(checked);
        }

        let update = self
            .pending_update
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| "No pending update metadata available".to_string())?;

        let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
        if let Ok(mut guard) = self.cancel_tx.lock() {
            *guard = Some(cancel_tx);
        }

        self.update_and_emit(app, |s| {
            s.status = "downloading";
            s.downloaded_bytes = 0;
            s.total_bytes = None;
            s.percent = 0;
            s.error = None;
            s.can_cancel = true;
        });

        let downloaded_counter = Arc::new(AtomicU64::new(0));
        let last_emit = Arc::new(Mutex::new(
            Instant::now()
                .checked_sub(PROGRESS_EMIT_INTERVAL)
                .unwrap_or_else(Instant::now),
        ));
        let last_percent = Arc::new(Mutex::new(0u8));

        let dl_counter = Arc::clone(&downloaded_counter);
        let dl_last_emit = Arc::clone(&last_emit);
        let dl_last_pct = Arc::clone(&last_percent);
        let app_for_progress = app.clone();

        let download_fut = update.download(
            move |chunk_len, content_len| {
                let downloaded =
                    dl_counter.fetch_add(chunk_len as u64, Ordering::Relaxed) + chunk_len as u64;
                let pct = compute_download_percent(downloaded, content_len);
                let mut should_emit = false;
                if let (Ok(mut prev_pct), Ok(mut prev_ts)) =
                    (dl_last_pct.lock(), dl_last_emit.lock())
                    && (pct > *prev_pct || prev_ts.elapsed() >= PROGRESS_EMIT_INTERVAL)
                {
                    *prev_pct = pct;
                    *prev_ts = Instant::now();
                    should_emit = true;
                }
                if should_emit {
                    self.update_and_emit(&app_for_progress, |s| {
                        if s.status != "downloading" {
                            return;
                        }
                        s.downloaded_bytes = downloaded;
                        s.total_bytes = content_len;
                        s.percent = pct;
                        s.can_cancel = true;
                    });
                }
            },
            || {},
        );

        let bytes = tokio::select! {
            _ = &mut cancel_rx => {
                if let Ok(mut guard) = self.cancel_tx.lock() {
                    *guard = None;
                }
                let has_pending = self
                    .pending_update
                    .lock()
                    .map(|g| g.is_some())
                    .unwrap_or(false);
                info!("update download cancelled by user");
                return Ok(self.update_and_emit(app, |s| {
                    apply_cancelled_state(s, has_pending);
                }));
            }
            res = download_fut => {
                if let Ok(mut guard) = self.cancel_tx.lock() {
                    *guard = None;
                }
                match res {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        let msg = format!("Update download failed: {err}");
                        warn!(error = %msg, "update download error");
                        return Ok(self.update_and_emit(app, |s| {
                            s.status = "error";
                            s.error = Some(msg);
                            s.can_cancel = false;
                        }));
                    }
                }
            }
        };

        // Cancel can come while the download finishes. Decide under the state lock, so that a
        // stop either wins here or comes after the install started (then Cancel is gone).
        let mut install = false;
        let after = self.update_and_emit(app, |s| {
            let stopped = self.stop_requests.load(Ordering::SeqCst) != stop_mark;
            install = begin_install(s, stopped);
        });
        if !install {
            info!("update stopped before install");
            return Ok(after);
        }

        before_install();

        if let Err(err) = update.install(&bytes) {
            let msg = format!("Update installation failed: {err}");
            warn!(error = %msg, "update install error");
            return Ok(self.update_and_emit(app, |s| {
                s.status = "error";
                s.error = Some(msg);
                s.can_cancel = false;
            }));
        }

        // On macOS/Linux, update.install replaces the app bundle on disk and returns without exiting.
        #[cfg(not(target_os = "windows"))]
        app.request_restart();

        Ok(self.snapshot())
    }
}

pub fn compute_download_percent(downloaded: u64, total: Option<u64>) -> u8 {
    let Some(total_bytes) = total.filter(|&t| t > 0) else {
        return 0;
    };
    ((downloaded.saturating_mul(100)) / total_bytes).min(100) as u8
}

/// Moves a finished download to `installing`. Returns false when the update was stopped
/// (Cancel or Panic) while it was checked or downloaded: then nothing is installed.
pub fn begin_install(state: &mut AppUpdateState, stopped: bool) -> bool {
    if stopped {
        apply_cancelled_state(state, true);
    }
    if stopped || state.status != "downloading" {
        return false;
    }
    state.status = "installing";
    state.percent = 100;
    state.can_cancel = false;
    state.error = None;
    true
}

pub fn apply_cancelled_state(state: &mut AppUpdateState, has_pending_update: bool) {
    if state.status != "downloading" {
        return;
    }
    state.status = if has_pending_update && state.available_version.is_some() {
        "available"
    } else {
        "idle"
    };
    state.downloaded_bytes = 0;
    state.total_bytes = None;
    state.percent = 0;
    state.error = None;
    state.can_cancel = false;
}

pub fn format_check_error(err: &UpdaterError) -> String {
    match err {
        UpdaterError::ReleaseNotFound => {
            "No published update manifest was found yet. Updates become active once a signed release with latest.json is published."
                .to_string()
        }
        UpdaterError::TargetNotFound(target) => {
            format!("No update package is published yet for `{target}`.")
        }
        UpdaterError::TempDirNotOnSameMountPoint => {
            "Move OpenCluely into /Applications (writable volume) before installing updates."
                .to_string()
        }
        other => format!("Could not check for updates: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_computation_handles_zero_and_caps_at_100() {
        assert_eq!(compute_download_percent(1024, None), 0);
        assert_eq!(compute_download_percent(1024, Some(0)), 0);
        assert_eq!(compute_download_percent(50, Some(200)), 25);
        assert_eq!(compute_download_percent(500, Some(200)), 100);
    }

    #[test]
    fn cancelling_restores_available_state_when_update_exists() {
        let mut s = AppUpdateState::initial("2.0.3");
        s.status = "downloading";
        s.available_version = Some("2.0.4".into());
        s.downloaded_bytes = 12345;
        s.total_bytes = Some(24690);
        s.percent = 50;
        s.can_cancel = true;

        apply_cancelled_state(&mut s, true);
        assert_eq!(s.status, "available");
        assert_eq!(s.available_version.as_deref(), Some("2.0.4"));
        assert_eq!(s.downloaded_bytes, 0);
        assert_eq!(s.total_bytes, None);
        assert_eq!(s.percent, 0);
        assert!(!s.can_cancel);
    }

    #[test]
    fn cancel_does_not_clobber_installing_state() {
        let mut s = AppUpdateState::initial("2.0.3");
        s.status = "installing";
        s.available_version = Some("2.0.4".into());
        s.percent = 100;

        apply_cancelled_state(&mut s, true);
        assert_eq!(s.status, "installing");
        assert_eq!(s.percent, 100);
    }

    fn downloading_state() -> AppUpdateState {
        let mut s = AppUpdateState::initial("2.0.3");
        s.status = "downloading";
        s.available_version = Some("2.0.4".into());
        s.downloaded_bytes = 24690;
        s.total_bytes = Some(24690);
        s.percent = 99;
        s.can_cancel = true;
        s
    }

    #[test]
    fn finished_download_installs_when_nobody_stopped_it() {
        let mut s = downloading_state();
        assert!(begin_install(&mut s, false));
        assert_eq!(s.status, "installing");
        assert_eq!(s.percent, 100);
        assert!(!s.can_cancel);
    }

    #[test]
    fn download_cancelled_as_it_finished_is_not_installed() {
        // Cancel ran while the last chunk was read: the UI already shows "available" again.
        let mut s = downloading_state();
        apply_cancelled_state(&mut s, true);
        assert!(!begin_install(&mut s, false));
        assert_eq!(s.status, "available");
        assert_eq!(s.percent, 0);
    }

    #[test]
    fn stop_seen_before_its_state_change_still_blocks_the_install() {
        // Panic counted a stop, but its state change has not run yet.
        let mut s = downloading_state();
        assert!(!begin_install(&mut s, true));
        assert_eq!(s.status, "available");
        assert_eq!(s.available_version.as_deref(), Some("2.0.4"));
        assert!(!s.can_cancel);
    }

    #[test]
    fn release_not_found_gives_clear_message() {
        let msg = format_check_error(&UpdaterError::ReleaseNotFound);
        assert!(msg.contains("latest.json"));
    }
}
