//! Proctor-guard runtime for the Tauri process.
//!
//! The guard watches for proctoring agents and injects `oc_guard.dll` into
//! them. The payload hides the HUD from window and process enumeration and
//! spoofs `GetWindowDisplayAffinity`, so an agent that inspects the desktop
//! sees no `WDA_EXCLUDEFROMCAPTURE` window and no OpenCluely process.
//!
//! The guard is a single process-wide object: starting it twice is a no-op.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use proctor_guard::{Guard, GuardConfig};
use serde::Serialize;
use tauri::{AppHandle, Manager};

static GUARD: OnceLock<Mutex<Option<Guard>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Guard>> {
    GUARD.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProctorGuardStatus {
    pub supported: bool,
    pub enabled: bool,
    pub running: bool,
    pub dll_path: String,
    pub targets: Vec<String>,
    pub injected: Vec<u32>,
    pub last_error: Option<String>,
    pub hid_port: Option<String>,
}

impl ProctorGuardStatus {
    fn unsupported(hid_port: Option<String>) -> Self {
        Self {
            supported: false,
            enabled: false,
            running: false,
            dll_path: String::new(),
            targets: Vec::new(),
            injected: Vec::new(),
            last_error: None,
            hid_port,
        }
    }
}

fn hook_dll(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(path) = std::env::var("OPENCLUELY_GUARD_DLL") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(dir) = app.path().resource_dir() {
        for base in [dir.clone(), dir.join("resources")] {
            for name in ["oc_guard.dll", "proctor_guard.dll"] {
                let candidate = base.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    proctor_guard::resolve_hook_dll()
}

/// Starts or stops the guard to match the setting.
pub fn apply(app: &AppHandle, enabled: bool) -> Result<ProctorGuardStatus, String> {
    {
        let mut held = slot()
            .lock()
            .map_err(|_| "proctor guard lock poisoned".to_string())?;

        if !enabled {
            if let Some(mut guard) = held.take() {
                guard.stop();
            }
        } else if !held.as_ref().is_some_and(|guard| guard.status().running) {
            let dll = hook_dll(app).ok_or_else(|| {
                "proctor guard payload is missing; build it with scripts/build-oc-guard.ps1"
                    .to_string()
            })?;
            *held = Some(Guard::start(GuardConfig::new(std::process::id(), dll))?);
        }
    }

    Ok(status(app))
}

pub fn status(_app: &AppHandle) -> ProctorGuardStatus {
    let hid_port = proctor_guard::hid::configured_port();
    let Ok(held) = slot().lock() else {
        return ProctorGuardStatus::unsupported(hid_port);
    };
    let Some(guard) = held.as_ref() else {
        return ProctorGuardStatus {
            supported: true,
            ..ProctorGuardStatus::unsupported(hid_port)
        };
    };
    let state = guard.status();
    ProctorGuardStatus {
        supported: true,
        enabled: true,
        running: state.running,
        dll_path: state.dll_path,
        targets: state.targets,
        injected: state.injected,
        last_error: state.last_error,
        hid_port,
    }
}

/// Stops the guard when the app shuts down.
pub fn shutdown() {
    if let Ok(mut held) = slot().lock()
        && let Some(mut guard) = held.take()
    {
        guard.stop();
    }
}
