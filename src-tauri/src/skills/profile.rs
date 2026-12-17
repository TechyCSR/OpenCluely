use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CandidateProfile {
    pub resume_summary: String,
    pub target_role: String,
    pub job_description: String,
}

impl CandidateProfile {
    pub fn to_prompt_context(&self) -> String {
        let mut parts = Vec::new();
        if !self.target_role.trim().is_empty() {
            parts.push(format!("Target Role: {}", self.target_role.trim()));
        }
        if !self.resume_summary.trim().is_empty() {
            parts.push(format!(
                "Resume Highlights:\n{}",
                self.resume_summary.trim()
            ));
        }
        if !self.job_description.trim().is_empty() {
            parts.push(format!("Job Description:\n{}", self.job_description.trim()));
        }
        parts.join("\n\n")
    }
}

fn profile_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed creating config dir: {e}"))?;
    Ok(dir.join("profile.json"))
}

pub fn load_profile(app: &AppHandle) -> CandidateProfile {
    let Ok(path) = profile_path(app) else {
        return CandidateProfile::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return CandidateProfile::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_profile(app: &AppHandle, profile: &CandidateProfile) -> Result<(), String> {
    let path = profile_path(app)?;
    let raw = serde_json::to_string_pretty(profile).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| format!("failed saving profile: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_profile_json_without_job_description_loads_cleanly() {
        let legacy = r#"{"targetRole":"Staff Engineer","resumeSummary":"Rust and Go"}"#;
        let parsed: CandidateProfile = serde_json::from_str(legacy).expect("parse legacy profile");
        assert_eq!(parsed.target_role, "Staff Engineer");
        assert_eq!(parsed.resume_summary, "Rust and Go");
        assert_eq!(parsed.job_description, "");
    }
}
