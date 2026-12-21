use block2::RcBlock;
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use objc2::runtime::Bool as ObjcBool;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef)
    -> bool;
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacosPermissions {
    pub screen_recording: bool,
    pub accessibility: bool,
    pub microphone: String,
}

pub fn has_screen_recording_access() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn request_screen_recording_access() -> bool {
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn has_accessibility_access() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn request_accessibility_access() -> bool {
    let key = CFString::new("AXTrustedCheckOptionPrompt");
    let val = CFBoolean::true_value();
    let dict = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), val.as_CFType())]);
    unsafe { AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef()) }
}

pub fn microphone_authorization_status() -> String {
    let media_type = NSString::from_str("soun");
    let cls = class!(AVCaptureDevice);
    let status: isize = unsafe { msg_send![cls, authorizationStatusForMediaType: &*media_type] };
    match status {
        3 => "granted".to_string(),
        1 | 2 => "denied".to_string(),
        _ => "not_determined".to_string(),
    }
}

/// Triggers the native macOS TCC Microphone dialog when status is `not_determined`.
pub fn request_microphone_access() -> bool {
    match microphone_authorization_status().as_str() {
        "granted" => return true,
        "denied" => return false,
        _ => {}
    }

    let media_type = NSString::from_str("soun");
    let cls = class!(AVCaptureDevice);
    let (tx, rx) = mpsc::sync_channel::<bool>(1);
    let block = RcBlock::new(move |granted: ObjcBool| {
        let _ = tx.send(granted.as_bool());
    });
    unsafe {
        let _: () = msg_send![
            cls,
            requestAccessForMediaType: &*media_type,
            completionHandler: &*block
        ];
    }
    rx.recv_timeout(Duration::from_secs(20)).unwrap_or(false)
}

pub fn check_permissions() -> MacosPermissions {
    MacosPermissions {
        screen_recording: has_screen_recording_access(),
        accessibility: has_accessibility_access(),
        microphone: microphone_authorization_status(),
    }
}

pub fn open_privacy_pane(kind: &str) -> Result<(), String> {
    let anchor = match kind.trim().to_ascii_lowercase().as_str() {
        "screen" | "screen_recording" => "Privacy_ScreenCapture",
        "accessibility" | "typer" => "Privacy_Accessibility",
        "mic" | "microphone" => "Privacy_Microphone",
        other => return Err(format!("unknown macOS privacy setting `{other}`")),
    };
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
    Command::new("open")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("failed opening System Settings ({url}): {e}"))?;
    Ok(())
}

pub fn request_permission(kind: &str) -> Result<MacosPermissions, String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "screen" | "screen_recording" => {
            if !has_screen_recording_access() {
                let _ = request_screen_recording_access();
                let _ = open_privacy_pane("screen");
            }
        }
        "accessibility" | "typer" => {
            if !has_accessibility_access() {
                let _ = request_accessibility_access();
                let _ = open_privacy_pane("accessibility");
            }
        }
        "mic" | "microphone" => {
            if microphone_authorization_status() == "not_determined" {
                if !request_microphone_access() {
                    let _ = open_privacy_pane("microphone");
                }
            } else if microphone_authorization_status() == "denied" {
                let _ = open_privacy_pane("microphone");
            }
        }
        other => return Err(format!("unknown macOS permission `{other}`")),
    }
    Ok(check_permissions())
}
