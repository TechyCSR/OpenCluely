#[cfg_attr(target_os = "macos", allow(dead_code))]
const CREDENTIAL_PREFIX: &str = "OpenCluely:BYOK:";
#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "OpenCluely:BYOK";

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn target_name(provider: &str) -> String {
    format!(
        "{CREDENTIAL_PREFIX}{}",
        provider.trim().to_ascii_lowercase()
    )
}

#[cfg(target_os = "windows")]
mod imp {
    use super::target_name;
    use std::slice;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PWSTR};

    pub fn store_api_key(provider: &str, secret: &str) -> Result<(), String> {
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return delete_api_key(provider);
        }

        let target = HSTRING::from(target_name(provider));
        let mut secret_bytes = trimmed.as_bytes().to_vec();
        let user = HSTRING::from("opencluely-local-user");

        let cred = CREDENTIALW {
            Flags: Default::default(),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr().cast_mut()),
            Comment: PWSTR::null(),
            LastWritten: Default::default(),
            CredentialBlobSize: secret_bytes.len() as u32,
            CredentialBlob: secret_bytes.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(user.as_ptr().cast_mut()),
        };

        unsafe { CredWriteW(&cred, 0) }
            .map_err(|e| format!("CredWriteW failed for provider `{provider}`: {e}"))
    }

    pub fn load_api_key(provider: &str) -> Option<String> {
        let target = HSTRING::from(target_name(provider));
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

        let ok = unsafe { CredReadW(&target, CRED_TYPE_GENERIC, None, &mut cred_ptr) };
        if ok.is_err() || cred_ptr.is_null() {
            return None;
        }

        let extracted = unsafe {
            let cred = &*cred_ptr;
            if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                None
            } else {
                let bytes =
                    slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
                String::from_utf8(bytes.to_vec()).ok()
            }
        };
        unsafe {
            CredFree(cred_ptr.cast());
        }
        extracted.filter(|s| !s.is_empty())
    }

    pub fn delete_api_key(provider: &str) -> Result<(), String> {
        let target = HSTRING::from(target_name(provider));
        let _ = unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) };
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::KEYCHAIN_SERVICE;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    fn account_name(provider: &str) -> String {
        provider.trim().to_ascii_lowercase()
    }

    pub fn store_api_key(provider: &str, secret: &str) -> Result<(), String> {
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return delete_api_key(provider);
        }
        let account = account_name(provider);
        set_generic_password(KEYCHAIN_SERVICE, &account, trimmed.as_bytes())
            .map_err(|e| format!("macOS Keychain save failed for `{provider}`: {e}"))
    }

    pub fn load_api_key(provider: &str) -> Option<String> {
        let account = account_name(provider);
        let bytes = get_generic_password(KEYCHAIN_SERVICE, &account).ok()?;
        String::from_utf8(bytes).ok().filter(|s| !s.is_empty())
    }

    pub fn delete_api_key(provider: &str) -> Result<(), String> {
        let account = account_name(provider);
        let _ = delete_generic_password(KEYCHAIN_SERVICE, &account);
        Ok(())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod imp {
    use super::target_name;

    pub fn store_api_key(provider: &str, _secret: &str) -> Result<(), String> {
        Err(format!(
            "Secure credential storage unavailable for `{}` on this OS",
            target_name(provider)
        ))
    }

    pub fn load_api_key(_provider: &str) -> Option<String> {
        None
    }

    pub fn delete_api_key(_provider: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Persists a provider API key in OS-native encrypted storage (Windows Credential Manager / macOS Keychain).
pub fn store_api_key(provider: &str, secret: &str) -> Result<(), String> {
    imp::store_api_key(provider, secret)
}

/// Retrieves a provider API key from OS-native encrypted storage if present.
pub fn load_api_key(provider: &str) -> Option<String> {
    imp::load_api_key(provider)
}

/// Removes a stored provider API key from OS-native encrypted storage.
pub fn delete_api_key(provider: &str) -> Result<(), String> {
    imp::delete_api_key(provider)
}

/// Redacts common API key prefixes and bearer secrets before writing diagnostics or logs.
pub fn redact_sensitive_tokens(text: &str) -> String {
    text.split_whitespace()
        .map(|token| {
            let lower = token.to_ascii_lowercase();
            if token.starts_with("AIza")
                || token.starts_with("sk-")
                || token.starts_with("gsk_")
                || lower.starts_with("bearer=")
            {
                "[REDACTED]".to_string()
            } else {
                token.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_sensitive_tokens_masks_provider_secrets() {
        let line = "Authorization failed key sk-1234567890 AIzaSyTest123 bearer=abc";
        let redacted = redact_sensitive_tokens(line);
        assert!(!redacted.contains("sk-1234567890"));
        assert!(!redacted.contains("AIzaSyTest123"));
        assert!(!redacted.contains("bearer=abc"));
        assert!(redacted.contains("[REDACTED]"));
    }

    #[test]
    fn target_name_normalizes_provider_case() {
        assert_eq!(target_name("  Gemini "), "OpenCluely:BYOK:gemini");
    }
}
