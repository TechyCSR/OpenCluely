const REASONING_TAGS: [&str; 4] = ["think", "thinking", "reasoning", "thought"];

/// Byte/char-safe streaming `<think>` / `<reasoning>` tag stripper across chunk boundaries.
#[derive(Default)]
pub struct StreamSanitizer {
    buffer: String,
    active_tag: Option<&'static str>,
}

impl StreamSanitizer {
    pub fn push(&mut self, chunk: &str) -> String {
        self.buffer.push_str(chunk);
        let mut visible = String::new();

        while !self.buffer.is_empty() {
            if let Some(tag) = self.active_tag {
                let close_token = format!("</{tag}>");
                let lower = self.buffer.to_ascii_lowercase();
                if let Some(idx) = lower.find(&close_token) {
                    let drop_until = idx + close_token.len();
                    self.buffer.drain(..drop_until);
                    self.active_tag = None;
                    continue;
                }
                let keep_tail = close_token.len().saturating_sub(1);
                if self.buffer.len() > keep_tail {
                    let mut drain_to = self.buffer.len() - keep_tail;
                    while !self.buffer.is_char_boundary(drain_to) {
                        drain_to -= 1;
                    }
                    self.buffer.drain(..drain_to);
                }
                break;
            }

            let Some(lt_idx) = self.buffer.find('<') else {
                visible.push_str(&self.buffer);
                self.buffer.clear();
                break;
            };

            if lt_idx > 0 {
                visible.push_str(&self.buffer[..lt_idx]);
                self.buffer.drain(..lt_idx);
            }

            let lower = self.buffer.to_ascii_lowercase();
            if let Some(matched) = REASONING_TAGS.iter().copied().find(|tag| {
                lower.starts_with(&format!("<{tag}>")) || lower.starts_with(&format!("<{tag} "))
            }) {
                if let Some(end_idx) = self.buffer.find('>') {
                    self.buffer.drain(..=end_idx);
                    self.active_tag = Some(matched);
                    continue;
                }
                break;
            }

            let maybe_prefix = REASONING_TAGS.iter().any(|tag| {
                let open_plain = format!("<{tag}>");
                let open_attr = format!("<{tag} ");
                open_plain.starts_with(&lower) || open_attr.starts_with(&lower)
            });

            if maybe_prefix && self.buffer.len() < 16 {
                break;
            }

            visible.push('<');
            self.buffer.drain(..1);
        }

        visible
    }

    pub fn flush(&mut self) -> String {
        if self.active_tag.take().is_some() {
            self.buffer.clear();
            return String::new();
        }
        std::mem::take(&mut self.buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_split_think_tags_across_single_byte_chunks() {
        let mut sanitizer = StreamSanitizer::default();
        let raw = "<think>draft O(n^2)\nrefine O(n)</think>Use two pointers in `O(n)`.";
        let mut out = String::new();
        for ch in raw.chars() {
            let mut buf = [0u8; 4];
            out.push_str(&sanitizer.push(ch.encode_utf8(&mut buf)));
        }
        out.push_str(&sanitizer.flush());
        assert_eq!(out, "Use two pointers in `O(n)`.");
    }

    #[test]
    fn keeps_multibyte_utf8_and_comparison_operators() {
        let mut sanitizer = StreamSanitizer::default();
        let raw = "<reasoning>hidden 🤔 notes</reasoning>Result: a < b -> O(n)";
        let mut out = sanitizer.push(raw);
        out.push_str(&sanitizer.flush());
        assert_eq!(out, "Result: a < b -> O(n)");
    }
}
