use crate::platform::traits::{StealthConfig, StealthOverlay, StealthStatus};
use tauri::WebviewWindow;

/// Milestone 2 macOS NSPanel + NSWindowSharingNone trait target stub.
#[derive(Default)]
pub struct MacosStealth;

impl StealthOverlay for MacosStealth {
    fn capabilities(&self) -> StealthStatus {
        StealthStatus {
            capture_excluded: true,
            non_activating: true,
            layered_stripped: false,
            summary: "macOS Milestone 2 trait stub (NSPanel + NSWindowSharingNone)".to_string(),
        }
    }

    fn apply(
        &self,
        _window: &WebviewWindow,
        _config: &StealthConfig,
    ) -> Result<StealthStatus, String> {
        Ok(self.capabilities())
    }
}
