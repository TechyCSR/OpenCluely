//! Live conversation transcript memory, question-intent detection, and teleprompter prompt builder.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MAX_DIALOGUE_TURNS: usize = 20;
const SAME_SPEAKER_MERGE_WINDOW_MS: u64 = 1800;
const MAX_OCR_CONTEXT_CHARS: usize = 1200;

/// Sentinel emitted cleanly by live models when an interviewer turn is filler/chatter.
pub const IDLE_SENTINEL: &str = "[IDLE]";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DialogueTurn {
    pub id: String,
    pub speaker: String,
    pub text: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Default)]
pub struct DialogueBuffer {
    turns: VecDeque<DialogueTurn>,
}

impl DialogueBuffer {
    /// Adds a finalized utterance and merges adjacent fragments from the same speaker within 1.8 s.
    pub fn push_final_turn(
        &mut self,
        id: String,
        speaker: &str,
        text: &str,
        timestamp_ms: u64,
    ) -> Option<DialogueTurn> {
        let clean = text.trim();
        if clean.is_empty() {
            return None;
        }
        if let Some(last) = self.turns.back_mut()
            && last.speaker == speaker
            && timestamp_ms.saturating_sub(last.timestamp_ms) <= SAME_SPEAKER_MERGE_WINDOW_MS
        {
            if !last.text.ends_with(' ') {
                last.text.push(' ');
            }
            last.text.push_str(clean);
            last.timestamp_ms = timestamp_ms;
            return Some(last.clone());
        }
        let turn = DialogueTurn {
            id,
            speaker: speaker.to_string(),
            text: clean.to_string(),
            timestamp_ms,
        };
        self.turns.push_back(turn.clone());
        while self.turns.len() > MAX_DIALOGUE_TURNS {
            self.turns.pop_front();
        }
        Some(turn)
    }

    pub fn snapshot(&self) -> Vec<DialogueTurn> {
        self.turns.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.turns.clear();
    }
}

/// Fast local Intent Gate: avoids triggering live auto-answers on casual chatter or backchannels.
pub fn should_auto_answer_interviewer_turn(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let normalized = normalize_for_match(trimmed);
    if normalized.is_empty() {
        return false;
    }

    const FILLER_EXACT: &[&str] = &[
        "ok",
        "okay",
        "alright",
        "all right",
        "sure",
        "yeah",
        "yes",
        "yep",
        "no",
        "nope",
        "right",
        "cool",
        "nice",
        "great",
        "awesome",
        "good",
        "sounds good",
        "makes sense",
        "got it",
        "i see",
        "thank you",
        "thanks",
        "thanks so much",
        "hello",
        "hi",
        "hey",
        "hey there",
        "good morning",
        "good afternoon",
        "good evening",
        "hold on",
        "one second",
        "just a second",
        "give me a second",
        "give me a moment",
        "let me check",
        "let me share my screen",
        "can you hear me",
        "am i audible",
        "can you see my screen",
        "nice to meet you",
        "welcome",
    ];
    if FILLER_EXACT.contains(&normalized.as_str()) {
        return false;
    }

    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let has_question_mark = trimmed.contains('?');
    if words.len() <= 2 && !has_question_mark {
        return false;
    }
    if has_question_mark && words.len() >= 3 {
        return true;
    }

    const INTERROGATIVE_OR_PROMPT_PHRASES: &[&str] = &[
        "what ",
        "why ",
        "how ",
        "when ",
        "where ",
        "which ",
        "who ",
        "can you ",
        "could you ",
        "would you ",
        "will you ",
        "do you ",
        "did you ",
        "have you ",
        "are you ",
        "tell me ",
        "walk me ",
        "talk me ",
        "explain ",
        "describe ",
        "compare ",
        "contrast ",
        "design ",
        "implement ",
        "write ",
        "build ",
        "optimize ",
        "debug ",
        "fix ",
        "refactor ",
        "suppose ",
        "imagine ",
        "given ",
        "assume ",
        "give me ",
        "share an example",
        "difference between",
        "tradeoff",
        "trade-off",
        "complexity",
    ];
    if words.len() >= 4
        && INTERROGATIVE_OR_PROMPT_PHRASES.iter().any(|prefix| {
            normalized.starts_with(prefix) || normalized.contains(&format!(" {prefix}"))
        })
    {
        return true;
    }

    // Long descriptive prompts (e.g. problem statements spoken cleanly without '?').
    words.len() >= 8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtteranceCompleteness {
    CompleteQuestion,
    Statement,
    IncompleteTrailing,
}

/// Classifies an utterance's grammatical readiness so endpointing can fire sub-second on finished
/// questions while holding longer during mid-thought hesitations ("because...", "and...").
pub fn classify_utterance_completeness(raw: &str) -> UtteranceCompleteness {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return UtteranceCompleteness::IncompleteTrailing;
    }

    if trimmed.ends_with(',')
        || trimmed.ends_with(';')
        || trimmed.ends_with(':')
        || trimmed.ends_with('-')
        || trimmed.ends_with("...")
    {
        return UtteranceCompleteness::IncompleteTrailing;
    }

    let normalized = normalize_for_match(trimmed);
    let words: Vec<&str> = normalized.split_whitespace().collect();
    if words.len() < 3 {
        return UtteranceCompleteness::IncompleteTrailing;
    }

    if let Some(&last) = words.last() {
        const TRAILING_CONNECTORS: &[&str] = &[
            "and", "or", "but", "so", "because", "since", "although", "though", "that", "which",
            "who", "where", "when", "while", "with", "for", "to", "of", "in", "on", "at", "by",
            "from", "about", "like", "uh", "um", "er", "erm", "well", "if",
        ];
        if !trimmed.ends_with('?') && TRAILING_CONNECTORS.contains(&last) {
            return UtteranceCompleteness::IncompleteTrailing;
        }
    }

    if should_auto_answer_interviewer_turn(trimmed) && (trimmed.ends_with('?') || words.len() >= 5)
    {
        return UtteranceCompleteness::CompleteQuestion;
    }

    UtteranceCompleteness::Statement
}

/// True when a finalized turn matches an already-triggered speculative question closely enough
/// to keep streaming the active response instead of restarting it.
pub fn matches_speculative_question(speculative: &str, final_text: &str) -> bool {
    let a = normalize_for_match(speculative);
    let b = normalize_for_match(final_text);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let a_words: Vec<&str> = a.split_whitespace().collect();
    let b_words: Vec<&str> = b.split_whitespace().collect();
    a_words.len().abs_diff(b_words.len()) <= 1 && (b.starts_with(&a) || a.starts_with(&b))
}

/// True when the spoken question clearly refers to code, diagrams, or text currently visible on screen.
pub fn mentions_screen_context(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    [
        "screen",
        "on the",
        "this code",
        "this function",
        "this query",
        "this line",
        "line ",
        "bug here",
        "look at",
        "editor",
        "output",
        "diagram",
        "above",
        "below",
        "snippet",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Returns true when the model's opening text signals `[IDLE]` so the UI suppresses committing a blank turn.
pub fn is_idle_sentinel(text: &str) -> bool {
    let clean = text.trim();
    clean.eq_ignore_ascii_case(IDLE_SENTINEL)
        || clean.to_ascii_uppercase().starts_with(IDLE_SENTINEL)
}

/// Formats recent two-speaker dialogue + optional OCR context + speakable teleprompter instructions.
pub fn build_auto_answer_prompt(
    turns: &[DialogueTurn],
    latest_question: &str,
    ocr_context: Option<&str>,
    teleprompter_style: bool,
) -> String {
    let mut out = String::from("Live conversation transcript (most recent turns):\n");
    let start = turns.len().saturating_sub(12);
    for turn in &turns[start..] {
        let label = if turn.speaker == "you" {
            "Candidate"
        } else {
            "Interviewer"
        };
        out.push('[');
        out.push_str(label);
        out.push_str("]: ");
        out.push_str(turn.text.trim());
        out.push('\n');
    }

    if let Some(ocr) = ocr_context.map(str::trim).filter(|s| !s.is_empty()) {
        let snippet: String = ocr.chars().take(MAX_OCR_CONTEXT_CHARS).collect();
        out.push_str("\nVisible Screen Context (local OCR):\n");
        out.push_str(&snippet);
        out.push('\n');
    }

    out.push_str("\nLatest Interviewer Turn:\n");
    out.push_str(latest_question.trim());
    out.push_str("\n\nInstructions:\n");
    out.push_str(
        "- If this interviewer turn is purely greetings, filler, or acknowledgment rather than a real question or task, reply with exactly `[IDLE]` and nothing else.\n",
    );
    out.push_str(
        "- Answer directly in natural first person as the candidate, drawing authentic project names, architecture choices, metrics, and role terminology from Candidate Context when relevant, without fabricating claims.\n",
    );
    out.push_str(
        "- Notice what `[Candidate]` already stated in recent turns and avoid repeating it; address what the interviewer just asked.\n",
    );
    if teleprompter_style {
        out.push_str(
            "- Respond in Live Teleprompter format: lead immediately with ONE natural spoken first-person sentence the candidate can say out loud right away, then 2 to 4 concise bold-lead bullets (under 12 words each). Include fenced code only when coding is asked.\n",
        );
    }
    out
}

fn normalize_for_match(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c.is_whitespace() || c == '-' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intent_gate_filters_filler_and_accepts_real_questions() {
        for skip in [
            "okay",
            "Sounds good.",
            "Can you hear me?",
            "Hold on one second",
            "Thank you!",
            "Sure",
            "Let me share my screen",
        ] {
            assert!(
                !should_auto_answer_interviewer_turn(skip),
                "filler `{skip}` should not trigger auto-answer"
            );
        }

        for ask in [
            "How would you design a rate limiter?",
            "Walk me through your recent Rust service architecture.",
            "Explain the difference between Mutex and RwLock",
            "Given an array of integers find two indices that sum to target",
            "Why did you choose PostgreSQL over DynamoDB for that project?",
        ] {
            assert!(
                should_auto_answer_interviewer_turn(ask),
                "question `{ask}` should trigger auto-answer"
            );
        }
    }

    #[test]
    fn dialogue_buffer_merges_same_speaker_pause_and_keeps_interleaved_turns() {
        let mut buf = DialogueBuffer::default();
        let t1 = buf
            .push_final_turn("1".into(), "interviewer", "How would you", 1000)
            .unwrap();
        assert_eq!(t1.text, "How would you");

        // Short pause within 1.8s merges cleanly into the same interviewer turn.
        let t1_merged = buf
            .push_final_turn("2".into(), "interviewer", "scale Postgres reads?", 2200)
            .unwrap();
        assert_eq!(t1_merged.text, "How would you scale Postgres reads?");
        assert_eq!(buf.snapshot().len(), 1);

        // Candidate turn starts cleanly as separate turn.
        buf.push_final_turn("3".into(), "you", "I would add read replicas.", 3000);
        assert_eq!(buf.snapshot().len(), 2);

        // Interviewer follow-up after candidate stays separate too.
        buf.push_final_turn(
            "4".into(),
            "interviewer",
            "What about replication lag?",
            3500,
        );
        let snap = buf.snapshot();
        assert_eq!(snap.len(), 3);
        let prompt = build_auto_answer_prompt(&snap, "What about replication lag?", None, true);
        assert!(prompt.contains("[Candidate]: I would add read replicas."));
        assert!(prompt.contains("[IDLE]"));
    }

    #[test]
    fn idle_sentinel_detection_matches_cleanly() {
        assert!(is_idle_sentinel("[IDLE]"));
        assert!(is_idle_sentinel("  [idle] "));
        assert!(!is_idle_sentinel("I would shard by tenant ID."));
    }

    #[test]
    fn completeness_classifier_holds_trailing_connectors_and_fast_tracks_questions() {
        assert_eq!(
            classify_utterance_completeness("How would you design a rate limiter?"),
            UtteranceCompleteness::CompleteQuestion
        );
        assert_eq!(
            classify_utterance_completeness("Walk me through how you sharded your database"),
            UtteranceCompleteness::CompleteQuestion
        );
        assert_eq!(
            classify_utterance_completeness("Tell me about a time you handled an outage because"),
            UtteranceCompleteness::IncompleteTrailing
        );
        assert_eq!(
            classify_utterance_completeness("Can you explain the trade-offs,"),
            UtteranceCompleteness::IncompleteTrailing
        );
        assert!(matches_speculative_question(
            "How would you design a rate limiter",
            "How would you design a rate limiter please?"
        ));
        assert!(!matches_speculative_question(
            "How would you design a rate limiter",
            "How would you design a rate limiter for 10 million multi-tenant users with Redis Lua?"
        ));
    }
}
