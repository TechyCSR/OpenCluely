use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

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
        .map(|dir| dir.join("skills").join(format!("{skill_id}.md")))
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

/// A prompt file in the skills folder, offered as a mode in the skill menu.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SkillFile {
    pub id: String,
    pub name: String,
}

/// Every `<id>.md` in `dir` (any case of `.md`), named by its first line when that is a `# Title`
/// heading, else by its id. Lets users add a mode by dropping a Markdown file, without a rebuild.
/// Empty files are left out, as `resolve_system_prompt` ignores them.
pub fn list_skill_files(dir: &Path) -> Vec<SkillFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<SkillFile> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.to_str()?.eq_ignore_ascii_case("md") {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_string();
            if !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return None;
            }
            let text = fs::read_to_string(&path).ok()?;
            // Notepad saves UTF-8 with a BOM, which would hide the `# ` of the title.
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            if text.trim().is_empty() {
                return None;
            }
            let name = text
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("# "))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&id)
                .to_string();
            Some(SkillFile { id, name })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

pub fn save_custom_skill(
    app: &AppHandle,
    skill_id: &str,
    markdown: &str,
) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config dir: {e}"))?
        .join("skills");
    fs::create_dir_all(&dir).map_err(|e| format!("failed creating skills dir: {e}"))?;
    let safe_id: String = skill_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let path = dir.join(format!("{safe_id}.md"));
    fs::write(&path, markdown).map_err(|e| format!("failed writing custom skill: {e}"))?;
    Ok(path)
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
    fn list_skill_files_names_modes_by_heading_or_id() {
        let dir = std::env::temp_dir().join(format!("opencluely_skills_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("job_search.md"),
            "# Job interview\n\nAnswer as me.",
        )
        .unwrap();
        fs::write(dir.join("plain.md"), "No heading here.").unwrap();
        fs::write(dir.join("Notepad.MD"), "\u{feff}# Saved by Notepad\n\nHi.").unwrap();
        fs::write(dir.join("empty.md"), " \r\n\t\n").unwrap();
        fs::write(dir.join("notes.txt"), "# Not a mode").unwrap();
        fs::write(dir.join("bad name.md"), "# Unsafe id").unwrap();
        let files = list_skill_files(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files,
            vec![
                SkillFile {
                    id: "job_search".into(),
                    name: "Job interview".into()
                },
                SkillFile {
                    id: "Notepad".into(),
                    name: "Saved by Notepad".into()
                },
                SkillFile {
                    id: "plain".into(),
                    name: "plain".into()
                },
            ]
        );
        assert!(list_skill_files(&dir).is_empty());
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
}
