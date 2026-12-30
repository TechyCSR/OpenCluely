use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

const MAX_ROLE_CHARS: usize = 400;
const MAX_RESUME_CHARS: usize = 10_000;
const MAX_JD_CHARS: usize = 7_000;
const MAX_EXTRA_DOC_CHARS: usize = 5_000;
const MAX_BRIEF_CHARS: usize = 4_000;
const MAX_TOTAL_PROFILE_CONTEXT_CHARS: usize = 24_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct AttachedDocument {
    pub id: String,
    pub label: String,
    pub file_name: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CandidateProfile {
    pub resume_summary: String,
    pub resume_file_name: String,
    pub target_role: String,
    pub job_description: String,
    pub extra_docs: Vec<AttachedDocument>,
    pub distilled_brief: String,
}

fn extra_doc_title(doc: &AttachedDocument, idx: usize) -> String {
    if !doc.label.trim().is_empty() {
        doc.label.trim().to_string()
    } else if !doc.file_name.trim().is_empty() {
        doc.file_name.trim().to_string()
    } else {
        format!("Additional Document {}", idx + 1)
    }
}

fn trim_bounded(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let prefix: String = trimmed.chars().take(max_chars).collect();
    format!("{prefix}\n...[truncated]")
}

impl CandidateProfile {
    pub fn to_prompt_context(&self) -> String {
        let mut parts = Vec::new();
        if !self.distilled_brief.trim().is_empty() {
            parts.push(format!(
                "Distilled Candidate Fact Sheet (Ground Truth):\n{}",
                trim_bounded(&self.distilled_brief, MAX_BRIEF_CHARS)
            ));
        }
        if !self.target_role.trim().is_empty() {
            parts.push(format!(
                "Target Role: {}",
                trim_bounded(&self.target_role, MAX_ROLE_CHARS)
            ));
        }
        if !self.job_description.trim().is_empty() {
            parts.push(format!(
                "Job Description:\n{}",
                trim_bounded(&self.job_description, MAX_JD_CHARS)
            ));
        }
        if !self.resume_summary.trim().is_empty() {
            let label = if self.resume_file_name.trim().is_empty() {
                "Resume Highlights & Projects".to_string()
            } else {
                format!(
                    "Resume Highlights & Projects ({})",
                    self.resume_file_name.trim()
                )
            };
            parts.push(format!(
                "{label}:\n{}",
                trim_bounded(&self.resume_summary, MAX_RESUME_CHARS)
            ));
        }
        for (idx, doc) in self.extra_docs.iter().take(2).enumerate() {
            if doc.content.trim().is_empty() {
                continue;
            }
            let title = extra_doc_title(doc, idx);
            let source_tag = if !doc.file_name.trim().is_empty() && doc.file_name.trim() != title {
                format!(" ({})", doc.file_name.trim())
            } else {
                String::new()
            };
            parts.push(format!(
                "Additional Context - {title}{source_tag}:\n{}",
                trim_bounded(&doc.content, MAX_EXTRA_DOC_CHARS)
            ));
        }

        let joined = parts.join("\n\n");
        trim_bounded(&joined, MAX_TOTAL_PROFILE_CONTEXT_CHARS)
    }

    pub fn to_distiller_input(&self) -> String {
        let mut sections = Vec::new();
        if !self.target_role.trim().is_empty() {
            sections.push(format!("Target Role: {}", self.target_role.trim()));
        }
        if !self.resume_summary.trim().is_empty() {
            sections.push(format!(
                "Resume / Project Experience:\n{}",
                trim_bounded(&self.resume_summary, 20_000)
            ));
        }
        if !self.job_description.trim().is_empty() {
            sections.push(format!(
                "Job Description:\n{}",
                trim_bounded(&self.job_description, 14_000)
            ));
        }
        for (idx, doc) in self.extra_docs.iter().take(2).enumerate() {
            if doc.content.trim().is_empty() {
                continue;
            }
            let title = extra_doc_title(doc, idx);
            sections.push(format!("{title}:\n{}", trim_bounded(&doc.content, 12_000)));
        }
        sections.join("\n\n")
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
        assert!(parsed.extra_docs.is_empty());
        assert_eq!(parsed.distilled_brief, "");
    }

    #[test]
    fn multi_doc_profile_includes_distilled_brief_and_up_to_two_extra_docs() {
        let profile = CandidateProfile {
            resume_summary: "Scaled telemetry ingest".into(),
            resume_file_name: "cv.pdf".into(),
            target_role: "Principal Engineer".into(),
            job_description: "Distributed tracing and Rust".into(),
            distilled_brief: "Led telemetry pipeline at 100k events/s".into(),
            extra_docs: vec![
                AttachedDocument {
                    id: "1".into(),
                    label: "Architecture Notes".into(),
                    file_name: "arch.docx".into(),
                    content: "Used Kafka + ClickHouse".into(),
                },
                AttachedDocument {
                    id: "2".into(),
                    label: "Company Values".into(),
                    file_name: "values.md".into(),
                    content: "Customer obsession".into(),
                },
                AttachedDocument {
                    id: "3".into(),
                    label: "Overflow Doc".into(),
                    file_name: "ignored.txt".into(),
                    content: "Should not be injected past 2".into(),
                },
            ],
        };
        let ctx = profile.to_prompt_context();
        assert!(ctx.contains("Distilled Candidate Fact Sheet"));
        assert!(ctx.contains("Resume Highlights & Projects (cv.pdf)"));
        assert!(ctx.contains("Additional Context - Architecture Notes (arch.docx)"));
        assert!(ctx.contains("Used Kafka + ClickHouse"));
        assert!(ctx.contains("Company Values (values.md)"));
        assert!(!ctx.contains("Should not be injected past 2"));
    }
}
