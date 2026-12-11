use crate::platform::macos::permissions::{has_accessibility_access, request_accessibility_access};
use crate::platform::traits::{KeyTyper, TyperOptions};
pub use crate::platform::typer_common::{
    TyperFlags, TyperStep, build_typer_steps, prepare_typer_text,
};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::Duration;

const OPENCLUELY_INJECTED_TAG: i64 = 0x4F43_4C59;
const VK_LEFT_ARROW: u16 = 123;
const VK_ESCAPE: u16 = 53;

static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);
static TAP_SIGNAL_TX: RwLock<Option<mpsc::SyncSender<()>>> = RwLock::new(None);
static TAP_CANCEL_REF: RwLock<Option<Arc<AtomicBool>>> = RwLock::new(None);
static TAP_RUNLOOP: RwLock<Option<CFRunLoop>> = RwLock::new(None);
static TAP_SESSION_LOCK: Mutex<()> = Mutex::new(());

fn stop_active_runloop() {
    if let Ok(mut guard) = TAP_RUNLOOP.write()
        && let Some(rl) = guard.take()
    {
        rl.stop();
    }
}

fn send_key_with_flags(keycode: u16, flags: CGEventFlags) -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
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

fn send_unicode_char(ch: char) -> Result<(), String> {
    if ch == '\t' {
        return send_key_with_flags(KeyCode::TAB, CGEventFlags::empty());
    }
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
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
    // macOS editors select to start of current soft-line with Cmd+Shift+Left, then Delete cleanly clears auto-indent.
    send_key_with_flags(
        VK_LEFT_ARROW,
        CGEventFlags::CGEventFlagCommand | CGEventFlags::CGEventFlagShift,
    )?;
    thread::sleep(Duration::from_millis(5));
    send_key_with_flags(KeyCode::SPACE, CGEventFlags::empty())?;
    thread::sleep(Duration::from_millis(4));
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
        self.flags.cancel_flag.load(Ordering::Acquire)
    }

    fn execute_step(step: &TyperStep, trim_auto_indent: bool) -> Result<(), String> {
        match step {
            TyperStep::Char(ch) => send_unicode_char(*ch),
            TyperStep::Newline { indent } => {
                send_key_with_flags(KeyCode::RETURN, CGEventFlags::empty())?;
                if trim_auto_indent {
                    thread::sleep(Duration::from_millis(12));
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
            return Err("Code snippet is empty — nothing to auto-type.".to_string());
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
                TyperStep::Char(ch) => {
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
            return Err("Code snippet is empty — nothing to tap-type.".to_string());
        }

        let _session_guard = TAP_SESSION_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let expected_gen = self.reset();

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
                vec![CGEventType::KeyDown],
                |_proxy, event_type, event| {
                    if !matches!(event_type, CGEventType::KeyDown)
                        || !TAP_ACTIVE.load(Ordering::Acquire)
                    {
                        return CallbackResult::Keep;
                    }
                    let tag = event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA);
                    if tag == OPENCLUELY_INJECTED_TAG {
                        return CallbackResult::Keep;
                    }

                    let keycode =
                        event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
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
                    if modifier_held {
                        return CallbackResult::Keep;
                    }

                    if let Ok(guard) = TAP_SIGNAL_TX.try_read()
                        && let Some(tx) = guard.as_ref()
                    {
                        let _ = tx.try_send(());
                    }
                    CallbackResult::Drop
                },
            );

            let tap = match tap {
                Ok(t) => t,
                Err(_) => {
                    let _ = hook_ready_tx.send(Err(
                        "Failed creating macOS CGEventTap — ensure Accessibility permission is enabled."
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
