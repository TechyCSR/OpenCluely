//! Shared state between the OpenCluely process and the injected hook DLL.
//!
//! The hook DLL needs to know which process owns the HUD, and which window
//! class to report for it. A page-file mapping named in the local session
//! namespace carries both. The mapping is created before the first injection.

use std::sync::atomic::{AtomicPtr, Ordering};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, OpenFileMappingW,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::HSTRING;

/// Neutral object name. It must not contain the product name: an agent that
/// lists session objects should not be able to match it.
pub const STATE_NAME: &str = "Local\\{0E7B4C1D-3C2A-4F6E-9B2D-6A1F5C8E7D93}";
pub const STATE_SIZE: usize = 4096;
pub const STATE_MAGIC: u32 = 0x4F43_4753; // "OCGS"
pub const STATE_VERSION: u32 = 1;
pub const FLAG_ACTIVE: u32 = 1;

const CLASS_CHARS: usize = 64;
const HEADER_BYTES: usize = 16 + CLASS_CHARS * 2;

#[repr(C)]
pub struct GuardState {
    pub magic: u32,
    pub version: u32,
    pub app_pid: u32,
    pub flags: u32,
    pub class_name: [u16; CLASS_CHARS],
    pub reserved: [u8; STATE_SIZE - HEADER_BYTES],
}

impl GuardState {
    pub fn is_valid(&self) -> bool {
        self.magic == STATE_MAGIC && self.version == STATE_VERSION
    }

    pub fn active(&self) -> bool {
        self.is_valid() && (self.flags & FLAG_ACTIVE) != 0 && self.app_pid != 0
    }
}

const _: () = assert!(size_of::<GuardState>() == STATE_SIZE);

/// Writable mapping owned by the guard process.
pub struct StateWriter {
    handle: HANDLE,
    view: *mut GuardState,
}

// The handle and view are process-wide resources; moving them to the watcher
// thread is safe because only the writer touches the mapping.
unsafe impl Send for StateWriter {}

impl StateWriter {
    /// Creates the mapping. An existing mapping from a crashed instance is
    /// opened instead, then reset to this process.
    pub fn create(app_pid: u32) -> Result<Self, String> {
        let name = HSTRING::from(STATE_NAME);
        unsafe {
            let handle = match CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                STATE_SIZE as u32,
                &name,
            ) {
                Ok(handle) => handle,
                Err(create_err) => OpenFileMappingW(
                    FILE_MAP_READ.0 | FILE_MAP_WRITE.0,
                    false,
                    &name,
                )
                .map_err(|open_err| {
                    format!("create guard mapping failed ({create_err}); open failed ({open_err})")
                })?,
            };
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, 0);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return Err("MapViewOfFile returned a null view".to_string());
            }
            let state = view.Value as *mut GuardState;
            std::ptr::write_bytes(state.cast::<u8>(), 0, STATE_SIZE);
            (*state).magic = STATE_MAGIC;
            (*state).version = STATE_VERSION;
            (*state).app_pid = app_pid;
            Self::copy_class(&mut (*state).class_name, "Chrome_WidgetWin_0");
            Ok(Self {
                handle,
                view: state,
            })
        }
    }

    fn copy_class(dst: &mut [u16; CLASS_CHARS], name: &str) {
        let mut encoded: Vec<u16> = name.encode_utf16().take(CLASS_CHARS - 1).collect();
        encoded.push(0);
        dst[..encoded.len()].copy_from_slice(&encoded);
    }

    pub fn set_app_pid(&mut self, pid: u32) {
        unsafe { (*self.view).app_pid = pid };
    }

    pub fn set_active(&mut self, active: bool) {
        unsafe {
            if active {
                (*self.view).flags |= FLAG_ACTIVE;
            } else {
                (*self.view).flags &= !FLAG_ACTIVE;
            }
        }
    }

    pub fn set_class_name(&mut self, name: &str) {
        unsafe { Self::copy_class(&mut (*self.view).class_name, name) };
    }
}

impl Drop for StateWriter {
    fn drop(&mut self) {
        unsafe {
            let view = windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            };
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(self.handle);
        }
    }
}

static READER: AtomicPtr<GuardState> = AtomicPtr::new(std::ptr::null_mut());

/// Read-only view used inside the injected process. The mapping is opened once
/// and kept for the life of the process.
pub fn mapped_state() -> *const GuardState {
    let cached = READER.load(Ordering::Acquire);
    if !cached.is_null() {
        return cached;
    }
    unsafe {
        let name = HSTRING::from(STATE_NAME);
        let Ok(handle) = OpenFileMappingW(FILE_MAP_READ.0, false, &name) else {
            return std::ptr::null();
        };
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            let _ = CloseHandle(handle);
            return std::ptr::null();
        }
        // The handle stays open on purpose: the view remains valid while it is.
        let ptr = view.Value as *mut GuardState;
        let _ = READER.compare_exchange(
            std::ptr::null_mut(),
            ptr,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        READER.load(Ordering::Acquire)
    }
}

/// PID of the OpenCluely process, or 0 when no mapping exists.
pub fn hud_pid() -> u32 {
    let ptr = mapped_state();
    if ptr.is_null() {
        return 0;
    }
    unsafe {
        let state = &*ptr;
        if state.active() { state.app_pid } else { 0 }
    }
}

/// Class name the hook reports for HUD windows.
pub fn hud_class() -> [u16; CLASS_CHARS] {
    let ptr = mapped_state();
    if ptr.is_null() {
        return [0; CLASS_CHARS];
    }
    unsafe { (*ptr).class_name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_is_one_page_and_layout_is_stable() {
        assert_eq!(size_of::<GuardState>(), 4096);
        assert_eq!(std::mem::offset_of!(GuardState, class_name), 16);
        assert_eq!(std::mem::offset_of!(GuardState, reserved), 144);
    }

    #[test]
    fn class_copy_truncates_and_nulls() {
        let mut buf = [0u16; CLASS_CHARS];
        StateWriter::copy_class(&mut buf, "Chrome_WidgetWin_0");
        let end = buf.iter().position(|c| *c == 0).unwrap();
        assert_eq!(end, "Chrome_WidgetWin_0".encode_utf16().count());
    }
}
