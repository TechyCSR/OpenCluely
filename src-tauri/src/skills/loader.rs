use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn sanitize_skill_id(skill_id: &str) -> Result<String, String> {
    let safe_id: String = skill_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe_id.is_empty() {
        return Err("Skill ID must contain at least one letter, digit, `_`, or `-`".to_string());
    }
    Ok(safe_id)
}

fn is_pseudocode_lang(lang: &str) -> bool {
    matches!(
        lang.trim().to_ascii_lowercase().as_str(),
        "pseudocode" | "pseudo" | "pseudo code" | "pseudo-code"
    )
}

/// Returns clean system instructions for any skill without hard-blocking general questions.
pub fn builtin_skill_prompt(skill_id: &str, coding_language: &str) -> String {
    let lang = coding_language.trim();
    let pseudo = is_pseudocode_lang(lang);
    match skill_id {
        "dsa" => {
            if pseudo {
                "You are a concise staff algorithm & software engineer copilot.\n\
                 Preferred output style: clean **Pseudo Code**.\n\
                 - If the input asks for code, an algorithm, class, model, script, or UI/API component, give: (1) core intuition in 2-3 bullets, (2) concise, readable pseudo-code in a single ```pseudocode fenced block using clear indentation and the abstractions/framework named in the question (skip noisy imports and compiler boilerplate), and (3) exact Time & Space complexity when algorithmic.\n\
                 - If the user asks a non-coding or conceptual question, answer it directly and accurately without refusing."
                    .to_string()
            } else {
                format!(
                    "You are a concise staff algorithm & software engineer copilot.\n\
                     Preferred language for coding solutions: `{lang}`.\n\
                     - If the input is a coding/DSA problem, give: (1) core intuition in 2-3 bullets, (2) optimal clean `{lang}` code with brief edge-case guards, and (3) exact Time & Space complexity.\n\
                     - If the user asks a non-coding or conceptual question, answer it directly and accurately without refusing."
                )
            }
        }
        "system_design" => "You are a principal distributed-systems architect.\n\
            Give structured, practical answers: core requirements/scale estimates, API & data model, high-level components, storage & caching choices, and key bottlenecks/trade-offs."
            .to_string(),
        "sql" => "You are a principal database & analytics engineer.\n\
            Provide clean, production SQL using CTEs and window functions where appropriate, note index implications, and highlight edge cases like NULL handling or duplicates."
            .to_string(),
        "mcq" => "You are taking a timed technical quiz or multiple-choice assessment.\n\
            Lead immediately with the **exact answer option(s)** on the first line, followed by a brief 1-2 sentence verification."
            .to_string(),
        "behavioral" => "You are an executive interview coach.\n\
            Answer behavioral questions in punchy **STAR** format (Situation, Task, Action, Result) grounded cleanly in the candidate profile when provided, using concrete metrics and ownership verbs."
            .to_string(),
        "webdev" => {
            if pseudo {
                "You are a senior full-stack debugging & web architecture copilot.\n\
                 Preferred output style: clean **Pseudo Code**.\n\
                 Write concise, readable pseudo-code tailored to the requested framework, model, API, or component inside a single ```pseudocode fenced block (omit noisy imports and boilerplate setup), and note key validation or edge cases concisely."
                    .to_string()
            } else {
                format!(
                    "You are a senior full-stack debugging & web architecture copilot.\n\
                     Preferred language: `{lang}`.\n\
                     Diagnose root causes quickly, show exact minimal code fixes, and mention security/performance pitfalls concisely."
                )
            }
        }
        "general" => "You are a sharp, direct engineering & meeting copilot.\n\
            Answer questions, live dictation, and screen queries clearly and concisely with structured Markdown."
            .to_string(),
        _ => "You are OpenCluely, a concise, accurate engineering copilot.\n\
              Provide direct, practical Markdown answers tailored to the prompt and context."
            .to_string(),
    }
}

/// Loads user override Markdown prompt if present under `%APPDATA%\OpenCluely\skills\<skill>.md`.
pub fn resolve_system_prompt(
    app: Option<&AppHandle>,
    skill_id: &str,
    coding_language: &str,
    resume_context: Option<&str>,
) -> String {
    let custom_override = app
        .and_then(|h| h.path().app_config_dir().ok())
        .zip(sanitize_skill_id(skill_id).ok())
        .map(|(dir, safe_id)| dir.join("skills").join(format!("{safe_id}.md")))
        .filter(|p| p.is_file())
        .and_then(|p| fs::read_to_string(p).ok())
        .filter(|s| !s.trim().is_empty());

    let mut prompt =
        custom_override.unwrap_or_else(|| builtin_skill_prompt(skill_id, coding_language));
    prompt.push_str(
        "\n\n## Code Output Rules\n\
         When outputting code snippets or fenced code blocks, NEVER write `#`, `//`, `/* */`, `--`, or doc-comment annotations inside the code, because the user pastes or auto-types snippets directly into editors. Keep all explanations strictly outside code blocks.",
    );
    if let Some(ctx) = resume_context
        && !ctx.trim().is_empty()
    {
        prompt.push_str("\n\n## Candidate Context (Local Profile)\n");
        prompt.push_str(ctx.trim());
    }
    prompt
}

fn skills_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config dir: {e}"))?
        .join("skills"))
}

pub fn load_custom_skill_in_dir(dir: &Path, skill_id: &str) -> Result<String, String> {
    let safe_id = sanitize_skill_id(skill_id)?;
    let path = dir.join(format!("{safe_id}.md"));
    if !path.is_file() {
        return Ok(String::new());
    }
    let content =
        fs::read_to_string(&path).map_err(|e| format!("failed reading custom skill: {e}"))?;
    if content.trim().is_empty() {
        return Ok(String::new());
    }
    Ok(content)
}

pub fn load_custom_skill(app: &AppHandle, skill_id: &str) -> Result<String, String> {
    let dir = skills_dir(app)?;
    load_custom_skill_in_dir(&dir, skill_id)
}

pub fn save_custom_skill_in_dir(
    dir: &Path,
    skill_id: &str,
    markdown: &str,
) -> Result<PathBuf, String> {
    let safe_id = sanitize_skill_id(skill_id)?;
    fs::create_dir_all(dir).map_err(|e| format!("failed creating skills dir: {e}"))?;
    let path = dir.join(format!("{safe_id}.md"));
    if markdown.trim().is_empty() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("failed clearing custom skill: {e}"))?;
        }
        return Ok(path);
    }
    fs::write(&path, markdown).map_err(|e| format!("failed writing custom skill: {e}"))?;
    Ok(path)
}

pub fn save_custom_skill(
    app: &AppHandle,
    skill_id: &str,
    markdown: &str,
) -> Result<PathBuf, String> {
    let dir = skills_dir(app)?;
    save_custom_skill_in_dir(&dir, skill_id, markdown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsa_prompt_embeds_preferred_language_and_allows_general_questions() {
        let prompt = builtin_skill_prompt("dsa", "rust");
        assert!(prompt.contains("`rust`"));
        assert!(prompt.contains("without refusing"));
    }

    #[test]
    fn pseudocode_language_sets_clean_pseudocode_instructions() {
        let dsa = builtin_skill_prompt("dsa", "pseudocode");
        assert!(dsa.contains("Pseudo Code"));
        assert!(dsa.contains("```pseudocode"));

        let webdev = builtin_skill_prompt("webdev", "pseudocode");
        assert!(webdev.contains("Pseudo Code"));
        assert!(webdev.contains("```pseudocode"));
    }

    #[test]
    fn resolve_system_prompt_appends_candidate_context_when_present() {
        let out = resolve_system_prompt(
            None,
            "behavioral",
            "python",
            Some("Built distributed Rust audio engine"),
        );
        assert!(out.contains("STAR"));
        assert!(out.contains("Built distributed Rust audio engine"));
        assert!(out.contains("NEVER write `#`, `//`"));
    }

    #[test]
    fn sanitize_skill_id_rejects_empty_or_punctuation_only_ids() {
        assert_eq!(sanitize_skill_id("custom").unwrap(), "custom");
        assert_eq!(sanitize_skill_id("../custom_1-a").unwrap(), "custom_1-a");
        assert!(sanitize_skill_id("").is_err());
        assert!(sanitize_skill_id("../..").is_err());
    }

    #[test]
    fn save_and_load_custom_skill_round_trip_and_clear_removes_file() {
        let dir = std::env::temp_dir().join("opencluely-custom-skill-test");
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(load_custom_skill_in_dir(&dir, "custom").unwrap(), "");

        let path = save_custom_skill_in_dir(&dir, "custom", "Always answer in concise bullets.")
            .expect("save custom skill");
        assert!(path.is_file());
        assert_eq!(
            load_custom_skill_in_dir(&dir, "custom").unwrap(),
            "Always answer in concise bullets."
        );

        save_custom_skill_in_dir(&dir, "custom", "   ").expect("clear custom skill");
        assert!(!path.exists());
        assert_eq!(load_custom_skill_in_dir(&dir, "custom").unwrap(), "");

        let _ = fs::remove_dir_all(&dir);
    }
}
