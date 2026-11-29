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
    paused_flag: Arc<AtomicBool>,
    active_flag: Arc<AtomicBool>,
}

impl WindowsKeyTyper {
    pub fn reset(&self) {
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.active_flag.store(true, Ordering::SeqCst);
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
    pub fn type_text_with_progress<F>(
        &self,
        text: &str,
        options: &TyperOptions,
        mut on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        self.reset();
        let prepared = prepare_typer_text(text, options.trim_auto_indent);
        let total = prepared.chars().count();
        if total == 0 {
            self.active_flag.store(false, Ordering::SeqCst);
            self.paused_flag.store(false, Ordering::SeqCst);
            return Err("Code snippet is empty — nothing to auto-type.".to_string());
        }
        let wpm = options.wpm.clamp(30, 220) as u64;
        // ~5 chars per word -> base delay in milliseconds per character.
        let base_delay_ms = (60_000 / (wpm * 5)).max(8);

        on_progress("typing", 0, total);

        for (idx, ch) in prepared.chars().enumerate() {
            if self.is_aborted() {
                self.active_flag.store(false, Ordering::SeqCst);
                self.paused_flag.store(false, Ordering::SeqCst);
                on_progress("cancelled", idx, total);
                return Err("Auto-typing stopped".to_string());
            }

            if self.paused_flag.load(Ordering::Acquire) {
                on_progress("paused", idx, total);
                while self.paused_flag.load(Ordering::Acquire) {
                    if self.is_aborted() {
                        self.active_flag.store(false, Ordering::SeqCst);
                        self.paused_flag.store(false, Ordering::SeqCst);
                        on_progress("cancelled", idx, total);
                        return Err("Auto-typing stopped".to_string());
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                on_progress("typing", idx, total);
            }

            let step_res = if ch == '\n' {
                Self::send_enter()
            } else {
                let mut utf16 = [0u16; 2];
                let mut err = Ok(());
                for &unit in ch.encode_utf16(&mut utf16).iter() {
                    if let Err(e) = Self::send_unicode_unit(unit) {
                        err = Err(e);
                        break;
                    }
                }
                err
            };
            if let Err(_e) = step_res {
                self.active_flag.store(false, Ordering::SeqCst);
                self.paused_flag.store(false, Ordering::SeqCst);
                on_progress("cancelled", idx, total);
                return Err(
                    "Auto-type blocked by focused window (such as an Administrator window) or lost cursor focus. Click inside your editor and try again."
                        .to_string(),
                );
            }
            on_progress("typing", idx + 1, total);
            if ch == '\n' {
                thread::sleep(Duration::from_millis(base_delay_ms * 2));
                continue;
            }

            // Deterministic pseudo-jitter avoids fixed robotic cadence without RNG syscall churn.
            let jitter = ((idx as u64 * 17 + u64::from(ch as u32)) % 25) as i64 - 10;
            let delay = (base_delay_ms as i64 + jitter).max(6) as u64;
            thread::sleep(Duration::from_millis(delay));
        }

        self.active_flag.store(false, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        on_progress("done", total, total);
        Ok(())
    }
}

impl KeyTyper for WindowsKeyTyper {
    fn type_text(&self, text: &str, options: &TyperOptions) -> Result<(), String> {
        self.type_text_with_progress(text, options, |_, _, _| {})
    }

    fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.active_flag.store(false, Ordering::SeqCst);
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

    #[test]
    fn pause_resume_and_cancel_update_typer_flags_cleanly() {
        let typer = WindowsKeyTyper::default();
        typer.reset();
        assert!(typer.is_active());
        assert!(!typer.is_paused());

        typer.pause();
        assert!(typer.is_paused());

        typer.resume();
        assert!(!typer.is_paused());

        typer.cancel();
        assert!(!typer.is_active());
        assert!(!typer.is_paused());
    }
}
