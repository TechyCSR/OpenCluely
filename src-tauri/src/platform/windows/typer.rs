use crate::platform::traits::{KeyTyper, TyperOptions};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_ESCAPE, VK_RETURN,
};

/// Prepares source code for IDE typing, optionally trimming leading spaces after newlines to let IDEs auto-indent.
pub fn prepare_typer_text(raw: &str, trim_auto_indent: bool) -> String {
    let normalized = raw.replace("\r\n", "\n");
    if !trim_auto_indent {
        return normalized;
    }
    normalized
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Default)]
pub struct WindowsKeyTyper {
    cancel_flag: Arc<AtomicBool>,
}

impl WindowsKeyTyper {
    pub fn reset(&self) {
        self.cancel_flag.store(false, Ordering::SeqCst);
    }

    fn is_aborted(&self) -> bool {
        if self.cancel_flag.load(Ordering::Acquire) {
            return true;
        }
        let esc_down = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
        if esc_down {
            self.cancel_flag.store(true, Ordering::SeqCst);
        }
        esc_down
    }

    fn send_unicode_unit(unit: u16) -> Result<(), String> {
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32) };
        if sent != 2 {
            return Err("SendInput failed for unicode character".to_string());
        }
        Ok(())
    }

    fn send_enter() -> Result<(), String> {
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_RETURN,
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_RETURN,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32) };
        if sent != 2 {
            return Err("SendInput failed for Enter key".to_string());
        }
        Ok(())
    }
}

impl KeyTyper for WindowsKeyTyper {
    fn type_text(&self, text: &str, options: &TyperOptions) -> Result<(), String> {
        self.reset();
        let prepared = prepare_typer_text(text, options.trim_auto_indent);
        let wpm = options.wpm.clamp(30, 220) as u64;
        // ~5 chars per word -> base delay in milliseconds per character.
        let base_delay_ms = (60_000 / (wpm * 5)).max(8);

        for (idx, ch) in prepared.chars().enumerate() {
            if self.is_aborted() {
                return Err("Auto-typing cancelled (Esc pressed)".to_string());
            }

            if ch == '\n' {
                Self::send_enter()?;
                thread::sleep(Duration::from_millis(base_delay_ms * 2));
                continue;
            }

            let mut utf16 = [0u16; 2];
            for &unit in ch.encode_utf16(&mut utf16).iter() {
                Self::send_unicode_unit(unit)?;
            }

            // Deterministic pseudo-jitter avoids fixed robotic cadence without RNG syscall churn.
            let jitter = ((idx as u64 * 17 + u64::from(ch as u32)) % 25) as i64 - 10;
            let delay = (base_delay_ms as i64 + jitter).max(6) as u64;
            thread::sleep(Duration::from_millis(delay));
        }

        Ok(())
    }

    fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_typer_text_trims_indentation_only_when_requested() {
        let code = "fn solve() {\n    return;\n}";
        assert_eq!(prepare_typer_text(code, true), "fn solve() {\nreturn;\n}");
        assert_eq!(prepare_typer_text(code, false), code);
    }
}
