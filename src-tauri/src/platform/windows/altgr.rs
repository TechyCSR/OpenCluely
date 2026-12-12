//! AltGr guard for the Ctrl+Alt+Q panic shortcut.
//!
//! Windows reports AltGr as Ctrl+Alt. On layouts such as German, AltGr+Q types "@", so the
//! Ctrl+Alt+Q hotkey fires, swallows the key and runs the panic clear in the middle of typing.
//! When the right Alt key is down and the layout makes a character for AltGr+Q, the press is
//! typing: the character goes to the focused window and the shortcut does not run.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyExW, SendInput, ToUnicodeEx,
    VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_MENU, VK_Q, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// ToUnicodeEx flag: keep the keyboard state of the calling thread (Windows 10 1607 and later).
const TO_UNICODE_KEEP_STATE: u32 = 0x4;

/// The text that AltGr + `vk` types on `layout`. `None` when the key makes no character on that
/// layout, or when it is a dead key.
pub fn altgr_text(vk: VIRTUAL_KEY, layout: HKL) -> Option<String> {
    let mut keys = [0u8; 256];
    for key in [VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU] {
        keys[usize::from(key.0)] = 0x80;
    }
    let mut buf = [0u16; 8];
    // SAFETY: value arguments and stack buffers that live for the whole call.
    let len = unsafe {
        let scan = MapVirtualKeyExW(u32::from(vk.0), MAPVK_VK_TO_VSC, Some(layout));
        ToUnicodeEx(
            u32::from(vk.0),
            scan,
            &keys,
            &mut buf,
            TO_UNICODE_KEEP_STATE,
            Some(layout),
        )
    };
    // A dead key gives a negative length, and no character gives 0.
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?.min(buf.len());
    let text = String::from_utf16(&buf[..len]).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

/// Keyboard layout of the window that has the focus, which is where the user types.
fn focused_layout() -> HKL {
    // SAFETY: with no foreground window the thread id is 0, and GetKeyboardLayout(0) returns the
    // layout of the calling thread.
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) }
}

/// Types `text` into the focused window as Unicode key events.
fn type_text(text: &str) {
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|unit| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            })
        })
        .collect();
    if !inputs.is_empty() {
        // SAFETY: `inputs` is a valid slice of keyboard INPUT structs.
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    }
}

/// Call on a Ctrl+Alt+Q hotkey press. Returns true when the press was AltGr+Q typing: the
/// character was typed into the focused window, and the shortcut must not run.
pub fn retype_altgr_q() -> bool {
    // SAFETY: GetAsyncKeyState has no preconditions.
    let right_alt_down = unsafe { GetAsyncKeyState(i32::from(VK_RMENU.0)) } < 0;
    if !right_alt_down {
        return false;
    }
    match altgr_text(VK_Q, focused_layout()) {
        Some(text) => {
            type_text(&text);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayoutList, KLF_NOTELLSHELL, LoadKeyboardLayoutW, UnloadKeyboardLayout, VK_E,
    };
    use windows::core::{PCWSTR, w};

    fn loaded_layouts() -> Vec<HKL> {
        // SAFETY: the first call only counts; the second fills a buffer of that size.
        unsafe {
            let count = GetKeyboardLayoutList(None).max(0) as usize;
            let mut list = vec![HKL::default(); count];
            let filled = GetKeyboardLayoutList(Some(&mut list)).max(0) as usize;
            list.truncate(filled);
            list
        }
    }

    /// Loads a keyboard layout for the test and unloads it again, unless it was loaded before.
    fn with_layout(id: PCWSTR, check: impl FnOnce(HKL)) {
        let before = loaded_layouts();
        // SAFETY: `id` is a static wide string.
        let layout = unsafe { LoadKeyboardLayoutW(id, KLF_NOTELLSHELL) }.expect("load layout");
        check(layout);
        if !before.contains(&layout) {
            // SAFETY: the test loaded this layout itself.
            let _ = unsafe { UnloadKeyboardLayout(layout) };
        }
    }

    #[test]
    fn german_altgr_keys_type_their_characters() {
        with_layout(w!("00000407"), |layout| {
            assert_eq!(altgr_text(VK_Q, layout).as_deref(), Some("@"));
            assert_eq!(altgr_text(VK_E, layout).as_deref(), Some("\u{20ac}"));
        });
    }

    #[test]
    fn us_layout_has_no_altgr_q_character() {
        with_layout(w!("00000409"), |layout| {
            assert_eq!(altgr_text(VK_Q, layout), None);
        });
    }
}
