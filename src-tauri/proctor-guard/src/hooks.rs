//! Injected hook payload.
//!
//! The DLL is mapped into a proctoring process and `OcGuardInstall` patches the
//! import address table of every loaded module. Calls the agent makes to the
//! window and process enumeration APIs then see a clean desktop:
//!
//! * the OpenCluely HUD is absent from `EnumWindows` / `EnumChildWindows`
//! * `GetWindowDisplayAffinity` reports `WDA_NONE` for it
//! * its class and title read as a normal Chromium widget and an empty string
//! * the OpenCluely PID is absent from Toolhelp and `EnumProcesses` lists
//!
//! The code bytes of user32/kernel32 are never modified, so prologue and
//! integrity scans do not detect the hook. A caller that resolves the APIs
//! through `GetProcAddress` after injection bypasses IAT patching.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows::Win32::Foundation::{CloseHandle, FALSE, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W,
    TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WNDENUMPROC};
use windows::core::BOOL;
use windows::core::PWSTR;

use crate::state;

// ---------------------------------------------------------------------------
// Original function pointers
// ---------------------------------------------------------------------------

static ORIG_ENUM_WINDOWS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENUM_CHILD_WINDOWS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENUM_THREAD_WINDOWS: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISPLAY_AFFINITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_CLASS_NAME: AtomicUsize = AtomicUsize::new(0);
static ORIG_WINDOW_TEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_WINDOW_TEXT_LEN: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_WINDOW: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_WINDOW_EX: AtomicUsize = AtomicUsize::new(0);
static ORIG_PROCESS32_FIRST: AtomicUsize = AtomicUsize::new(0);
static ORIG_PROCESS32_NEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENUM_PROCESSES: AtomicUsize = AtomicUsize::new(0);

static INSTALLED: AtomicBool = AtomicBool::new(false);
static PATCHED_SITES: AtomicUsize = AtomicUsize::new(0);

type EnumWindowsFn = unsafe extern "system" fn(WNDENUMPROC, LPARAM) -> BOOL;
type EnumChildWindowsFn = unsafe extern "system" fn(HWND, WNDENUMPROC, LPARAM) -> BOOL;
type EnumThreadWindowsFn = unsafe extern "system" fn(u32, WNDENUMPROC, LPARAM) -> BOOL;
type DisplayAffinityFn = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;
type ClassNameFn = unsafe extern "system" fn(HWND, PWSTR, i32) -> i32;
type WindowTextFn = unsafe extern "system" fn(HWND, PWSTR, i32) -> i32;
type WindowTextLenFn = unsafe extern "system" fn(HWND) -> i32;
type FindWindowFn = unsafe extern "system" fn(windows::core::PCWSTR, windows::core::PCWSTR) -> HWND;
type FindWindowExFn =
    unsafe extern "system" fn(HWND, HWND, windows::core::PCWSTR, windows::core::PCWSTR) -> HWND;
type Process32Fn = unsafe extern "system" fn(HANDLE, *mut PROCESSENTRY32W) -> BOOL;
type EnumProcessesFn = unsafe extern "system" fn(*mut u32, u32, *mut u32) -> BOOL;

#[inline]
unsafe fn orig<T: Copy>(slot: &AtomicUsize) -> Option<T> {
    let value = slot.load(Ordering::Acquire);
    if value == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&value) })
    }
}

fn is_hud(hwnd: HWND) -> bool {
    let pid = state::hud_pid();
    if pid == 0 {
        return false;
    }
    let mut owner = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
    }
    owner == pid
}

// ---------------------------------------------------------------------------
// Replacements
// ---------------------------------------------------------------------------

struct EnumCtx {
    callback: WNDENUMPROC,
    lparam: LPARAM,
}

unsafe extern "system" fn enum_filter(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &*(lparam.0 as *const EnumCtx) };
    if is_hud(hwnd) {
        return TRUE;
    }
    match ctx.callback {
        Some(callback) => unsafe { callback(hwnd, ctx.lparam) },
        None => TRUE,
    }
}

unsafe extern "system" fn enum_windows_hook(callback: WNDENUMPROC, lparam: LPARAM) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumWindowsFn>(&ORIG_ENUM_WINDOWS) }) else {
        return FALSE;
    };
    if callback.is_none() || state::hud_pid() == 0 {
        return unsafe { original(callback, lparam) };
    }
    let ctx = EnumCtx { callback, lparam };
    unsafe { original(Some(enum_filter), LPARAM(&ctx as *const _ as isize)) }
}

unsafe extern "system" fn enum_child_windows_hook(
    parent: HWND,
    callback: WNDENUMPROC,
    lparam: LPARAM,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumChildWindowsFn>(&ORIG_ENUM_CHILD_WINDOWS) }) else {
        return FALSE;
    };
    if is_hud(parent) {
        return TRUE;
    }
    if callback.is_none() || state::hud_pid() == 0 {
        return unsafe { original(parent, callback, lparam) };
    }
    let ctx = EnumCtx { callback, lparam };
    unsafe { original(parent, Some(enum_filter), LPARAM(&ctx as *const _ as isize)) }
}

unsafe extern "system" fn enum_thread_windows_hook(
    thread_id: u32,
    callback: WNDENUMPROC,
    lparam: LPARAM,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumThreadWindowsFn>(&ORIG_ENUM_THREAD_WINDOWS) }) else {
        return FALSE;
    };
    if callback.is_none() || state::hud_pid() == 0 {
        return unsafe { original(thread_id, callback, lparam) };
    }
    let ctx = EnumCtx { callback, lparam };
    unsafe {
        original(
            thread_id,
            Some(enum_filter),
            LPARAM(&ctx as *const _ as isize),
        )
    }
}

unsafe extern "system" fn display_affinity_hook(hwnd: HWND, affinity: *mut u32) -> BOOL {
    if is_hud(hwnd) {
        if !affinity.is_null() {
            unsafe { *affinity = 0 }; // WDA_NONE
        }
        return TRUE;
    }
    match unsafe { orig::<DisplayAffinityFn>(&ORIG_DISPLAY_AFFINITY) } {
        Some(original) => unsafe { original(hwnd, affinity) },
        None => FALSE,
    }
}

unsafe fn copy_wide(dst: PWSTR, max: i32, src: &[u16]) -> i32 {
    if dst.is_null() || max <= 0 {
        return 0;
    }
    let limit = (max as usize).saturating_sub(1);
    let mut written = 0usize;
    while written < src.len() && src[written] != 0 && written < limit {
        unsafe { dst.0.add(written).write(src[written]) };
        written += 1;
    }
    unsafe { dst.0.add(written).write(0) };
    written as i32
}

unsafe extern "system" fn class_name_hook(hwnd: HWND, buffer: PWSTR, max: i32) -> i32 {
    if is_hud(hwnd) {
        let class = state::hud_class();
        return unsafe { copy_wide(buffer, max, &class) };
    }
    match unsafe { orig::<ClassNameFn>(&ORIG_CLASS_NAME) } {
        Some(original) => unsafe { original(hwnd, buffer, max) },
        None => 0,
    }
}

unsafe extern "system" fn window_text_hook(hwnd: HWND, buffer: PWSTR, max: i32) -> i32 {
    if is_hud(hwnd) {
        if !buffer.is_null() && max > 0 {
            unsafe { buffer.0.write(0) };
        }
        return 0;
    }
    match unsafe { orig::<WindowTextFn>(&ORIG_WINDOW_TEXT) } {
        Some(original) => unsafe { original(hwnd, buffer, max) },
        None => 0,
    }
}

unsafe extern "system" fn window_text_len_hook(hwnd: HWND) -> i32 {
    if is_hud(hwnd) {
        return 0;
    }
    match unsafe { orig::<WindowTextLenFn>(&ORIG_WINDOW_TEXT_LEN) } {
        Some(original) => unsafe { original(hwnd) },
        None => 0,
    }
}

unsafe extern "system" fn find_window_hook(
    class: windows::core::PCWSTR,
    title: windows::core::PCWSTR,
) -> HWND {
    let Some(original) = (unsafe { orig::<FindWindowFn>(&ORIG_FIND_WINDOW) }) else {
        return HWND(std::ptr::null_mut());
    };
    let found = unsafe { original(class, title) };
    if !found.0.is_null() && is_hud(found) {
        return HWND(std::ptr::null_mut());
    }
    found
}

unsafe extern "system" fn find_window_ex_hook(
    parent: HWND,
    child_after: HWND,
    class: windows::core::PCWSTR,
    title: windows::core::PCWSTR,
) -> HWND {
    let Some(original) = (unsafe { orig::<FindWindowExFn>(&ORIG_FIND_WINDOW_EX) }) else {
        return HWND(std::ptr::null_mut());
    };
    let found = unsafe { original(parent, child_after, class, title) };
    if !found.0.is_null() && is_hud(found) {
        return HWND(std::ptr::null_mut());
    }
    found
}

fn entry_pid(entry: *const PROCESSENTRY32W) -> u32 {
    if entry.is_null() {
        return 0;
    }
    unsafe { (*entry).th32ProcessID }
}

unsafe extern "system" fn process32_first_hook(
    snapshot: HANDLE,
    entry: *mut PROCESSENTRY32W,
) -> BOOL {
    let Some(original) = (unsafe { orig::<Process32Fn>(&ORIG_PROCESS32_FIRST) }) else {
        return FALSE;
    };
    let hidden = state::hud_pid();
    loop {
        let ok = unsafe { original(snapshot, entry) };
        if !ok.as_bool() || hidden == 0 || entry_pid(entry) != hidden {
            return ok;
        }
    }
}

unsafe extern "system" fn process32_next_hook(
    snapshot: HANDLE,
    entry: *mut PROCESSENTRY32W,
) -> BOOL {
    let Some(original) = (unsafe { orig::<Process32Fn>(&ORIG_PROCESS32_NEXT) }) else {
        return FALSE;
    };
    let hidden = state::hud_pid();
    loop {
        let ok = unsafe { original(snapshot, entry) };
        if !ok.as_bool() || hidden == 0 || entry_pid(entry) != hidden {
            return ok;
        }
    }
}

unsafe extern "system" fn enum_processes_hook(
    buffer: *mut u32,
    bytes: u32,
    needed: *mut u32,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumProcessesFn>(&ORIG_ENUM_PROCESSES) }) else {
        return FALSE;
    };
    let ok = unsafe { original(buffer, bytes, needed) };
    if !ok.as_bool() || buffer.is_null() || needed.is_null() {
        return ok;
    }
    let hidden = state::hud_pid();
    if hidden == 0 {
        return ok;
    }
    let count = (unsafe { *needed } / 4) as usize;
    let mut write = 0usize;
    for read in 0..count {
        let pid = unsafe { *buffer.add(read) };
        if pid != hidden {
            unsafe { *buffer.add(write) = pid };
            write += 1;
        }
    }
    unsafe { *needed = (write * 4) as u32 };
    TRUE
}

// ---------------------------------------------------------------------------
// IAT patching
// ---------------------------------------------------------------------------

#[repr(C)]
struct ImportDescriptor {
    original_first_thunk: u32,
    time_date_stamp: u32,
    forwarder_chain: u32,
    name: u32,
    first_thunk: u32,
}

fn pointer_slot_protect(slot: *mut usize, value: usize) -> bool {
    use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
    let mut old = PAGE_PROTECTION_FLAGS(0);
    unsafe {
        if VirtualProtect(
            slot as *const _,
            size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
        .is_err()
        {
            return false;
        }
        std::ptr::write_unaligned(slot, value);
        let mut ignored = PAGE_PROTECTION_FLAGS(0);
        let _ = VirtualProtect(slot as *const _, size_of::<usize>(), old, &mut ignored);
    }
    true
}

unsafe fn patch_iat(base: *mut u8, targets: &[(&[u8], usize, &AtomicUsize)]) -> usize {
    if base.is_null() {
        return 0;
    }
    let dos_magic = unsafe { *(base as *const u16) };
    if dos_magic != 0x5A4D {
        return 0;
    }
    let nt_offset = unsafe { *(base.add(0x3C) as *const u32) } as usize;
    let nt = unsafe { base.add(nt_offset) };
    if unsafe { *(nt as *const u32) } != 0x0000_4550 {
        return 0;
    }
    let optional = unsafe { nt.add(24) };
    let magic = unsafe { *(optional as *const u16) };
    // DataDirectory[1] is the import table; entry 0 is the export table.
    let data_dir = match magic {
        0x20B => unsafe { optional.add(120) }, // PE32+
        0x10B => unsafe { optional.add(104) }, // PE32
        _ => return 0,
    };
    let size_of_image = unsafe { *(optional.add(56) as *const u32) } as usize;
    let import_rva = unsafe { *(data_dir as *const u32) } as usize;
    if import_rva == 0 || import_rva >= size_of_image {
        return 0;
    }

    let mut patched = 0usize;
    let mut descriptor = unsafe { base.add(import_rva) } as *const ImportDescriptor;
    for _descriptor_index in 0..512 {
        let desc = unsafe { &*descriptor };
        if desc.name == 0 || desc.name as usize >= size_of_image {
            break;
        }
        let lookup_rva = if desc.original_first_thunk != 0 {
            desc.original_first_thunk
        } else {
            desc.first_thunk
        };
        if lookup_rva == 0
            || desc.first_thunk == 0
            || lookup_rva as usize >= size_of_image
            || desc.first_thunk as usize >= size_of_image
        {
            descriptor = unsafe { descriptor.add(1) };
            continue;
        }
        let names = unsafe { base.add(lookup_rva as usize) } as *const usize;
        let slots = unsafe { base.add(desc.first_thunk as usize) } as *mut usize;
        for index in 0..16_384usize {
            let name_entry = unsafe { std::ptr::read_unaligned(names.add(index)) };
            if name_entry == 0 {
                break;
            }
            if name_entry & 0x8000_0000 == 0 {
                let name_rva = (name_entry & 0x7FFF_FFFF) as usize;
                if name_rva + 2 >= size_of_image {
                    continue;
                }
                let hint_name = unsafe { base.add(name_rva) } as *const u8;
                let c_name = unsafe { std::ffi::CStr::from_ptr(hint_name.add(2) as *const i8) };
                let bytes = c_name.to_bytes();
                if let Some((_, replacement, original)) =
                    targets.iter().find(|(name, _, _)| *name == bytes)
                {
                    let slot = unsafe { slots.add(index) };
                    let current = unsafe { std::ptr::read_unaligned(slot) };
                    if current != *replacement && pointer_slot_protect(slot, *replacement) {
                        record_site(slot as usize, current);
                        let _ = original.compare_exchange(
                            0,
                            current,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        );
                        patched += 1;
                    }
                }
            }
        }
        descriptor = unsafe { descriptor.add(1) };
    }
    patched
}

fn hook_addr(hook: *const ()) -> usize {
    hook as usize
}

fn target_table() -> [(&'static [u8], usize, &'static AtomicUsize); 12] {
    [
        (
            b"EnumWindows",
            hook_addr(enum_windows_hook as *const ()),
            &ORIG_ENUM_WINDOWS,
        ),
        (
            b"EnumChildWindows",
            hook_addr(enum_child_windows_hook as *const ()),
            &ORIG_ENUM_CHILD_WINDOWS,
        ),
        (
            b"EnumThreadWindows",
            hook_addr(enum_thread_windows_hook as *const ()),
            &ORIG_ENUM_THREAD_WINDOWS,
        ),
        (
            b"GetWindowDisplayAffinity",
            hook_addr(display_affinity_hook as *const ()),
            &ORIG_DISPLAY_AFFINITY,
        ),
        (
            b"GetClassNameW",
            hook_addr(class_name_hook as *const ()),
            &ORIG_CLASS_NAME,
        ),
        (
            b"GetWindowTextW",
            hook_addr(window_text_hook as *const ()),
            &ORIG_WINDOW_TEXT,
        ),
        (
            b"GetWindowTextLengthW",
            hook_addr(window_text_len_hook as *const ()),
            &ORIG_WINDOW_TEXT_LEN,
        ),
        (
            b"FindWindowW",
            hook_addr(find_window_hook as *const ()),
            &ORIG_FIND_WINDOW,
        ),
        (
            b"FindWindowExW",
            hook_addr(find_window_ex_hook as *const ()),
            &ORIG_FIND_WINDOW_EX,
        ),
        (
            b"Process32FirstW",
            hook_addr(process32_first_hook as *const ()),
            &ORIG_PROCESS32_FIRST,
        ),
        (
            b"Process32NextW",
            hook_addr(process32_next_hook as *const ()),
            &ORIG_PROCESS32_NEXT,
        ),
        (
            b"EnumProcesses",
            hook_addr(enum_processes_hook as *const ()),
            &ORIG_ENUM_PROCESSES,
        ),
    ]
}

fn module_bases() -> Vec<*mut u8> {
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0)
        else {
            return Vec::new();
        };
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut bases = Vec::new();
        if Module32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                bases.push(entry.modBaseAddr);
                entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
                if Module32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        bases
    }
}

static RESTORE: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Patches every module's import table. Idempotent, and retries briefly to
/// catch a module that the target loads right after injection.
pub fn install_hooks() -> usize {
    if INSTALLED.load(Ordering::Acquire) {
        return PATCHED_SITES.load(Ordering::Acquire);
    }
    let targets = target_table();
    let mut patched = 0usize;
    for attempt in 0..10 {
        for base in module_bases() {
            patched += unsafe { patch_iat(base, &targets) };
        }
        if patched > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
    }
    INSTALLED.store(true, Ordering::Release);
    PATCHED_SITES.store(patched, Ordering::Release);
    patched
}

pub fn uninstall_hooks() -> usize {
    let Ok(mut sites) = RESTORE.lock() else {
        return 0;
    };
    let mut restored = 0usize;
    for (slot, original) in sites.drain(..) {
        if pointer_slot_protect(slot as *mut usize, original) {
            restored += 1;
        }
    }
    INSTALLED.store(false, Ordering::Release);
    restored
}

// Record patched sites for an orderly uninstall. The patcher calls this right
// after a successful write; `patch_iat` is the only writer.
pub(crate) fn record_site(slot: usize, original: usize) {
    if let Ok(mut sites) = RESTORE.lock() {
        sites.push((slot, original));
    }
}

// ---------------------------------------------------------------------------
// Exports called by the injector
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "system" fn OcGuardInstall() -> i32 {
    install_hooks() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn OcGuardUninstall() -> i32 {
    uninstall_hooks() as i32
}

/// Version probe used by the guard to confirm a live payload.
#[unsafe(no_mangle)]
pub extern "system" fn OcGuardPing() -> u32 {
    0x0C6D_0001
}

/// Number of import slots patched. The injector reports zero as a failure.
#[unsafe(no_mangle)]
pub extern "system" fn OcGuardPatched() -> u32 {
    PATCHED_SITES.load(Ordering::Acquire) as u32
}
