use crate::ai::providers::ChatMessage;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

const MAX_HISTORY_MESSAGES: usize = 30;
const MAX_TITLE_CHARS: usize = 42;
/// Longest user text kept for history replay. A screen OCR or a problem statement fits; a big
/// dropped file keeps only its start, so follow-up requests stay small.
pub const MAX_REPLAY_PROMPT_CHARS: usize = 6_000;
const SCREENSHOT_NOTE: &str =
    "[A screenshot was attached to this message. It is not kept in the chat history.]";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAnswerEntry {
    pub id: String,
    /// Short preview shown in the deck.
    pub prompt: String,
    /// The user text sent to the model, replayed as history in follow-ups. Empty in old files.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_prompt: String,
    pub source: String,
    pub skill_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_elapsed_ms: Option<u64>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSession {
    pub id: String,
    pub title: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub entries: Vec<StoredAnswerEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStore {
    pub sessions: Vec<ChatSession>,
    pub active_session_id: String,
}

impl Default for ChatStore {
    fn default() -> Self {
        let initial = new_blank_session(1, now_ms());
        let id = initial.id.clone();
        Self {
            sessions: vec![initial],
            active_session_id: id,
        }
    }
}

impl ChatStore {
    pub fn ensure_valid(&mut self) {
        if self.sessions.is_empty() {
            let fresh = new_blank_session(1, now_ms());
            self.active_session_id = fresh.id.clone();
            self.sessions.push(fresh);
            return;
        }
        if !self.sessions.iter().any(|s| s.id == self.active_session_id) {
            self.active_session_id = self.sessions[self.sessions.len() - 1].id.clone();
        }
    }

    pub fn create_session(&mut self) -> &ChatSession {
        let ts = now_ms();
        let next_num = self.next_chat_number();
        let mut session = new_blank_session(next_num, ts);
        let mut bump = 0;
        while self.sessions.iter().any(|s| s.id == session.id) {
            bump += 1;
            session.id = format!("chat-{ts}-{next_num}-{bump}");
        }
        self.active_session_id = session.id.clone();
        self.sessions.push(session);
        self.sessions.last().expect("just pushed session")
    }

    pub fn select_session(&mut self, session_id: &str) -> Result<(), String> {
        if self.sessions.iter().any(|s| s.id == session_id) {
            self.active_session_id = session_id.to_string();
            Ok(())
        } else {
            Err(format!("Chat session `{session_id}` not found"))
        }
    }

    pub fn delete_session(&mut self, session_id: &str) -> Result<(), String> {
        let idx = self
            .sessions
            .iter()
            .position(|s| s.id == session_id)
            .ok_or_else(|| format!("Chat session `{session_id}` not found"))?;
        self.sessions.remove(idx);

        if self.sessions.is_empty() {
            let fresh = new_blank_session(1, now_ms());
            self.active_session_id = fresh.id.clone();
            self.sessions.push(fresh);
        } else if self.active_session_id == session_id {
            let next_idx = idx.min(self.sessions.len() - 1);
            self.active_session_id = self.sessions[next_idx].id.clone();
        }
        Ok(())
    }

    pub fn upsert_entry_init(&mut self, session_id: &str, entry: StoredAnswerEntry) {
        let target_id = if self.sessions.iter().any(|s| s.id == session_id) {
            session_id.to_string()
        } else {
            self.ensure_valid();
            self.active_session_id.clone()
        };

        if let Some(session) = self.sessions.iter_mut().find(|s| s.id == target_id) {
            session.updated_at = now_ms();
            let prompt_trimmed = entry.prompt.trim();
            let is_loading_placeholder = prompt_trimmed.starts_with("Capturing ")
                || prompt_trimmed.starts_with("Reading dropped file");
            let has_default_title = session.title.starts_with("Chat ") || session.title == "Chat";
            if !prompt_trimmed.is_empty()
                && !is_loading_placeholder
                && (session.entries.is_empty() || has_default_title)
            {
                session.title = derive_title(&entry.prompt, &session.title);
            }
            if let Some(existing) = session.entries.iter_mut().find(|e| e.id == entry.id) {
                existing.prompt = entry.prompt;
                existing.model_prompt = entry.model_prompt;
                existing.source = entry.source;
                existing.skill_id = entry.skill_id;
                existing.ocr_elapsed_ms = entry.ocr_elapsed_ms.or(existing.ocr_elapsed_ms);
                existing.streaming = true;
                existing.error = None;
            } else {
                session.entries.push(entry);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finalize_entry(
        &mut self,
        session_id: &str,
        request_id: &str,
        provider: Option<String>,
        model: Option<String>,
        latency_ms: Option<u64>,
        content: Option<String>,
        error: Option<String>,
    ) {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == session_id) else {
            return;
        };
        session.updated_at = now_ms();
        if let Some(entry) = session.entries.iter_mut().find(|e| e.id == request_id) {
            if provider.is_some() {
                entry.provider = provider;
            }
            if model.is_some() {
                entry.model = model;
            }
            if latency_ms.is_some() {
                entry.latency_ms = latency_ms;
            }
            if let Some(text) = content {
                entry.content = text;
            }
            entry.error = error;
            entry.streaming = false;
        }
    }

    pub fn history_messages_for(&self, session_id: &str) -> Vec<ChatMessage> {
        let Some(session) = self.sessions.iter().find(|s| s.id == session_id) else {
            return Vec::new();
        };
        let mut msgs = Vec::new();
        for entry in &session.entries {
            // Old entries have no model_prompt; their preview is the best text left.
            let user_text = if entry.model_prompt.trim().is_empty() {
                entry.prompt.trim()
            } else {
                entry.model_prompt.trim()
            };
            // Providers reject empty messages (Anthropic answers HTTP 400), so a turn without
            // user text is skipped whole, which keeps the user/assistant order.
            if entry.error.is_some() || entry.content.trim().is_empty() || user_text.is_empty() {
                continue;
            }
            msgs.push(ChatMessage {
                role: "user".to_string(),
                text: user_text.to_string(),
            });
            msgs.push(ChatMessage {
                role: "assistant".to_string(),
                text: entry.content.clone(),
            });
        }
        if msgs.len() > MAX_HISTORY_MESSAGES {
            let excess = msgs.len() - MAX_HISTORY_MESSAGES;
            msgs.drain(..excess);
        }
        msgs
    }

    pub fn active_history_messages(&self) -> Vec<ChatMessage> {
        self.history_messages_for(&self.active_session_id)
    }

    /// Panic clear: removes the active chat and opens a fresh blank one. Other chats stay.
    pub fn reset_active_session(&mut self) {
        let wiped = self.active_session_id.clone();
        // Create first, so that the new chat can never reuse the ID of the wiped chat.
        self.create_session();
        self.sessions.retain(|s| s.id != wiped);
    }

    fn next_chat_number(&self) -> usize {
        let max_num = self
            .sessions
            .iter()
            .filter_map(|s| {
                s.title
                    .strip_prefix("Chat ")
                    .and_then(|n| n.parse::<usize>().ok())
            })
            .max()
            .unwrap_or(0);
        max_num.max(self.sessions.len()) + 1
    }
}

/// Builds the history text of a request: the prompt sent to the model, with a note when a
/// screenshot went with it (the image itself is not kept), cut to MAX_REPLAY_PROMPT_CHARS.
pub fn replay_prompt_text(prompt: &str, had_image: bool) -> String {
    let prompt = prompt.trim();
    let mut text = String::new();
    if had_image {
        text.push_str(SCREENSHOT_NOTE);
        if !prompt.is_empty() {
            text.push_str("\n\n");
        }
    }
    let total = prompt.chars().count();
    if total > MAX_REPLAY_PROMPT_CHARS {
        text.extend(prompt.chars().take(MAX_REPLAY_PROMPT_CHARS));
        text.push_str(&format!(
            "\n[... {} more characters are not kept in the chat history]",
            total - MAX_REPLAY_PROMPT_CHARS
        ));
    } else {
        text.push_str(prompt);
    }
    text
}

fn new_blank_session(index: usize, ts: u64) -> ChatSession {
    ChatSession {
        id: format!("chat-{ts}-{index}"),
        title: format!("Chat {index}"),
        created_at: ts,
        updated_at: ts,
        entries: Vec::new(),
    }
}

fn derive_title(prompt: &str, fallback: &str) -> String {
    let clean: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = clean.to_ascii_lowercase();
    if clean.is_empty()
        || lower.starts_with("capturing ")
        || lower.starts_with("reading dropped file")
    {
        return fallback.to_string();
    }
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= MAX_TITLE_CHARS {
        clean
    } else {
        let mut cut: String = chars[..MAX_TITLE_CHARS.saturating_sub(1)].iter().collect();
        cut.push('…');
        cut
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn chats_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config directory: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed creating config directory: {e}"))?;
    Ok(dir.join("chats.json"))
}

pub fn load_chats(app: &AppHandle) -> ChatStore {
    let Ok(path) = chats_file_path(app) else {
        return ChatStore::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return ChatStore::default();
    };
    let mut store: ChatStore = serde_json::from_str(&raw).unwrap_or_default();
    for session in &mut store.sessions {
        for entry in &mut session.entries {
            entry.streaming = false;
        }
    }
    store.ensure_valid();
    store
}

pub fn save_chats(app: &AppHandle, store: &ChatStore) -> Result<(), String> {
    let path = chats_file_path(app)?;
    let serialized = serde_json::to_string_pretty(store)
        .map_err(|e| format!("failed serializing chats: {e}"))?;
    fs::write(path, serialized).map_err(|e| format!("failed saving chats: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_store_routes_entries_per_selected_session_until_deleted() {
        let mut store = ChatStore::default();
        let first_id = store.active_session_id.clone();

        store.upsert_entry_init(
            &first_id,
            StoredAnswerEntry {
                id: "req-1".into(),
                prompt: "Two Sum in C++".into(),
                model_prompt: String::new(),
                source: "screen".into(),
                skill_id: "dsa".into(),
                provider: Some("gemini".into()),
                model: Some("gemini-2.5-flash".into()),
                latency_ms: Some(410),
                ocr_elapsed_ms: None,
                content: "Use a hash map.".into(),
                streaming: false,
                error: None,
                created_at: 10,
            },
        );
        assert_eq!(store.sessions[0].title, "Two Sum in C++");

        let second_id = store.create_session().id.clone();
        assert_ne!(first_id, second_id);
        assert_eq!(store.active_session_id, second_id);
        assert!(store.active_history_messages().is_empty());

        store.upsert_entry_init(
            &second_id,
            StoredAnswerEntry {
                id: "req-2".into(),
                prompt: "Capturing screen and analyzing...".into(),
                model_prompt: String::new(),
                source: "snip".into(),
                skill_id: "general".into(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms: None,
                content: String::new(),
                streaming: true,
                error: None,
                created_at: 20,
            },
        );
        assert_eq!(store.sessions[1].title, "Chat 2");
        store.upsert_entry_init(
            &second_id,
            StoredAnswerEntry {
                id: "req-2".into(),
                prompt: "Explain React hydration".into(),
                model_prompt: String::new(),
                source: "snip".into(),
                skill_id: "general".into(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms: None,
                content: String::new(),
                streaming: true,
                error: None,
                created_at: 20,
            },
        );
        assert_eq!(store.sessions[1].title, "Explain React hydration");
        store.finalize_entry(
            &second_id,
            "req-2",
            Some("groq".into()),
            Some("llama-3.3-70b".into()),
            Some(320),
            Some("Hydration attaches event handlers.".into()),
            None,
        );

        // Switching back to Chat 1 keeps Chat 1's history isolated from Chat 2.
        store.select_session(&first_id).unwrap();
        let h1 = store.active_history_messages();
        assert_eq!(h1.len(), 2);
        assert_eq!(h1[0].text, "Two Sum in C++");

        // Deleting Chat 2 removes only Chat 2; deleting Chat 1 leaves a clean fresh chat.
        store.delete_session(&second_id).unwrap();
        assert_eq!(store.sessions.len(), 1);
        store.delete_session(&first_id).unwrap();
        assert_eq!(store.sessions.len(), 1);
        assert!(store.sessions[0].entries.is_empty());
    }

    #[test]
    fn reset_active_session_clears_only_the_active_chat() {
        let mut store = ChatStore::default();
        let kept_id = store.active_session_id.clone();
        store.upsert_entry_init(
            &kept_id,
            StoredAnswerEntry {
                id: "req-1".into(),
                prompt: "Two Sum in C++".into(),
                model_prompt: String::new(),
                source: "screen".into(),
                skill_id: "dsa".into(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms: None,
                content: "Use a hash map.".into(),
                streaming: false,
                error: None,
                created_at: 10,
            },
        );
        let wiped_id = store.create_session().id.clone();
        store.upsert_entry_init(
            &wiped_id,
            StoredAnswerEntry {
                id: "req-2".into(),
                prompt: "Explain React hydration".into(),
                model_prompt: String::new(),
                source: "chat".into(),
                skill_id: "general".into(),
                provider: None,
                model: None,
                latency_ms: None,
                ocr_elapsed_ms: None,
                content: "Hydration attaches event handlers.".into(),
                streaming: false,
                error: None,
                created_at: 20,
            },
        );

        store.reset_active_session();

        assert_eq!(store.sessions.len(), 2);
        assert!(store.sessions.iter().all(|s| s.id != wiped_id));
        assert_eq!(store.sessions[0].id, kept_id);
        assert_eq!(store.sessions[0].entries.len(), 1);
        assert_ne!(store.active_session_id, kept_id);
        assert!(store.active_history_messages().is_empty());
    }

    fn answered(id: &str, prompt: &str, model_prompt: &str, content: &str) -> StoredAnswerEntry {
        StoredAnswerEntry {
            id: id.into(),
            prompt: prompt.into(),
            model_prompt: model_prompt.into(),
            source: "screen".into(),
            skill_id: "dsa".into(),
            provider: None,
            model: None,
            latency_ms: None,
            ocr_elapsed_ms: None,
            content: content.into(),
            streaming: false,
            error: None,
            created_at: 1,
        }
    }

    #[test]
    fn history_replays_the_sent_prompt_and_skips_empty_user_turns() {
        let mut store = ChatStore::default();
        let id = store.active_session_id.clone();
        let full_ocr = "Analyze this extracted captured screen content: Given an array of integers nums and an integer target, return indices of the two numbers that add up to target.";
        // OCR fast path: the deck shows a preview, follow-ups replay the full prompt.
        store.upsert_entry_init(
            &id,
            answered("a", "Given an array", full_ocr, "Use a hash map."),
        );
        // Image path with no OCR text: an empty preview must not become an empty message.
        store.upsert_entry_init(&id, answered("b", "", "", "It is a binary tree."));
        // An old entry from before model_prompt existed still replays its preview.
        store.upsert_entry_init(
            &id,
            answered("c", "Explain BFS", "", "BFS visits by level."),
        );

        let history = store.active_history_messages();
        let texts: Vec<&str> = history.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                full_ocr,
                "Use a hash map.",
                "Explain BFS",
                "BFS visits by level."
            ]
        );
        assert!(history.iter().all(|m| !m.text.trim().is_empty()));
        assert_eq!(history[0].role, "user");
        assert_eq!(history[1].role, "assistant");
    }

    #[test]
    fn replay_prompt_text_notes_screenshots_and_cuts_long_prompts() {
        let with_image = replay_prompt_text("Analyze this captured screen.", true);
        assert!(with_image.starts_with(SCREENSHOT_NOTE));
        assert!(with_image.ends_with("Analyze this captured screen."));
        assert_eq!(replay_prompt_text("  ", true), SCREENSHOT_NOTE);
        assert_eq!(replay_prompt_text("  ", false), "");

        let long = "x".repeat(MAX_REPLAY_PROMPT_CHARS + 25);
        let cut = replay_prompt_text(&long, false);
        assert!(cut.starts_with(&"x".repeat(MAX_REPLAY_PROMPT_CHARS)));
        assert!(cut.ends_with("[... 25 more characters are not kept in the chat history]"));
    }

    #[test]
    fn old_chat_files_without_model_prompt_still_load() {
        let raw = r#"{"sessions":[{"id":"chat-1-1","title":"Chat 1","createdAt":1,"updatedAt":1,"entries":[{"id":"r1","prompt":"Two Sum","source":"screen","skillId":"dsa","content":"Use a hash map.","streaming":false,"createdAt":1}]}],"activeSessionId":"chat-1-1"}"#;
        let store: ChatStore = serde_json::from_str(raw).expect("old file");
        assert_eq!(store.sessions[0].entries[0].model_prompt, "");
        assert_eq!(store.active_history_messages()[0].text, "Two Sum");
        // An empty model_prompt is not written back, so the file format stays the same.
        let saved = serde_json::to_string(&store).unwrap();
        assert!(!saved.contains("modelPrompt"));
    }
}
