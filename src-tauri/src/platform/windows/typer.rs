use crate::platform::traits::{KeyTyper, TyperOptions};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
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
    Newline {
        indent: String,
    },
    /// An opening bracket that ends its line, so its closer comes on a later line.
    BlockOpen(char),
}

/// The closer of a bracket that editors close by themselves.
fn closing_bracket(open: char) -> Option<char> {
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

/// How often the typer checks Esc and the modifier keys while it waits.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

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

    fn is_stopped(&self, expected_gen: u64) -> bool {
        self.current_generation() != expected_gen || self.is_aborted()
    }

    /// Sleeps in short slices and checks Esc in each one. Before, Esc was read once per step,
    /// and a step sleeps about 136 ms at 88 WPM, so a short Esc tap between two keys was
    /// missed. Returns false when the typing was stopped.
    fn sleep_unless_stopped(&self, duration: Duration, expected_gen: u64) -> bool {
        let deadline = Instant::now() + duration;
        loop {
            if self.is_stopped(expected_gen) {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                return true;
            }
            thread::sleep((deadline - now).min(POLL_INTERVAL));
        }
    }

    /// Waits until Ctrl, Alt and Win are up. An injected key with one of them held becomes a
    /// shortcut: Ctrl+Shift+Home selected up to the start of the file before the auto-indent
    /// trim deleted the selection, Ctrl+Enter runs the code on some sites, Ctrl+Tab and Alt+Tab
    /// switch away, and Alt+Home opens the browser home page. Only Shift was released before.
    /// Returns false when the typing was stopped.
    fn wait_for_modifier_release(&self, expected_gen: u64) -> bool {
        while is_modifier_chord_held() {
            if self.is_stopped(expected_gen) {
                return false;
            }
            thread::sleep(POLL_INTERVAL);
        }
        !self.is_stopped(expected_gen)
    }

    /// Ends a stopped auto-type session.
    fn stop_typing<F>(
        &self,
        expected_gen: u64,
        typed: usize,
        total: usize,
        on_progress: &mut F,
    ) -> Result<(), String>
    where
        F: FnMut(&'static str, usize, usize),
    {
        self.finish_if_gen(expected_gen);
        if self.current_generation() == expected_gen {
            on_progress("cancelled", typed, total);
        }
        Err("Auto-typing stopped".to_string())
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

    fn send_vk(vk: VIRTUAL_KEY, extended: bool) -> Result<(), String> {
        let base_flags = if extended {
            KEYEVENTF_EXTENDEDKEY
        } else {
            Default::default()
        };
        Self::send_inputs(
            &[
                Self::key_input(vk, 0, base_flags),
                Self::key_input(vk, 0, base_flags | KEYEVENTF_KEYUP),
            ],
            "virtual key",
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

    fn send_unicode_unit(unit: u16) -> Result<(), String> {
        Self::send_inputs(
            &[
                Self::key_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
                Self::key_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ],
            "unicode character",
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

    fn send_char(ch: char) -> Result<(), String> {
        if ch == '\t' {
            Self::release_physical_shift();
            return Self::send_vk(VK_TAB, false);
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
                            return Self::send_inputs(
                                &[
                                    Self::key_input(VK_LSHIFT, 0, Default::default()),
                                    Self::key_input(vk, 0, Default::default()),
                                    Self::key_input(vk, 0, KEYEVENTF_KEYUP),
                                    Self::key_input(VK_LSHIFT, 0, KEYEVENTF_KEYUP),
                                ],
                                "delimiter chord",
                            );
                        }
                        return Self::send_vk(vk, false);
                    }
                }
            }
        }

        let mut utf16 = [0u16; 2];
        for &unit in ch.encode_utf16(&mut utf16).iter() {
            Self::send_unicode_unit(unit)?;
        }
        Ok(())
    }

    fn execute_step(step: &TyperStep, trim_auto_indent: bool) -> Result<(), String> {
        match step {
            TyperStep::Char(ch) => Self::send_char(*ch),
            TyperStep::BlockOpen(open) => {
                // Editors (Monaco, VS Code, CodeMirror, Ace) close a bracket by themselves, and
                // Enter then moves that closer below the new line. The closer typed later did not
                // overtype it there, so every multi-line block got an extra closer. Type the
                // closer at once (it overtypes an auto-inserted one, or it is inserted) and delete
                // it: only the opener stays, with or without auto-close.
                Self::send_char(*open)?;
                Self::send_char(closing_bracket(*open).unwrap_or(*open))?;
                Self::release_physical_shift();
                Self::send_vk(VK_BACK, false)
            }
            TyperStep::Newline { indent } => {
                // Clear held physical Shift so Enter/Tab never turns into Shift+Enter or Shift+Tab dedent.
                Self::release_physical_shift();
                Self::send_vk(VK_RETURN, false)?;
                // Never send Shift+Home with Ctrl, Alt or Win held (Ctrl+Shift+Home selects up to
                // the start of the file). The loop waits for them before each step; this covers
                // a key that goes down during the step. The line then keeps the editor's indent.
                if trim_auto_indent && !is_modifier_chord_held() {
                    // Wait briefly for editor auto-indent, reset to column 0 safely without deleting \n, then re-emit exact indent.
                    thread::sleep(Duration::from_millis(12));
                    Self::send_shift_home()?;
                    thread::sleep(Duration::from_millis(5));
                    Self::send_vk(VK_SPACE, false)?;
                    thread::sleep(Duration::from_millis(4));
                    Self::send_vk(VK_BACK, false)?;
                    thread::sleep(Duration::from_millis(5));
                }
                for ch in indent.chars() {
                    if ch == '\t' {
                        Self::release_physical_shift();
                        Self::send_vk(VK_TAB, false)?;
                    } else {
                        Self::send_unicode_unit(ch as u16)?;
                    }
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
            return Err("Code snippet is empty: nothing to auto-type.".to_string());
        }
        let wpm = options.wpm.clamp(30, 220) as u64;
        // ~5 chars per word -> base delay in milliseconds per character.
        let base_delay_ms = (60_000 / (wpm * 5)).max(8);

        on_progress("typing", 0, total);

        for (idx, step) in steps.iter().enumerate() {
            if self.is_stopped(expected_gen) {
                return self.stop_typing(expected_gen, idx, total, &mut on_progress);
            }

            if self.paused_flag.load(Ordering::Acquire) {
                on_progress("paused", idx, total);
                while self.paused_flag.load(Ordering::Acquire) {
                    if !self.sleep_unless_stopped(POLL_INTERVAL, expected_gen) {
                        return self.stop_typing(expected_gen, idx, total, &mut on_progress);
                    }
                }
                on_progress("typing", idx, total);
            }

            if !self.wait_for_modifier_release(expected_gen) {
                return self.stop_typing(expected_gen, idx, total, &mut on_progress);
            }

            if let Err(_e) = Self::execute_step(step, options.trim_auto_indent) {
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
            if idx + 1 == total {
                break;
            }

            let delay_ms = match step {
                TyperStep::Newline { .. } => base_delay_ms * 2,
                TyperStep::Char(ch) | TyperStep::BlockOpen(ch) => {
                    // Deterministic pseudo-jitter avoids fixed robotic cadence without RNG syscall churn.
                    let jitter = ((idx as u64 * 17 + u64::from(*ch as u32)) % 25) as i64 - 10;
                    (base_delay_ms as i64 + jitter).max(6) as u64
                }
            };
            if !self.sleep_unless_stopped(Duration::from_millis(delay_ms), expected_gen) {
                return self.stop_typing(expected_gen, idx + 1, total, &mut on_progress);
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
            return Err("Code snippet is empty: nothing to tap-type.".to_string());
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
                    // The hook takes a tap only with Ctrl, Alt and Win up, but a queued tap can
                    // run after one of them went down. Wait, so no step becomes a shortcut.
                    let tap_stopped = || {
                        self.current_generation() != expected_gen
                            || self.cancel_flag.load(Ordering::Acquire)
                            || !TAP_ACTIVE.load(Ordering::Acquire)
                    };
                    while is_modifier_chord_held() && !tap_stopped() {
                        thread::sleep(POLL_INTERVAL);
                    }
                    if tap_stopped() {
                        outcome = Err("Tap-to-Type stopped".to_string());
                        break;
                    }
                    if let Err(_e) = Self::execute_step(&steps[cursor], trim_auto_indent) {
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
                _ => None,
            })
            .collect();
        assert_eq!(
            newlines,
            vec!["    ", "        ", "            ", "        "]
        );
    }

    #[test]
    fn only_a_bracket_that_ends_its_line_is_a_block_open_step() {
        let block_opens = |code: &str| -> Vec<char> {
            build_typer_steps(code)
                .into_iter()
                .filter_map(|s| match s {
                    TyperStep::BlockOpen(ch) => Some(ch),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(block_opens("if (f(a)) {\n    g(b);\n}"), ['{']);
        // Trailing blanks, an Allman brace, a multi-line call and an opener at the end.
        assert_eq!(block_opens("x = [  \n  1,\n]"), ['[']);
        assert_eq!(block_opens("void f()\n{\n}"), ['{']);
        assert_eq!(block_opens("g(\n  a\n)"), ['(']);
        assert_eq!(block_opens("foo("), ['(']);
        assert!(block_opens("int a[3] = {1, 2, 3};").is_empty());
    }

    /// A small model of a code editor. With auto-close, an opening bracket before blank or a
    /// closer gets its closer, a typed closer overtypes an auto-inserted one, and Enter between
    /// an auto-closed pair moves the closer to its own line (Monaco and VS Code do this).
    struct EditorModel {
        text: Vec<char>,
        cursor: usize,
        auto_closers: Vec<usize>,
        auto_close: bool,
    }

    impl EditorModel {
        fn new(auto_close: bool) -> Self {
            Self {
                text: Vec::new(),
                cursor: 0,
                auto_closers: Vec::new(),
                auto_close,
            }
        }

        fn insert_at(&mut self, at: usize, ch: char) {
            self.text.insert(at, ch);
            for p in &mut self.auto_closers {
                if *p >= at {
                    *p += 1;
                }
            }
        }

        fn type_char(&mut self, ch: char) {
            let next = self.text.get(self.cursor).copied();
            if next == Some(ch) && self.auto_closers.contains(&self.cursor) {
                self.auto_closers.retain(|&p| p != self.cursor);
                self.cursor += 1;
                return;
            }
            self.insert_at(self.cursor, ch);
            self.cursor += 1;
            if let Some(close) = closing_bracket(ch)
                && self.auto_close
                && next.is_none_or(|c| c.is_whitespace() || ")]}".contains(c))
            {
                self.insert_at(self.cursor, close);
                self.auto_closers.push(self.cursor);
            }
        }

        fn backspace(&mut self) {
            self.cursor -= 1;
            self.text.remove(self.cursor);
            self.auto_closers.retain(|&p| p != self.cursor);
            for p in &mut self.auto_closers {
                if *p > self.cursor {
                    *p -= 1;
                }
            }
        }

        fn enter(&mut self) {
            let prev = self.cursor.checked_sub(1).map(|i| self.text[i]);
            let between_pair = prev.and_then(closing_bracket).is_some()
                && prev.and_then(closing_bracket) == self.text.get(self.cursor).copied();
            self.insert_at(self.cursor, '\n');
            self.cursor += 1;
            if between_pair {
                self.insert_at(self.cursor, '\n');
            }
        }

        /// Plays the keys that `execute_step` sends.
        fn type_steps(mut self, steps: &[TyperStep]) -> String {
            for step in steps {
                match step {
                    TyperStep::Char(ch) => self.type_char(*ch),
                    TyperStep::BlockOpen(open) => {
                        self.type_char(*open);
                        self.type_char(closing_bracket(*open).unwrap());
                        self.backspace();
                    }
                    TyperStep::Newline { indent } => {
                        self.enter();
                        for ch in indent.chars() {
                            self.type_char(ch);
                        }
                    }
                }
            }
            self.text.into_iter().collect()
        }
    }

    #[test]
    fn typed_blocks_match_the_source_with_and_without_auto_close() {
        let code = "class Solution {\npublic:\n    int f(vector<int>& a) {\n        int s = 0;\n        for (int x : a) {\n            s += x;\n        }\n        return g(\n            s,\n            [](int y) { return y; }\n        );\n    }\n};";
        let steps = build_typer_steps(code);
        assert_eq!(EditorModel::new(true).type_steps(&steps), code);
        assert_eq!(EditorModel::new(false).type_steps(&steps), code);

        // The old plan typed every bracket as a plain key: auto-close left extra closers.
        let old_steps: Vec<TyperStep> = steps
            .iter()
            .map(|s| match s {
                TyperStep::BlockOpen(ch) => TyperStep::Char(*ch),
                other => other.clone(),
            })
            .collect();
        let old = EditorModel::new(true).type_steps(&old_steps);
        assert_ne!(old, code);
        assert!(old.matches('}').count() > code.matches('}').count());
    }

    #[test]
    fn a_stop_between_two_keys_is_seen_at_once() {
        let typer = WindowsKeyTyper::default();
        let generation = typer.reset();
        let start = Instant::now();
        assert!(typer.sleep_unless_stopped(Duration::from_millis(30), generation));
        assert!(start.elapsed() >= Duration::from_millis(30));

        let canceller = typer.clone();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            canceller.cancel_flag.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        assert!(!typer.sleep_unless_stopped(Duration::from_secs(5), generation));
        assert!(start.elapsed() < Duration::from_secs(1));
        stopper.join().unwrap();
        assert!(!typer.wait_for_modifier_release(generation));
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
