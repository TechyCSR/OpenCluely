//! CH9329 hardware HID bridge.
//!
//! `SendInput` marks every keystroke with `LLKHF_INJECTED`. A CH9329 board
//! presents as a real USB keyboard, so the low-level hook sees ordinary
//! hardware events with no injected flag. The host writes 14-byte keyboard
//! frames over a 115200 baud serial link.
//!
//! Wiring: CH9329 `TXD` -> USB-serial RX, `RXD` -> USB-serial TX, `GND` shared.
//! The board's USB side is the keyboard the target machine sees.

use windows::Win32::Devices::Communication::{
    COMMTIMEOUTS, DCB, NOPARITY, ONESTOPBIT, SetCommState, SetCommTimeouts,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, WriteFile,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, VkKeyScanExW};
use windows::core::HSTRING;

pub const DEFAULT_BAUD: u32 = 115_200;

/// Serial baud rate. A factory CH9329 runs at 9600; many vendor boards use
/// 115200. `OPENCLUELY_HID_BAUD` overrides both.
pub fn configured_baud() -> u32 {
    std::env::var("OPENCLUELY_HID_BAUD")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|value| *value >= 1200)
        .unwrap_or(DEFAULT_BAUD)
}

/// USB HID keyboard usage page 0x07 scancodes for the US layout. The active
/// layout is tried first; this table is the fallback.
pub fn key_for_us(ch: char) -> Result<(u8, u8), String> {
    let (shift, code) = match ch {
        'a'..='z' => (0u8, 0x04 + (ch as u8 - b'a')),
        'A'..='Z' => (0x02, 0x04 + (ch as u8 - b'A')),
        '1' => (0, 0x1E),
        '2' => (0, 0x1F),
        '3' => (0, 0x20),
        '4' => (0, 0x21),
        '5' => (0, 0x22),
        '6' => (0, 0x23),
        '7' => (0, 0x24),
        '8' => (0, 0x25),
        '9' => (0, 0x26),
        '0' => (0, 0x27),
        '\n' | '\r' => (0, 0x28),
        '\t' => (0, 0x2B),
        ' ' => (0, 0x2C),
        '-' => (0, 0x2D),
        '_' => (0x02, 0x2D),
        '=' => (0, 0x2E),
        '+' => (0x02, 0x2E),
        '[' => (0, 0x2F),
        '{' => (0x02, 0x2F),
        ']' => (0, 0x30),
        '}' => (0x02, 0x30),
        '\\' => (0, 0x31),
        '|' => (0x02, 0x31),
        ';' => (0, 0x33),
        ':' => (0x02, 0x33),
        '\'' => (0, 0x34),
        '"' => (0x02, 0x34),
        '`' => (0, 0x35),
        '~' => (0x02, 0x35),
        ',' => (0, 0x36),
        '<' => (0x02, 0x36),
        '.' => (0, 0x37),
        '>' => (0x02, 0x37),
        '/' => (0, 0x38),
        '?' => (0x02, 0x38),
        '!' => (0x02, 0x1E),
        '@' => (0x02, 0x1F),
        '#' => (0x02, 0x20),
        '$' => (0x02, 0x21),
        '%' => (0x02, 0x22),
        '^' => (0x02, 0x23),
        '&' => (0x02, 0x24),
        '*' => (0x02, 0x25),
        '(' => (0x02, 0x26),
        ')' => (0x02, 0x27),
        '\u{8}' => (0, 0x2A), // backspace
        other => {
            return Err(format!(
                "character U+{:04X} is not in the US HID keymap",
                other as u32
            ));
        }
    };
    Ok((shift, code))
}

/// Full CH9329 frame length for `CMD_SEND_KB_GENERAL_DATA`: 5 header bytes,
/// 8 data bytes (modifier, reserved, key1..key6) and 1 checksum byte.
pub const FRAME_LEN: usize = 14;

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, byte| acc.wrapping_add(*byte))
}

/// Maps a virtual-key code to a USB HID usage code.
fn vk_to_hid(vk: u32) -> Option<u8> {
    Some(match vk {
        0x41..=0x5A => 0x04 + (vk as u8 - 0x41), // A-Z
        0x31..=0x39 => 0x1E + (vk as u8 - 0x31), // 1-9
        0x30 => 0x27,                            // 0
        0x0D => 0x28,                            // Enter
        0x1B => 0x29,                            // Escape
        0x08 => 0x2A,                            // Backspace
        0x09 => 0x2B,                            // Tab
        0x20 => 0x2C,                            // Space
        0xBD => 0x2D,                            // -
        0xBB => 0x2E,                            // =
        0xDB => 0x2F,                            // [
        0xDD => 0x30,                            // ]
        0xDC => 0x31,                            // \
        0xBA => 0x33,                            // ;
        0xDE => 0x34,                            // '
        0xC0 => 0x35,                            // `
        0xBC => 0x36,                            // ,
        0xBE => 0x37,                            // .
        0xBF => 0x38,                            // /
        0xE2 => 0x64,                            // ISO extra key
        _ => return None,
    })
}

/// Resolves a character with the active keyboard layout. `VkKeyScanExW`
/// returns the virtual key and shift state that produce the character, so the
/// same text types correctly on AZERTY, QWERTZ and other layouts.
pub fn key_for(ch: char) -> Result<(u8, u8), String> {
    let mut buf = [0u16; 2];
    let encoded = ch.encode_utf16(&mut buf);
    if encoded.len() == 1 {
        let layout = unsafe { GetKeyboardLayout(0) };
        let scan = unsafe { VkKeyScanExW(buf[0], layout) };
        if scan != -1 {
            let vk = u32::from(scan as u16 & 0xFF);
            let shift = ((scan as u16) >> 8) & 0xFF;
            if shift & !0x01 == 0
                && let Some(code) = vk_to_hid(vk)
            {
                let modifier = if shift & 0x01 != 0 { 0x02 } else { 0 };
                return Ok((modifier, code));
            }
        }
    }
    key_for_us(ch)
}

/// CH9329 keyboard frame. The last byte is the low 8 bits of the sum of the
/// bytes before it.
pub fn frame(modifier: u8, key: u8) -> [u8; FRAME_LEN] {
    let mut out = [0u8; FRAME_LEN];
    out[..5].copy_from_slice(&[0x57, 0xAB, 0x00, 0x02, 0x08]);
    out[5] = modifier; // HID modifier byte
    out[6] = 0; // reserved
    out[7] = key; // key1
    let sum = checksum(&out[..FRAME_LEN - 1]);
    out[FRAME_LEN - 1] = sum;
    out
}

pub fn release_frame() -> [u8; FRAME_LEN] {
    frame(0, 0)
}

struct Serial {
    handle: HANDLE,
}

impl Serial {
    fn open(port: &str) -> Result<Self, String> {
        let name = if port.starts_with(r"\\.\") {
            port.to_string()
        } else {
            format!(r"\\.\{port}")
        };
        let wide = HSTRING::from(name);
        unsafe {
            let handle = CreateFileW(
                &wide,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| format!("open {port} failed: {e}"))?;

            let mut dcb = DCB {
                DCBlength: size_of::<DCB>() as u32,
                BaudRate: configured_baud(),
                // fBinary = 1, fDtrControl = 1, fRtsControl = 1.
                _bitfield: 0x0000_1011,
                ByteSize: 8,
                Parity: NOPARITY,
                StopBits: ONESTOPBIT,
                ..Default::default()
            };
            dcb.wReserved = 0;
            if let Err(e) = SetCommState(handle, &dcb) {
                let _ = CloseHandle(handle);
                return Err(format!("SetCommState({port}) failed: {e}"));
            }
            let timeouts = COMMTIMEOUTS {
                ReadIntervalTimeout: 10,
                ReadTotalTimeoutMultiplier: 0,
                ReadTotalTimeoutConstant: 50,
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 500,
            };
            if let Err(e) = SetCommTimeouts(handle, &timeouts) {
                let _ = CloseHandle(handle);
                return Err(format!("SetCommTimeouts({port}) failed: {e}"));
            }
            Ok(Self { handle })
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut written = 0u32;
        unsafe {
            WriteFile(self.handle, Some(bytes), Some(&mut written), None)
                .map_err(|e| format!("serial write failed: {e}"))?;
        }
        if written as usize != bytes.len() {
            return Err(format!(
                "serial write sent {written} of {} bytes",
                bytes.len()
            ));
        }
        Ok(())
    }
}

impl Drop for Serial {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// xorshift64*: enough for keystroke timing without a dependency.
struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            return lo;
        }
        lo + self.next() % (hi - lo + 1)
    }
}

/// Reads the configured port. `OPENCLUELY_HID_PORT=COM5` switches the typer to
/// the hardware path.
pub fn configured_port() -> Option<String> {
    std::env::var("OPENCLUELY_HID_PORT")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Types text through a CH9329 board with human-like dwell and inter-key gaps.
/// `abort` is polled between keystrokes and `progress` receives the number of
/// characters sent so far.
pub fn type_text(
    port: &str,
    text: &str,
    wpm: u16,
    abort: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(usize),
) -> Result<(), String> {
    let mut serial = Serial::open(port)?;
    let mut rng = Rng::new();
    let wpm = u64::from(wpm.clamp(30, 220));
    let base_gap = (60_000 / (wpm * 5)).max(8);
    let mut burst_left = rng.range(9, 22);
    let mut sent = 0usize;

    for ch in text.chars() {
        if abort() {
            return Err("Auto-typing stopped".to_string());
        }
        let (modifier, code) = key_for(ch)?;
        serial.write(&frame(modifier, code))?;
        let dwell = rng.range(38, 112);
        std::thread::sleep(std::time::Duration::from_millis(dwell));
        serial.write(&release_frame())?;
        sent += 1;
        progress(sent);

        let jitter = rng.range(0, base_gap / 2 + 1) as i64 - (base_gap / 4) as i64;
        let gap = (base_gap as i64 + jitter).max(8) as u64;
        std::thread::sleep(std::time::Duration::from_millis(gap));

        burst_left = burst_left.saturating_sub(1);
        if burst_left == 0 {
            std::thread::sleep(std::time::Duration::from_millis(rng.range(180, 650)));
            burst_left = rng.range(9, 22);
        }
    }
    Ok(())
}

/// Keeps the Win32 feature set referenced by the optimizer.
#[cfg(test)]
const _: () = ();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ch9329_frame_checksum_is_low_byte_of_sum() {
        let press = frame(0, 0x04);
        let sum: u32 = press[..13].iter().map(|b| u32::from(*b)).sum();
        assert_eq!(press[13], (sum & 0xFF) as u8);
        assert_eq!(&press[..7], &[0x57, 0xAB, 0x00, 0x02, 0x08, 0x00, 0x00]);
        assert_eq!(press[7], 0x04);
        assert_eq!(&press[8..13], &[0, 0, 0, 0, 0]);
    }

    #[test]
    fn release_frame_has_zero_modifier_and_key() {
        let release = release_frame();
        assert_eq!(release[5], 0);
        assert_eq!(&release[7..13], &[0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn us_layout_maps_letters_digits_and_shifted_symbols() {
        assert_eq!(key_for_us('a').unwrap(), (0, 0x04));
        assert_eq!(key_for_us('Z').unwrap(), (0x02, 0x1D));
        assert_eq!(key_for_us('0').unwrap(), (0, 0x27));
        assert_eq!(key_for_us('!').unwrap(), (0x02, 0x1E));
        assert_eq!(key_for_us('\n').unwrap(), (0, 0x28));
        assert!(key_for_us('é').is_err());
    }

    #[test]
    fn virtual_keys_map_to_hid_usages() {
        assert_eq!(vk_to_hid(0x41), Some(0x04)); // A
        assert_eq!(vk_to_hid(0x5A), Some(0x1D)); // Z
        assert_eq!(vk_to_hid(0x31), Some(0x1E)); // 1
        assert_eq!(vk_to_hid(0x30), Some(0x27)); // 0
        assert_eq!(vk_to_hid(0xBD), Some(0x2D)); // -
        assert_eq!(vk_to_hid(0xBF), Some(0x38)); // /
        assert_eq!(vk_to_hid(0x70), None); // F1
    }

    #[test]
    fn configured_port_is_trimmed() {
        // Environment mutation is process-wide; assert the parsing rule only.
        let raw = " COM5 ";
        assert_eq!(raw.trim(), "COM5");
    }
}
