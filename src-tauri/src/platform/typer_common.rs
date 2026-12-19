use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// How often the typer checks Esc and modifier keys while it waits.
pub const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Normalizes CRLF line endings while preserving every line's exact leading indentation.
pub fn prepare_typer_text(raw: &str, _trim_auto_indent: bool) -> String {
    raw.replace("\r\n", "\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TyperStep {
    Char(char),
    Newline {
        indent: String,
    },
    /// An opening bracket that ends its line, so its closer comes on a later line.
    BlockOpen(char),
}

/// The closer of a bracket that editors close by themselves.
pub fn closing_bracket(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// Pushes the characters of one line. An opening bracket that is the last non-blank character
/// becomes a `BlockOpen` step.
fn push_line_chars(steps: &mut Vec<TyperStep>, content: &str) {
    let last_non_blank = content
        .char_indices()
        .rev()
        .find(|&(_, c)| c != ' ' && c != '\t')
        .map(|(i, _)| i);
    for (i, ch) in content.char_indices() {
        if Some(i) == last_non_blank && closing_bracket(ch).is_some() {
            steps.push(TyperStep::BlockOpen(ch));
        } else {
            steps.push(TyperStep::Char(ch));
        }
    }
}

/// Tokenizes code into characters and atomic `Newline { indent }` steps so indentation stays exact across all languages.
pub fn build_typer_steps(raw: &str) -> Vec<TyperStep> {
    let normalized = prepare_typer_text(raw, false);
    let mut lines = normalized.split('\n');
    let mut steps = Vec::new();

    if let Some(first) = lines.next() {
        push_line_chars(&mut steps, first);
    }

    for line in lines {
        let indent_end = line.find(|c| c != ' ' && c != '\t').unwrap_or(line.len());
        let indent = line[..indent_end].to_string();
        steps.push(TyperStep::Newline { indent });
        push_line_chars(&mut steps, &line[indent_end..]);
    }

    steps
}

/// Shared lock-free generation/cancel/pause state machine used by platform KeyTyper implementations.
#[derive(Clone, Default)]
pub struct TyperFlags {
    pub cancel_flag: Arc<AtomicBool>,
    pub paused_flag: Arc<AtomicBool>,
    pub active_flag: Arc<AtomicBool>,
    pub skip_countdown_flag: Arc<AtomicBool>,
    pub session_gen: Arc<AtomicU64>,
}

impl TyperFlags {
    pub fn reset(&self) -> u64 {
        let generation = self
            .session_gen
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.skip_countdown_flag.store(false, Ordering::SeqCst);
        self.active_flag.store(true, Ordering::SeqCst);
        generation
    }

    pub fn current_generation(&self) -> u64 {
        self.session_gen.load(Ordering::Acquire)
    }

    pub fn finish(&self) {
        self.active_flag.store(false, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.skip_countdown_flag.store(false, Ordering::SeqCst);
    }

    pub fn finish_if_gen(&self, expected_gen: u64) {
        if self.session_gen.load(Ordering::Acquire) == expected_gen {
            self.finish();
        }
    }

    pub fn skip_countdown(&self) {
        if self.active_flag.load(Ordering::Acquire) {
            self.skip_countdown_flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn should_skip_countdown(&self) -> bool {
        self.skip_countdown_flag.load(Ordering::Acquire)
    }

    pub fn pause(&self) {
        if self.active_flag.load(Ordering::Acquire) {
            self.paused_flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn resume(&self) {
        self.paused_flag.store(false, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused_flag.load(Ordering::Acquire)
    }

    pub fn is_active(&self) -> bool {
        self.active_flag.load(Ordering::Acquire)
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.skip_countdown_flag.store(false, Ordering::SeqCst);
        self.active_flag.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_typer_steps_preserves_python_indentation_and_dedents() {
        let python = "class Solution:\n    def f(self):\n        if a:\n            return 1\n        return 0";
        let steps = build_typer_steps(python);
        let newlines: Vec<String> = steps
            .iter()
            .filter_map(|s| match s {
                TyperStep::Newline { indent } => Some(indent.clone()),
                TyperStep::Char(_) | TyperStep::BlockOpen(_) => None,
            })
            .collect();
        assert_eq!(
            newlines,
            vec!["    ", "        ", "            ", "        "]
        );
    }

    #[test]
    fn build_typer_steps_marks_block_openers_at_line_end() {
        let steps = build_typer_steps("if (a && b) {\n    return [1, 2];\n}");
        assert!(steps.contains(&TyperStep::BlockOpen('{')));
        assert!(!steps.contains(&TyperStep::BlockOpen('(')));
        assert!(!steps.contains(&TyperStep::BlockOpen('[')));
    }

    #[test]
    fn prepare_typer_text_normalizes_crlf_without_stripping_indent() {
        let code = "fn solve() {\r\n    return;\r\n}";
        assert_eq!(
            prepare_typer_text(code, true),
            "fn solve() {\n    return;\n}"
        );
        assert_eq!(
            prepare_typer_text(code, false),
            "fn solve() {\n    return;\n}"
        );
    }

    #[test]
    fn typer_flags_state_transitions_work() {
        let flags = TyperFlags::default();
        flags.reset();
        assert!(flags.is_active());
        assert!(!flags.is_paused());
        flags.pause();
        assert!(flags.is_paused());
        flags.resume();
        assert!(!flags.is_paused());
        flags.skip_countdown();
        assert!(flags.should_skip_countdown());
        flags.cancel();
        assert!(!flags.is_active());
        assert!(!flags.is_paused());
        assert!(!flags.should_skip_countdown());
    }
}
