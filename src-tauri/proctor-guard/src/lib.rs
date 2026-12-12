//! Proctor-guard: detection-surface evasion for the OpenCluely overlay.
//!
//! Two independent paths:
//!
//! * [`guard`] watches for proctoring agents and injects [`hooks`] into them.
//!   The payload hides the HUD from window/process enumeration and spoofs
//!   `GetWindowDisplayAffinity`, so the agent cannot see the `WDA_EXCLUDEFROMCAPTURE`
//!   marker that normally identifies a capture-hidden window.
//! * [`hid`] types through a CH9329 USB HID bridge, so keystrokes arrive as
//!   real hardware events and never carry `LLKHF_INJECTED`.
//!
//! The crate builds both an rlib (linked into OpenCluely) and a cdylib
//! (`proctor_guard.dll`, the injected payload).

pub mod guard;
pub mod hid;
pub mod hooks;
pub mod inject;
pub mod scan;
pub mod state;

pub use guard::{Guard, GuardConfig, GuardStatus};

/// Payload DLL next to the current executable, or the env override.
pub fn resolve_hook_dll() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("OPENCLUELY_GUARD_DLL") {
        let path = std::path::PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for base in [dir.to_path_buf(), dir.join("resources")] {
        for name in ["proctor_guard.dll", "oc_guard.dll"] {
            let candidate = base.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
