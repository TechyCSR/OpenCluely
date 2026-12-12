use super::humanize::{self, Rng};
use crate::platform::traits::{KeyTyper, TyperOptions};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_ESCAPE,
    VK_HOME, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RETURN, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE,
    VK_TAB, VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Normalizes CRLF line endings while preserving every line's exact leading indentation.
pub fn prepare_typer_text(raw: &str, _trim_auto_indent: bool) -> String {
    raw.replace("\r\n", "\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TyperStep {
    Char(char),
    Newline { indent: String },
}

/// Tokenizes code into characters and atomic `Newline { indent }` steps so indentation stays exact across all languages.
pub fn build_typer_steps(raw: &str) -> Vec<TyperStep> {
    let normalized = prepare_typer_text(raw, false);
    let mut lines = normalized.split('\n');
    let mut steps = Vec::new();

    if let Some(first) = lines.next() {
        for ch in first.chars() {
            steps.push(TyperStep::Char(ch));
        }
    }

    for line in lines {
        let indent_end = line.find(|c| c != ' ' && c != '\t').unwrap_or(line.len());
        let indent = line[..indent_end].to_string();
        steps.push(TyperStep::Newline { indent });
        for ch in line[indent_end..].chars() {
            steps.push(TyperStep::Char(ch));
        }
    }

    steps
}

// Lock-free global state for the active Windows low-level keyboard hook (`WH_KEYBOARD_LL`).
static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);
static TAP_HOOK_TID: AtomicU32 = AtomicU32::new(0);
static TAP_SWALLOWED_VKS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static TAP_SIGNAL_TX: RwLock<Option<mpsc::SyncSender<()>>> = RwLock::new(None);
static TAP_CANCEL_REF: RwLock<Option<Arc<AtomicBool>>> = RwLock::new(None);
static TAP_SESSION_LOCK: Mutex<()> = Mutex::new(());

fn mark_vk_swallowed(vk: u32, swallowed: bool) {
    if vk >= 256 {
        return;
    }
    let idx = (vk / 64) as usize;
    let bit = 1u64 << (vk % 64);
    if swallowed {
        TAP_SWALLOWED_VKS[idx].fetch_or(bit, Ordering::SeqCst);
    } else {
        TAP_SWALLOWED_VKS[idx].fetch_and(!bit, Ordering::SeqCst);
    }
}

fn take_vk_swallowed(vk: u32) -> bool {
    if vk >= 256 {
        return false;
    }
    let idx = (vk / 64) as usize;
    let bit = 1u64 << (vk % 64);
    (TAP_SWALLOWED_VKS[idx].fetch_and(!bit, Ordering::SeqCst) & bit) != 0
}

fn clear_swallowed_vks() {
    for word in &TAP_SWALLOWED_VKS {
        word.store(0, Ordering::SeqCst);
    }
}

fn is_modifier_chord_held() -> bool {
    unsafe {
        GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0
            || GetAsyncKeyState(i32::from(VK_MENU.0)) < 0
            || GetAsyncKeyState(i32::from(VK_LWIN.0)) < 0
            || GetAsyncKeyState(i32::from(VK_RWIN.0)) < 0
    }
}

fn is_tap_printable_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x20        // Space
        | 0x30..=0x39 // 0-9
        | 0x41..=0x5A // A-Z
        | 0x60..=0x6F // Numpad digits & operators
        | 0xBA..=0xDF // OEM punctuation
    )
}

unsafe extern "system" fn low_level_keyboard_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code >= 0 && TAP_ACTIVE.load(Ordering::Acquire) {
        let info = unsafe { &*(l_param.0 as *const KBDLLHOOKSTRUCT) };
        let is_injected = (info.flags.0 & LLKHF_INJECTED.0) != 0;
        if !is_injected {
            let msg = w_param.0 as u32;
            let vk = info.vkCode;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if vk == u32::from(VK_ESCAPE.0) {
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
                    let tid = TAP_HOOK_TID.load(Ordering::Acquire);
                    if tid != 0 {
                        let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
                    }
                } else if !is_modifier_chord_held() && is_tap_printable_vk(vk) {
                    mark_vk_swallowed(vk, true);
                    if let Ok(guard) = TAP_SIGNAL_TX.try_read()
                        && let Some(tx) = guard.as_ref()
                    {
                        let _ = tx.try_send(());
                    }
                    return LRESULT(1);
                }
            } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && take_vk_swallowed(vk) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(Some(HHOOK::default()), n_code, w_param, l_param) }
}

#[derive(Clone, Default)]
pub struct WindowsKeyTyper {
    cancel_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    active_flag: Arc<AtomicBool>,
    skip_countdown_flag: Arc<AtomicBool>,
    session_gen: Arc<AtomicU64>,
}

impl WindowsKeyTyper {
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

    pub fn is_aborted(&self) -> bool {
        if self.cancel_flag.load(Ordering::Acquire) {
            return true;
        }
        let esc_down = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
        if esc_down {
            self.cancel_flag.store(true, Ordering::SeqCst);
        }
        esc_down
    }

    fn key_input(
        vk: VIRTUAL_KEY,
        scan: u16,
        flags: windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS,
    ) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_inputs(inputs: &[INPUT], label: &str) -> Result<(), String> {
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(format!("SendInput failed for {label}"));
        }
        Ok(())
    }

    /// Presses a virtual key and holds it for `dwell`. A key that goes down and
    /// up in the same `SendInput` call has a zero hold time, which no person
    /// produces and every timing heuristic flags.
    fn send_vk(vk: VIRTUAL_KEY, extended: bool, dwell: Duration) -> Result<(), String> {
        let base_flags = if extended {
            KEYEVENTF_EXTENDEDKEY
        } else {
            Default::default()
        };
        Self::send_inputs(&[Self::key_input(vk, 0, base_flags)], "key down")?;
        thread::sleep(dwell);
        Self::send_inputs(
            &[Self::key_input(vk, 0, base_flags | KEYEVENTF_KEYUP)],
            "key up",
        )
    }

    /// Sends a real modifier chord: modifier down, key down, key up, modifier up.
    fn send_chord(modifier: VIRTUAL_KEY, key: VIRTUAL_KEY, dwell: Duration) -> Result<(), String> {
        Self::send_inputs(
            &[Self::key_input(modifier, 0, Default::default())],
            "modifier down",
        )?;
        thread::sleep(Duration::from_millis(17));
        Self::send_inputs(&[Self::key_input(key, 0, Default::default())], "key down")?;
        thread::sleep(dwell);
        Self::send_inputs(&[Self::key_input(key, 0, KEYEVENTF_KEYUP)], "key up")?;
        thread::sleep(Duration::from_millis(11));
        Self::send_inputs(
            &[Self::key_input(modifier, 0, KEYEVENTF_KEYUP)],
            "modifier up",
        )
    }

    fn send_shift_home() -> Result<(), String> {
        Self::send_inputs(
            &[
                Self::key_input(VK_LSHIFT, 0, Default::default()),
                Self::key_input(VK_HOME, 0, KEYEVENTF_EXTENDEDKEY),
                Self::key_input(VK_HOME, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
                Self::key_input(VK_LSHIFT, 0, KEYEVENTF_KEYUP),
            ],
            "Shift+Home",
        )
    }

    fn send_unicode_unit(unit: u16, dwell: Duration) -> Result<(), String> {
        Self::send_inputs(
            &[Self::key_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE)],
            "unicode key down",
        )?;
        thread::sleep(dwell);
        Self::send_inputs(
            &[Self::key_input(
                VIRTUAL_KEY(0),
                unit,
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
            )],
            "unicode key up",
        )
    }

    fn release_physical_shift() {
        let mut release = Vec::with_capacity(2);
        if unsafe { GetAsyncKeyState(i32::from(VK_LSHIFT.0)) } < 0 {
            release.push(Self::key_input(VK_LSHIFT, 0, KEYEVENTF_KEYUP));
        }
        if unsafe { GetAsyncKeyState(i32::from(VK_RSHIFT.0)) } < 0 {
            release.push(Self::key_input(VK_RSHIFT, 0, KEYEVENTF_KEYUP));
        }
        if !release.is_empty() {
            let _ = unsafe { SendInput(&release, std::mem::size_of::<INPUT>() as i32) };
        }
    }

    fn send_char(ch: char, dwell: Duration) -> Result<(), String> {
        if ch == '\t' {
            Self::release_physical_shift();
            return Self::send_vk(VK_TAB, false, dwell);
        }
        // Use real VK+Shift for delimiter pairs so Monaco/VS Code autoClosingOvertype triggers natively.
        if matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'') {
            let shift_physically_held = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) } < 0;
            if !shift_physically_held {
                let mapped = unsafe { VkKeyScanW(ch as u16) };
                if mapped != -1 {
                    let vk_code = (mapped & 0xff) as u16;
                    let shift_state = (mapped >> 8) & 0xff;
                    if (shift_state & 0x06) == 0 && vk_code != 0 {
                        let need_shift = (shift_state & 0x01) != 0;
                        let vk = VIRTUAL_KEY(vk_code);
                        if need_shift {
                            return Self::send_chord(VK_LSHIFT, vk, dwell);
                        }
                        return Self::send_vk(vk, false, dwell);
                    }
                }
            }
        }

        let mut utf16 = [0u16; 2];
        for &unit in ch.encode_utf16(&mut utf16).iter() {
            Self::send_unicode_unit(unit, dwell)?;
        }
        Ok(())
    }

    fn execute_step(
        step: &TyperStep,
        trim_auto_indent: bool,
        dwell: Duration,
    ) -> Result<(), String> {
        match step {
            TyperStep::Char(ch) => Self::send_char(*ch, dwell),
            TyperStep::Newline { indent } => {
                // Clear held physical Shift so Enter/Tab never turns into Shift+Enter or Shift+Tab dedent.
                Self::release_physical_shift();
                Self::send_vk(VK_RETURN, false, dwell)?;
                if trim_auto_indent {
                    // Wait briefly for editor auto-indent, reset to column 0 safely without deleting \n, then re-emit exact indent.
                    thread::sleep(Duration::from_millis(12));
                    Self::send_shift_home()?;
                    thread::sleep(Duration::from_millis(5));
                    Self::send_vk(VK_SPACE, false, dwell)?;
                    thread::sleep(Duration::from_millis(4));
                    Self::send_vk(VK_BACK, false, dwell)?;
                    thread::sleep(Duration::from_millis(5));
                }
                for ch in indent.chars() {
                    if ch == '\t' {
                        Self::release_physical_shift();
                        Self::send_vk(VK_TAB, false, dwell)?;
                    } else {
                        Self::send_unicode_unit(ch as u16, dwell)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// Hardware HID typing path. The CH9329 board presents as a real keyboard,
    /// so proctoring hooks see plain hardware scancodes instead of synthetic
    /// SendInput events. Indentation is typed as-is; `trim_auto_indent` is a
    /// SendInput-only convenience.
    fn type_via_hid<F>(
        &self,
        port: &str,
        text: &str,
        options: &TyperOptions,
        expected_gen: u64,
        mut on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        let total = text.chars().count();
        on_progress("typing", 0, total);
        let abort = || self.current_generation() != expected_gen || self.is_aborted();
        let mut progress = |sent: usize| on_progress("typing", sent, total);
        let result = proctor_guard::hid::type_text(port, text, options.wpm, &abort, &mut progress);
        self.finish_if_gen(expected_gen);
        match result {
            Ok(()) => {
                on_progress("done", total, total);
                Ok(())
            }
            Err(err) if err == "Auto-typing stopped" => {
                if self.current_generation() == expected_gen {
                    on_progress("cancelled", total, total);
                }
                Err(err)
            }
            Err(err) => Err(format!(
                "Hardware HID typing failed: {err}. Check OPENCLUELY_HID_PORT and the board wiring."
            )),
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

    pub fn type_armed_with_progress<F>(
        &self,
        text: &str,
        options: &TyperOptions,
        on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        let expected_gen = self.current_generation();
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
        let steps = build_typer_steps(text);
        let total = steps.len();
        if total == 0 {
            self.finish_if_gen(expected_gen);
            return Err("Code snippet is empty — nothing to auto-type.".to_string());
        }

        // Hardware HID path: keystrokes arrive as real USB events, so the
        // low-level hook never sees LLKHF_INJECTED. Opt in per machine with
        // OPENCLUELY_HID_PORT=COMx and a CH9329 board attached.
        if let Some(port) = proctor_guard::hid::configured_port() {
            return self.type_via_hid(&port, text, options, expected_gen, on_progress);
        }

        let wpm = options.wpm.clamp(30, 220) as u64;
        // ~5 chars per word -> median inter-key gap in milliseconds.
        let base_gap_ms = (60_000 / (wpm * 5)).max(8);
        let mut rng = Rng::new();
        let mut burst_left = rng.range(9, 22);

        on_progress("typing", 0, total);

        for (idx, step) in steps.iter().enumerate() {
            if self.current_generation() != expected_gen || self.is_aborted() {
                self.finish_if_gen(expected_gen);
                if self.current_generation() == expected_gen {
                    on_progress("cancelled", idx, total);
                }
                return Err("Auto-typing stopped".to_string());
            }

            if self.paused_flag.load(Ordering::Acquire) {
                on_progress("paused", idx, total);
                while self.paused_flag.load(Ordering::Acquire) {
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

            // Corrected mistake before the real character. One wrong neighbour,
            // a short pause, then Backspace, the way a person fixes a slip.
            if let TyperStep::Char(ch) = step
                && humanize::should_typo(&mut rng, *ch)
            {
                let wrong = humanize::neighbour(*ch);
                let typo = humanize::plan_stroke(&mut rng, wrong, base_gap_ms);
                if Self::execute_step(
                    &TyperStep::Char(wrong),
                    options.trim_auto_indent,
                    typo.dwell,
                )
                .is_ok()
                {
                    thread::sleep(typo.gap);
                    let fix = humanize::plan_stroke(&mut rng, '\u{8}', base_gap_ms);
                    let _ = Self::send_vk(VK_BACK, false, fix.dwell);
                    thread::sleep(fix.gap);
                }
            }

            let stroke = match step {
                TyperStep::Char(ch) => humanize::plan_stroke(&mut rng, *ch, base_gap_ms),
                TyperStep::Newline { .. } => {
                    let dwell = rng.lognormal_ms(64.0, 0.34).clamp(30, 135);
                    humanize::Stroke {
                        dwell: Duration::from_millis(dwell),
                        gap: humanize::plan_newline_pause(&mut rng, base_gap_ms),
                    }
                }
            };

            if let Err(_e) = Self::execute_step(step, options.trim_auto_indent, stroke.dwell) {
                self.finish_if_gen(expected_gen);
                if self.current_generation() == expected_gen {
                    on_progress("cancelled", idx, total);
                }
                return Err(
                    "Auto-type blocked by focused window (such as an Administrator window) or lost cursor focus. Click inside your editor and try again."
                        .to_string(),
                );
            }
            on_progress("typing", idx + 1, total);
            thread::sleep(stroke.gap);

            burst_left = burst_left.saturating_sub(1);
            if burst_left == 0 {
                // End of a typing burst: the hand rests and the eye scans ahead.
                thread::sleep(Duration::from_millis(rng.range(180, 650)));
                burst_left = rng.range(9, 22);
            }
        }

        self.finish_if_gen(expected_gen);
        on_progress("done", total, total);
        Ok(())
    }

    /// Arms Tap-to-Type mode: intercepts printable keys and injects the next snippet character/indent per tap.
    pub fn run_tap_session<F>(
        &self,
        text: &str,
        trim_auto_indent: bool,
        mut on_progress: F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        let steps = build_typer_steps(text);
        let total = steps.len();
        if total == 0 {
            return Err("Code snippet is empty — nothing to tap-type.".to_string());
        }

        let _session_guard = TAP_SESSION_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let expected_gen = self.reset();
        clear_swallowed_vks();

        let (sig_tx, sig_rx) = mpsc::sync_channel::<()>(128);
        if let Ok(mut guard) = TAP_SIGNAL_TX.write() {
            *guard = Some(sig_tx);
        }
        if let Ok(mut guard) = TAP_CANCEL_REF.write() {
            *guard = Some(Arc::clone(&self.cancel_flag));
        }

        let (hook_ready_tx, hook_ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let hook_thread = thread::spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            TAP_HOOK_TID.store(tid, Ordering::Release);

            let hook = unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0)
            };
            let hook_handle = match hook {
                Ok(h) => {
                    TAP_ACTIVE.store(true, Ordering::SeqCst);
                    let _ = hook_ready_tx.send(Ok(()));
                    h
                }
                Err(err) => {
                    let _ =
                        hook_ready_tx.send(Err(format!("Failed installing keyboard hook: {err}")));
                    return;
                }
            };

            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            TAP_ACTIVE.store(false, Ordering::SeqCst);
            TAP_HOOK_TID.store(0, Ordering::Release);
            let _ = unsafe { UnhookWindowsHookEx(hook_handle) };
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
                || self.cancel_flag.load(Ordering::Acquire)
                || !TAP_ACTIVE.load(Ordering::Acquire)
            {
                outcome = Err("Tap-to-Type stopped".to_string());
                break;
            }

            match sig_rx.recv_timeout(Duration::from_millis(80)) {
                Ok(()) => {
                    if self.current_generation() != expected_gen
                        || self.cancel_flag.load(Ordering::Acquire)
                    {
                        outcome = Err("Tap-to-Type stopped".to_string());
                        break;
                    }
                    if let Err(_e) = Self::execute_step(
                        &steps[cursor],
                        trim_auto_indent,
                        Duration::from_millis(55),
                    ) {
                        outcome = Err(
                            "Tap-to-Type blocked by focused window (such as an Administrator window). Click into your editor and try again."
                                .to_string(),
                        );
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
        let tid = TAP_HOOK_TID.load(Ordering::Acquire);
        if tid != 0 {
            let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        let _ = hook_thread.join();
        clear_swallowed_vks();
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

impl KeyTyper for WindowsKeyTyper {
    fn type_text(&self, text: &str, options: &TyperOptions) -> Result<(), String> {
        self.type_text_with_progress(text, options, |_, _, _| {})
    }

    fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
        self.skip_countdown_flag.store(false, Ordering::SeqCst);
        self.active_flag.store(false, Ordering::SeqCst);
        TAP_ACTIVE.store(false, Ordering::SeqCst);
        let tid = TAP_HOOK_TID.load(Ordering::Acquire);
        if tid != 0 {
            let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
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
    fn build_typer_steps_preserves_python_indentation_and_dedents() {
        let python = "class Solution:\n    def f(self):\n        if a:\n            return 1\n        return 0";
        let steps = build_typer_steps(python);
        let newlines: Vec<String> = steps
            .iter()
            .filter_map(|s| match s {
                TyperStep::Newline { indent } => Some(indent.clone()),
                TyperStep::Char(_) => None,
            })
            .collect();
        assert_eq!(
            newlines,
            vec!["    ", "        ", "            ", "        "]
        );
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
    fn pause_resume_and_cancel_update_typer_flags_cleanly() {
        let typer = WindowsKeyTyper::default();
        typer.reset();
        assert!(typer.is_active());
        assert!(!typer.is_paused());

        typer.pause();
        assert!(typer.is_paused());

        typer.resume();
        assert!(!typer.is_paused());

        typer.skip_countdown();
        assert!(typer.should_skip_countdown());

        typer.cancel();
        assert!(!typer.is_active());
        assert!(!typer.is_paused());
        assert!(!typer.should_skip_countdown());
    }
}
