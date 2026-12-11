pub mod audio_common;
pub mod capture_common;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod traits;
pub mod typer_common;
#[cfg(target_os = "windows")]
pub mod windows;

use tauri::WebviewWindow;
use traits::{StealthConfig, StealthOverlay, StealthStatus};

pub fn current_stealth_status() -> StealthStatus {
    #[cfg(target_os = "windows")]
    {
        windows::stealth::WindowsStealth.capabilities()
    }
    #[cfg(target_os = "macos")]
    {
        macos::stealth::MacosStealth.capabilities()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        StealthStatus::unsupported()
    }
}

pub fn apply_window_stealth(
    window: &WebviewWindow,
    config: &StealthConfig,
) -> Result<StealthStatus, String> {
    #[cfg(target_os = "windows")]
    {
        windows::stealth::WindowsStealth.apply(window, config)
    }
    #[cfg(target_os = "macos")]
    {
        macos::stealth::MacosStealth.apply(window, config)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (window, config);
        Ok(StealthStatus::unsupported())
    }
}
