use crate::platform::macos::permissions::{has_accessibility_access, request_accessibility_access};
use crate::platform::traits::{KeyTyper, TyperOptions};
pub use crate::platform::typer_common::{
    TyperFlags, TyperStep, build_typer_steps, closing_bracket, prepare_typer_text,
};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::Duration;

const OPENCLUELY_INJECTED_TAG: i64 = 0x4F43_4C59;
const VK_LEFT_ARROW: u16 = 123;
const VK_ESCAPE: u16 = 53;
const VK_LEFT_SHIFT: u16 = 56;
const VK_RIGHT_SHIFT: u16 = 60;
const CG_EVENT_SOURCE_HID_SYSTEM_STATE: u32 = 1;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceKeyState(state_id: u32, key: u16) -> bool;
}

static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);
static TAP_SWALLOWED_KEYS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static TAP_SIGNAL_TX: RwLock<Option<mpsc::SyncSender<()>>> = RwLock::new(None);
static TAP_CANCEL_REF: RwLock<Option<Arc<AtomicBool>>> = RwLock::new(None);
static TAP_RUNLOOP: RwLock<Option<CFRunLoop>> = RwLock::new(None);
static TAP_SESSION_LOCK: Mutex<()> = Mutex::new(());

fn mark_key_swallowed(kc: u16, swallowed: bool) {
    let kc = usize::from(kc);
    if kc >= 128 {
        return;
    }
    let idx = kc / 64;
    let bit = 1u64 << (kc % 64);
    if swallowed {
        TAP_SWALLOWED_KEYS[idx].fetch_or(bit, Ordering::SeqCst);
    } else {
        TAP_SWALLOWED_KEYS[idx].fetch_and(!bit, Ordering::SeqCst);
    }
}

fn take_key_swallowed(kc: u16) -> bool {
    let kc = usize::from(kc);
    if kc >= 128 {
        return false;
    }
    let idx = kc / 64;
    let bit = 1u64 << (kc % 64);
    (TAP_SWALLOWED_KEYS[idx].fetch_and(!bit, Ordering::SeqCst) & bit) != 0
}

fn clear_swallowed_keys() {
    for word in &TAP_SWALLOWED_KEYS {
        word.store(0, Ordering::SeqCst);
    }
}

/// Whitelists printable macOS virtual keycodes (letters, digits, punctuation, space, numpad)
/// so navigation/editing keys (Backspace, Return, Tab, Arrows, Delete, F-keys) pass through.
fn is_tap_printable_mac_keycode(kc: u16) -> bool {
    matches!(
        kc,
        0..=35      // ANSI letters, numbers, OEM punctuation (before Return=36)
        | 37..=47   // Remaining ANSI letters and punctuation (L, J, ', K, ;, \, ,, /, N, M, .)
        | 49        // Space
        | 50        // Grave/Backtick
        | 65        // Numpad Decimal
        | 67        // Numpad Multiply
        | 69        // Numpad Plus
        | 75        // Numpad Divide
        | 78        // Numpad Minus
        | 81..=89   // Numpad Equals, 0-7
        | 91..=92   // Numpad 8-9
    )
}

fn stop_active_runloop() {
    if let Ok(mut guard) = TAP_RUNLOOP.write()
        && let Some(rl) = guard.take()
    {
        rl.stop();
    }
}

fn release_physical_shift_macos() {
    let Ok(source) = CGEventSource::new(CGEventSourceStateID::HIDSystemState) else {
        return;
    };
    for vk in [VK_LEFT_SHIFT, VK_RIGHT_SHIFT] {
        if unsafe { CGEventSourceKeyState(CG_EVENT_SOURCE_HID_SYSTEM_STATE, vk) }
            && let Ok(up) = CGEvent::new_keyboard_event(source.clone(), vk, false)
        {
            up.set_flags(CGEventFlags::empty());
            up.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OPENCLUELY_INJECTED_TAG);
            up.post(CGEventTapLocation::HID);
        }
    }
}

fn send_key_with_flags(keycode: u16, flags: CGEventFlags) -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::Private)
        .map_err(|_| "failed creating CGEventSource".to_string())?;
    let down = CGEvent::new_keyboard_event(source.clone(), keycode, true)
        .map_err(|_| "failed creating keydown CGEvent".to_string())?;
    down.set_flags(flags);
    down.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OPENCLUELY_INJECTED_TAG);

    let up = CGEvent::new_keyboard_event(source, keycode, false)
        .map_err(|_| "failed creating keyup CGEvent".to_string())?;
    up.set_flags(flags);
    up.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OPENCLUELY_INJECTED_TAG);

    down.post(CGEventTapLocation::HID);
    up.post(CGEventTapLocation::HID);
    Ok(())
}

/// Maps US-ANSI delimiter characters to real macOS virtual keycodes so Monaco/VS Code
/// `autoClosingOvertype` works natively without leaving duplicate closing brackets/quotes.
fn mac_ansi_delimiter_keycode(ch: char) -> Option<(u16, bool)> {
    match ch {
        '(' => Some((25, true)),  // Shift+9
        ')' => Some((29, true)),  // Shift+0
        '[' => Some((33, false)), // [
        ']' => Some((30, false)), // ]
        '{' => Some((33, true)),  // Shift+[
        '}' => Some((30, true)),  // Shift+]
        '"' => Some((39, true)),  // Shift+'
        '\'' => Some((39, false)),
        _ => None,
    }
}

fn send_unicode_char(ch: char) -> Result<(), String> {
    if ch == '\t' {
        release_physical_shift_macos();
        return send_key_with_flags(KeyCode::TAB, CGEventFlags::empty());
    }
    if let Some((kc, need_shift)) = mac_ansi_delimiter_keycode(ch) {
        release_physical_shift_macos();
        let flags = if need_shift {
            CGEventFlags::CGEventFlagShift
        } else {
            CGEventFlags::empty()
        };
        return send_key_with_flags(kc, flags);
    }

    let source = CGEventSource::new(CGEventSourceStateID::Private)
        .map_err(|_| "failed creating CGEventSource".to_string())?;
    let mut utf16 = [0u16; 2];
    let slice = ch.encode_utf16(&mut utf16);

    let down = CGEvent::new_keyboard_event(source.clone(), 0, true)
        .map_err(|_| "failed creating unicode keydown CGEvent".to_string())?;
    down.set_flags(CGEventFlags::empty());
    down.set_string_from_utf16_unchecked(slice);
    down.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OPENCLUELY_INJECTED_TAG);

    let up = CGEvent::new_keyboard_event(source, 0, false)
        .map_err(|_| "failed creating unicode keyup CGEvent".to_string())?;
    up.set_flags(CGEventFlags::empty());
    up.set_string_from_utf16_unchecked(slice);
    up.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, OPENCLUELY_INJECTED_TAG);

    down.post(CGEventTapLocation::HID);
    up.post(CGEventTapLocation::HID);
    Ok(())
}

fn clear_line_auto_indent() -> Result<(), String> {
    release_physical_shift_macos();
    // macOS editors select to start of current line with Cmd+Shift+Left, then Space+Delete cleanly clears auto-indent.
    send_key_with_flags(
        VK_LEFT_ARROW,
        CGEventFlags::CGEventFlagCommand | CGEventFlags::CGEventFlagShift,
    )?;
    thread::sleep(Duration::from_millis(6));
    send_key_with_flags(KeyCode::SPACE, CGEventFlags::empty())?;
    thread::sleep(Duration::from_millis(5));
    send_key_with_flags(KeyCode::DELETE, CGEventFlags::empty())?;
    thread::sleep(Duration::from_millis(5));
    Ok(())
}

#[derive(Clone, Default)]
pub struct MacosKeyTyper {
    flags: TyperFlags,
}

impl MacosKeyTyper {
    pub fn reset(&self) -> u64 {
        self.flags.reset()
    }

    pub fn current_generation(&self) -> u64 {
        self.flags.current_generation()
    }

    pub fn finish(&self) {
        self.flags.finish();
    }

    pub fn finish_if_gen(&self, expected_gen: u64) {
        self.flags.finish_if_gen(expected_gen);
    }

    pub fn skip_countdown(&self) {
        self.flags.skip_countdown();
    }

    pub fn should_skip_countdown(&self) -> bool {
        self.flags.should_skip_countdown()
    }

    pub fn pause(&self) {
        self.flags.pause();
    }

    pub fn resume(&self) {
        self.flags.resume();
    }

    pub fn is_paused(&self) -> bool {
        self.flags.is_paused()
    }

    pub fn is_active(&self) -> bool {
        self.flags.is_active()
    }

    pub fn is_aborted(&self) -> bool {
        if self.flags.cancel_flag.load(Ordering::Acquire) {
            return true;
        }
        let esc_down =
            unsafe { CGEventSourceKeyState(CG_EVENT_SOURCE_HID_SYSTEM_STATE, VK_ESCAPE) };
        if esc_down {
            self.flags.cancel_flag.store(true, Ordering::SeqCst);
        }
        esc_down
    }

    fn execute_step(step: &TyperStep, trim_auto_indent: bool) -> Result<(), String> {
        match step {
            TyperStep::Char(ch) => send_unicode_char(*ch),
            TyperStep::BlockOpen(open) => {
                send_unicode_char(*open)?;
                send_unicode_char(closing_bracket(*open).unwrap_or(*open))?;
                release_physical_shift_macos();
                send_key_with_flags(KeyCode::DELETE, CGEventFlags::empty())
            }
            TyperStep::Newline { indent } => {
                release_physical_shift_macos();
                send_key_with_flags(KeyCode::RETURN, CGEventFlags::empty())?;
                if trim_auto_indent {
                    thread::sleep(Duration::from_millis(18));
                    clear_line_auto_indent()?;
                }
                for ch in indent.chars() {
                    send_unicode_char(ch)?;
                }
                Ok(())
            }
        }
    }

    pub fn type_text_with_progress<F>(
        &self,
        text: &str,
        options: &TyperOptions,
        on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        let expected_gen = self.reset();
        self.type_armed_with_gen(text, options, expected_gen, on_progress)
    }

    pub fn type_armed_with_gen<F>(
        &self,
        text: &str,
        options: &TyperOptions,
        expected_gen: u64,
        mut on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        if !has_accessibility_access() {
            let _ = request_accessibility_access();
            self.finish_if_gen(expected_gen);
            return Err(
                "Accessibility permission required for Auto-Type on macOS. Allow OpenCluely in System Settings > Privacy & Security > Accessibility."
                    .to_string(),
            );
        }

        let steps = build_typer_steps(text);
        let total = steps.len();
        if total == 0 {
            self.finish_if_gen(expected_gen);
            return Err("Code snippet is empty: nothing to auto-type.".to_string());
        }

        let wpm = options.wpm.clamp(30, 220) as u64;
        let base_delay_ms = (60_000 / (wpm * 5)).max(8);

        on_progress("typing", 0, total);

        for (idx, step) in steps.iter().enumerate() {
            if self.current_generation() != expected_gen || self.is_aborted() {
                self.finish_if_gen(expected_gen);
                if self.current_generation() == expected_gen {
                    on_progress("cancelled", idx, total);
                }
                return Err("Auto-typing stopped".to_string());
            }

            if self.is_paused() {
                on_progress("paused", idx, total);
                while self.is_paused() {
                    if self.current_generation() != expected_gen || self.is_aborted() {
                        self.finish_if_gen(expected_gen);
                        if self.current_generation() == expected_gen {
                            on_progress("cancelled", idx, total);
                        }
                        return Err("Auto-typing stopped".to_string());
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                on_progress("typing", idx, total);
            }

            if let Err(e) = Self::execute_step(step, options.trim_auto_indent) {
                self.finish_if_gen(expected_gen);
                if self.current_generation() == expected_gen {
                    on_progress("cancelled", idx, total);
                }
                return Err(format!("macOS Auto-Type failed: {e}"));
            }
            on_progress("typing", idx + 1, total);

            match step {
                TyperStep::Newline { .. } => {
                    thread::sleep(Duration::from_millis(base_delay_ms * 2));
                }
                TyperStep::Char(ch) | TyperStep::BlockOpen(ch) => {
                    let jitter = ((idx as u64 * 17 + u64::from(*ch as u32)) % 25) as i64 - 10;
                    let delay = (base_delay_ms as i64 + jitter).max(6) as u64;
                    thread::sleep(Duration::from_millis(delay));
                }
            }
        }

        self.finish_if_gen(expected_gen);
        on_progress("done", total, total);
        Ok(())
    }

    pub fn run_tap_session<F>(
        &self,
        text: &str,
        trim_auto_indent: bool,
        mut on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        if !has_accessibility_access() {
            let _ = request_accessibility_access();
            return Err(
                "Accessibility permission required for Tap-to-Type on macOS. Allow OpenCluely in System Settings > Privacy & Security > Accessibility."
                    .to_string(),
            );
        }

        let steps = build_typer_steps(text);
        let total = steps.len();
        if total == 0 {
            return Err("Code snippet is empty: nothing to tap-type.".to_string());
        }

        let _session_guard = TAP_SESSION_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let expected_gen = self.reset();
        clear_swallowed_keys();

        let (sig_tx, sig_rx) = mpsc::sync_channel::<()>(128);
        if let Ok(mut guard) = TAP_SIGNAL_TX.write() {
            *guard = Some(sig_tx);
        }
        if let Ok(mut guard) = TAP_CANCEL_REF.write() {
            *guard = Some(Arc::clone(&self.flags.cancel_flag));
        }

        let (hook_ready_tx, hook_ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let hook_thread = thread::spawn(move || {
            let tap = CGEventTap::new(
                CGEventTapLocation::HID,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                vec![CGEventType::KeyDown, CGEventType::KeyUp],
                |_proxy, event_type, event| {
                    if !TAP_ACTIVE.load(Ordering::Acquire) {
                        return CallbackResult::Keep;
                    }
                    let tag = event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA);
                    if tag == OPENCLUELY_INJECTED_TAG {
                        return CallbackResult::Keep;
                    }

                    let keycode =
                        event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;

                    match event_type {
                        CGEventType::KeyDown => {
                            if keycode == VK_ESCAPE {
                                TAP_ACTIVE.store(false, Ordering::SeqCst);
                                if let Ok(guard) = TAP_CANCEL_REF.try_read()
                                    && let Some(flag) = guard.as_ref()
                                {
                                    flag.store(true, Ordering::SeqCst);
                                }
                                if let Ok(guard) = TAP_SIGNAL_TX.try_read()
                                    && let Some(tx) = guard.as_ref()
                                {
                                    let _ = tx.try_send(());
                                }
                                stop_active_runloop();
                                return CallbackResult::Keep;
                            }

                            let flags = event.get_flags();
                            let modifier_held = flags.intersects(
                                CGEventFlags::CGEventFlagCommand
                                    | CGEventFlags::CGEventFlagControl
                                    | CGEventFlags::CGEventFlagAlternate,
                            );
                            if !modifier_held && is_tap_printable_mac_keycode(keycode) {
                                mark_key_swallowed(keycode, true);
                                if let Ok(guard) = TAP_SIGNAL_TX.try_read()
                                    && let Some(tx) = guard.as_ref()
                                {
                                    let _ = tx.try_send(());
                                }
                                return CallbackResult::Drop;
                            }
                            CallbackResult::Keep
                        }
                        CGEventType::KeyUp if take_key_swallowed(keycode) => CallbackResult::Drop,
                        _ => CallbackResult::Keep,
                    }
                },
            );

            let tap = match tap {
                Ok(t) => t,
                Err(_) => {
                    let _ = hook_ready_tx.send(Err(
                        "Failed creating macOS CGEventTap: ensure Accessibility permission is enabled."
                            .to_string(),
                    ));
                    return;
                }
            };

            let current_rl = CFRunLoop::get_current();
            if let Ok(mut guard) = TAP_RUNLOOP.write() {
                *guard = Some(current_rl.clone());
            }

            if let Ok(source) = tap.mach_port().create_runloop_source(0) {
                unsafe {
                    current_rl.add_source(&source, kCFRunLoopCommonModes);
                }
                tap.enable();
                TAP_ACTIVE.store(true, Ordering::SeqCst);
                let _ = hook_ready_tx.send(Ok(()));
                CFRunLoop::run_current();
            } else {
                let _ = hook_ready_tx
                    .send(Err("Failed attaching CGEventTap runloop source".to_string()));
            }

            TAP_ACTIVE.store(false, Ordering::SeqCst);
            if let Ok(mut guard) = TAP_RUNLOOP.write() {
                *guard = None;
            }
        });

        match hook_ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                self.finish_if_gen(expected_gen);
                return Err(err);
            }
            Err(_) => {
                self.finish_if_gen(expected_gen);
                return Err("Tap-to-Type hook initialization interrupted".to_string());
            }
        }

        on_progress("tap", 0, total);
        let mut cursor = 0usize;
        let mut outcome: Result<(), String> = Ok(());

        while cursor < total {
            if self.current_generation() != expected_gen
                || self.is_aborted()
                || !TAP_ACTIVE.load(Ordering::Acquire)
            {
                outcome = Err("Tap-to-Type stopped".to_string());
                break;
            }

            match sig_rx.recv_timeout(Duration::from_millis(80)) {
                Ok(()) => {
                    if self.current_generation() != expected_gen || self.is_aborted() {
                        outcome = Err("Tap-to-Type stopped".to_string());
                        break;
                    }
                    if let Err(e) = Self::execute_step(&steps[cursor], trim_auto_indent) {
                        outcome = Err(format!("Tap-to-Type failed: {e}"));
                        break;
                    }
                    cursor += 1;
                    on_progress("tap", cursor, total);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    outcome = Err("Tap-to-Type stopped".to_string());
                    break;
                }
            }
        }

        TAP_ACTIVE.store(false, Ordering::SeqCst);
        stop_active_runloop();
        let _ = hook_thread.join();
        clear_swallowed_keys();
        if let Ok(mut guard) = TAP_SIGNAL_TX.write() {
            *guard = None;
        }
        if let Ok(mut guard) = TAP_CANCEL_REF.write() {
            *guard = None;
        }
        self.finish_if_gen(expected_gen);

        if outcome.is_ok() {
            on_progress("done", total, total);
        } else if self.current_generation() == expected_gen {
            on_progress("cancelled", cursor, total);
        }
        outcome
    }
}

impl KeyTyper for MacosKeyTyper {
    fn type_text(&self, text: &str, options: &TyperOptions) -> Result<(), String> {
        self.type_text_with_progress(text, options, |_, _, _| {})
    }

    fn cancel(&self) {
        self.flags.cancel();
        TAP_ACTIVE.store(false, Ordering::SeqCst);
        stop_active_runloop();
        if let Ok(guard) = TAP_SIGNAL_TX.try_read()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.try_send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_whitelist_skips_navigation_and_editing_keys() {
        assert!(is_tap_printable_mac_keycode(0)); // 'a'
        assert!(is_tap_printable_mac_keycode(49)); // Space
        assert!(!is_tap_printable_mac_keycode(36)); // Return
        assert!(!is_tap_printable_mac_keycode(48)); // Tab
        assert!(!is_tap_printable_mac_keycode(51)); // Backspace
        assert!(!is_tap_printable_mac_keycode(53)); // Esc
        assert!(!is_tap_printable_mac_keycode(123)); // Left arrow
    }

    #[test]
    fn delimiter_keycode_mapping_covers_paired_brackets_and_quotes() {
        assert_eq!(mac_ansi_delimiter_keycode('('), Some((25, true)));
        assert_eq!(mac_ansi_delimiter_keycode('['), Some((33, false)));
        assert_eq!(mac_ansi_delimiter_keycode('{'), Some((33, true)));
        assert_eq!(mac_ansi_delimiter_keycode('"'), Some((39, true)));
        assert_eq!(mac_ansi_delimiter_keycode('x'), None);
    }
}
