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
//! * the payload DLL itself is absent from module lists and `GetModuleHandleW`
//!
//! The code bytes of user32/kernel32 are never modified, so prologue and
//! integrity scans do not detect the hook. A caller that resolves an API with
//! `GetProcAddress` after injection gets the replacement, and a watchdog
//! re-patches modules that the target loads later.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{
    CloseHandle, FALSE, FARPROC, HANDLE, HMODULE, HWND, LPARAM, TRUE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W,
    TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetProcessId};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WNDENUMPROC};
use windows::core::{BOOL, PCSTR, PCWSTR, PWSTR};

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
static ORIG_K32_ENUM_PROCESSES: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_PROC_ADDRESS: AtomicUsize = AtomicUsize::new(0);
static ORIG_LDR_GET_PROCEDURE_ADDRESS: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENUM_PROCESS_MODULES: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENUM_PROCESS_MODULES_EX: AtomicUsize = AtomicUsize::new(0);
static ORIG_K32_ENUM_PROCESS_MODULES: AtomicUsize = AtomicUsize::new(0);
static ORIG_K32_ENUM_PROCESS_MODULES_EX: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE32_FIRST: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE32_NEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE_HANDLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE_HANDLE_EX: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE_FILE_NAME: AtomicUsize = AtomicUsize::new(0);
static ORIG_NT_QUERY_SYSTEM_INFORMATION: AtomicUsize = AtomicUsize::new(0);
static ORIG_WINDOW_THREAD_PID: AtomicUsize = AtomicUsize::new(0);
static ORIG_CLASS_NAME_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_WINDOW_TEXT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_WINDOW_TEXT_LEN_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_PC_TO_FILE_HEADER: AtomicUsize = AtomicUsize::new(0);
static ORIG_NT_USER_BUILD_HWND_LIST: AtomicUsize = AtomicUsize::new(0);
static ORIG_NT_USER_QUERY_WINDOW: AtomicUsize = AtomicUsize::new(0);

static INSTALLED: AtomicBool = AtomicBool::new(false);
static WATCHDOG: AtomicBool = AtomicBool::new(false);
static STOP_WATCHDOG: AtomicBool = AtomicBool::new(false);
static PEB_UNLINKED: AtomicBool = AtomicBool::new(false);
static HASH_UNLINKED: AtomicBool = AtomicBool::new(false);
static PATCHED_SITES: AtomicUsize = AtomicUsize::new(0);
static OWN_BASE: AtomicUsize = AtomicUsize::new(0);

type EnumWindowsFn = unsafe extern "system" fn(WNDENUMPROC, LPARAM) -> BOOL;
type EnumChildWindowsFn = unsafe extern "system" fn(HWND, WNDENUMPROC, LPARAM) -> BOOL;
type EnumThreadWindowsFn = unsafe extern "system" fn(u32, WNDENUMPROC, LPARAM) -> BOOL;
type DisplayAffinityFn = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;
type ClassNameFn = unsafe extern "system" fn(HWND, PWSTR, i32) -> i32;
type WindowTextFn = unsafe extern "system" fn(HWND, PWSTR, i32) -> i32;
type WindowTextLenFn = unsafe extern "system" fn(HWND) -> i32;
type FindWindowFn = unsafe extern "system" fn(PCWSTR, PCWSTR) -> HWND;
type FindWindowExFn = unsafe extern "system" fn(HWND, HWND, PCWSTR, PCWSTR) -> HWND;
type Process32Fn = unsafe extern "system" fn(HANDLE, *mut PROCESSENTRY32W) -> BOOL;
type EnumProcessesFn = unsafe extern "system" fn(*mut u32, u32, *mut u32) -> BOOL;
type GetProcAddressFn = unsafe extern "system" fn(HMODULE, PCSTR) -> FARPROC;
type LdrGetProcedureAddressFn =
    unsafe extern "system" fn(HMODULE, *const AnsiString, u32, *mut *mut std::ffi::c_void) -> i32;
type EnumProcessModulesFn = unsafe extern "system" fn(HANDLE, *mut HMODULE, u32, *mut u32) -> BOOL;
type EnumProcessModulesExFn =
    unsafe extern "system" fn(HANDLE, *mut HMODULE, u32, *mut u32, u32) -> BOOL;
type Module32Fn = unsafe extern "system" fn(HANDLE, *mut MODULEENTRY32W) -> BOOL;
type GetModuleHandleFn = unsafe extern "system" fn(PCWSTR) -> HMODULE;
type GetModuleHandleExFn = unsafe extern "system" fn(u32, PCWSTR, *mut HMODULE) -> BOOL;
type GetModuleFileNameFn = unsafe extern "system" fn(HMODULE, PWSTR, u32) -> u32;
type NtQuerySystemInformationFn =
    unsafe extern "system" fn(u32, *mut std::ffi::c_void, u32, *mut u32) -> i32;
type WindowThreadPidFn = unsafe extern "system" fn(HWND, *mut u32) -> u32;
type ClassNameAFn = unsafe extern "system" fn(HWND, *mut u8, i32) -> i32;
type WindowTextAFn = unsafe extern "system" fn(HWND, *mut u8, i32) -> i32;
type WindowTextLenAFn = unsafe extern "system" fn(HWND) -> i32;
type PcToFileHeaderFn = unsafe extern "system" fn(
    *const std::ffi::c_void,
    *mut *mut std::ffi::c_void,
) -> *mut std::ffi::c_void;
type NtUserBuildHwndListFn =
    unsafe extern "system" fn(isize, HWND, i32, i32, u32, u32, *mut HWND, *mut u32) -> i32;
type NtUserQueryWindowFn = unsafe extern "system" fn(HWND, u32) -> usize;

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

#[repr(C)]
struct AnsiString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u8,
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

unsafe extern "system" fn window_thread_pid_hook(hwnd: HWND, pid: *mut u32) -> u32 {
    if is_hud(hwnd) {
        if !pid.is_null() {
            unsafe { *pid = 0 };
        }
        return 0;
    }
    match unsafe { orig::<WindowThreadPidFn>(&ORIG_WINDOW_THREAD_PID) } {
        Some(original) => unsafe { original(hwnd, pid) },
        None => 0,
    }
}

unsafe fn copy_ansi(dst: *mut u8, max: i32, src: &[u8]) -> i32 {
    if dst.is_null() || max <= 0 {
        return 0;
    }
    let limit = (max as usize).saturating_sub(1);
    let mut written = 0usize;
    while written < src.len() && written < limit {
        unsafe { dst.add(written).write(src[written]) };
        written += 1;
    }
    unsafe { dst.add(written).write(0) };
    written as i32
}

unsafe extern "system" fn class_name_a_hook(hwnd: HWND, buffer: *mut u8, max: i32) -> i32 {
    if is_hud(hwnd) {
        let class = state::hud_class();
        let mut bytes = Vec::with_capacity(class.len());
        for unit in class {
            if unit == 0 {
                break;
            }
            bytes.push(unit as u8);
        }
        return unsafe { copy_ansi(buffer, max, &bytes) };
    }
    match unsafe { orig::<ClassNameAFn>(&ORIG_CLASS_NAME_A) } {
        Some(original) => unsafe { original(hwnd, buffer, max) },
        None => 0,
    }
}

unsafe extern "system" fn window_text_a_hook(hwnd: HWND, buffer: *mut u8, max: i32) -> i32 {
    if is_hud(hwnd) {
        if !buffer.is_null() && max > 0 {
            unsafe { buffer.write(0) };
        }
        return 0;
    }
    match unsafe { orig::<WindowTextAFn>(&ORIG_WINDOW_TEXT_A) } {
        Some(original) => unsafe { original(hwnd, buffer, max) },
        None => 0,
    }
}

unsafe extern "system" fn window_text_len_a_hook(hwnd: HWND) -> i32 {
    if is_hud(hwnd) {
        return 0;
    }
    match unsafe { orig::<WindowTextLenAFn>(&ORIG_WINDOW_TEXT_LEN_A) } {
        Some(original) => unsafe { original(hwnd) },
        None => 0,
    }
}

/// Filters the HWND array from the undocumented native enumerator.
unsafe extern "system" fn nt_user_build_hwnd_list_hook(
    desktop: isize,
    parent: HWND,
    include_children: i32,
    exclude_immersive: i32,
    thread_id: u32,
    capacity: u32,
    list: *mut HWND,
    count: *mut u32,
) -> i32 {
    let Some(original) = (unsafe { orig::<NtUserBuildHwndListFn>(&ORIG_NT_USER_BUILD_HWND_LIST) })
    else {
        return -1;
    };
    let status = unsafe {
        original(
            desktop,
            parent,
            include_children,
            exclude_immersive,
            thread_id,
            capacity,
            list,
            count,
        )
    };
    if status < 0 || list.is_null() || count.is_null() {
        return status;
    }
    if state::hud_pid() == 0 {
        return status;
    }
    let total = unsafe { *count } as usize;
    if total > capacity as usize {
        return status;
    }
    let mut write = 0usize;
    for read in 0..total {
        let hwnd = unsafe { *list.add(read) };
        if !is_hud(hwnd) {
            if write != read {
                unsafe { *list.add(write) = hwnd };
            }
            write += 1;
        }
    }
    unsafe { *count = write as u32 };
    status
}

/// `NtUserQueryWindow` index 0 returns the process id and index 1 the thread id.
unsafe extern "system" fn nt_user_query_window_hook(hwnd: HWND, index: u32) -> usize {
    if index <= 1 && is_hud(hwnd) {
        return 0;
    }
    match unsafe { orig::<NtUserQueryWindowFn>(&ORIG_NT_USER_QUERY_WINDOW) } {
        Some(original) => unsafe { original(hwnd, index) },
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
    let Some(original) = (unsafe { orig::<EnumProcessesFn>(&ORIG_ENUM_PROCESSES) })
        .or_else(|| unsafe { orig::<EnumProcessesFn>(&ORIG_K32_ENUM_PROCESSES) })
    else {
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
// Module hiding
// ---------------------------------------------------------------------------

/// Base address of this payload in the target process. `VirtualQuery` does not
/// go through the loader, so it works before any hook is installed and cannot
/// recurse through the `GetModuleHandleExW` hook.
fn own_base() -> usize {
    let cached = OWN_BASE.load(Ordering::Acquire);
    if cached != 0 {
        return cached;
    }
    let address = OcGuardInstall as *const () as *const std::ffi::c_void;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let written = unsafe {
        VirtualQuery(
            Some(address),
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if written == 0 {
        return 0;
    }
    let base = info.AllocationBase as usize;
    if base != 0 {
        OWN_BASE.store(base, Ordering::Release);
    }
    base
}

fn own_image_size() -> usize {
    let base = own_base();
    if base == 0 {
        return 0;
    }
    unsafe {
        let image = base as *const u8;
        if *(image as *const u16) != 0x5A4D {
            return 0;
        }
        let nt = *(image.add(0x3C) as *const u32) as usize;
        let optional = image.add(nt + 24);
        *(optional.add(56) as *const u32) as usize
    }
}

/// `RtlPcToFileHeader` is the documented way to map a code address to its
/// module. Returning null for this image keeps the payload out of that lookup.
unsafe extern "system" fn pc_to_file_header_hook(
    address: *const std::ffi::c_void,
    base: *mut *mut std::ffi::c_void,
) -> *mut std::ffi::c_void {
    let own = own_base();
    let size = own_image_size();
    let value = address as usize;
    if own != 0 && size != 0 && value >= own && value < own.saturating_add(size) {
        if !base.is_null() {
            unsafe { *base = std::ptr::null_mut() };
        }
        return std::ptr::null_mut();
    }
    match unsafe { orig::<PcToFileHeaderFn>(&ORIG_PC_TO_FILE_HEADER) } {
        Some(original) => unsafe { original(address, base) },
        None => std::ptr::null_mut(),
    }
}

fn same_current_process(process: HANDLE) -> bool {
    unsafe { GetProcessId(process) == GetCurrentProcessId() }
}

unsafe fn filter_module_array(modules: *mut HMODULE, needed: *mut u32) {
    let own = own_base();
    if own == 0 || modules.is_null() || needed.is_null() {
        return;
    }
    let count = (unsafe { *needed } as usize) / size_of::<HMODULE>();
    let mut write = 0usize;
    for read in 0..count {
        let handle = unsafe { *modules.add(read) };
        if handle.0 as usize != own {
            unsafe { *modules.add(write) = handle };
            write += 1;
        }
    }
    unsafe { *needed = (write * size_of::<HMODULE>()) as u32 };
}

fn is_own_module_entry(entry: *const MODULEENTRY32W, own: usize) -> bool {
    if entry.is_null() {
        return false;
    }
    unsafe { (*entry).hModule.0 as usize == own || (*entry).modBaseAddr as usize == own }
}

unsafe extern "system" fn enum_process_modules_hook(
    process: HANDLE,
    modules: *mut HMODULE,
    capacity: u32,
    needed: *mut u32,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumProcessModulesFn>(&ORIG_ENUM_PROCESS_MODULES) })
    else {
        return FALSE;
    };
    let ok = unsafe { original(process, modules, capacity, needed) };
    if ok.as_bool() && same_current_process(process) {
        unsafe { filter_module_array(modules, needed) };
    }
    ok
}

unsafe extern "system" fn enum_process_modules_ex_hook(
    process: HANDLE,
    modules: *mut HMODULE,
    capacity: u32,
    needed: *mut u32,
    filter: u32,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumProcessModulesExFn>(&ORIG_ENUM_PROCESS_MODULES_EX) })
    else {
        return FALSE;
    };
    let ok = unsafe { original(process, modules, capacity, needed, filter) };
    if ok.as_bool() && same_current_process(process) {
        unsafe { filter_module_array(modules, needed) };
    }
    ok
}

unsafe extern "system" fn k32_enum_process_modules_hook(
    process: HANDLE,
    modules: *mut HMODULE,
    capacity: u32,
    needed: *mut u32,
) -> BOOL {
    let Some(original) = (unsafe { orig::<EnumProcessModulesFn>(&ORIG_K32_ENUM_PROCESS_MODULES) })
    else {
        return FALSE;
    };
    let ok = unsafe { original(process, modules, capacity, needed) };
    if ok.as_bool() && same_current_process(process) {
        unsafe { filter_module_array(modules, needed) };
    }
    ok
}

unsafe extern "system" fn k32_enum_process_modules_ex_hook(
    process: HANDLE,
    modules: *mut HMODULE,
    capacity: u32,
    needed: *mut u32,
    filter: u32,
) -> BOOL {
    let Some(original) =
        (unsafe { orig::<EnumProcessModulesExFn>(&ORIG_K32_ENUM_PROCESS_MODULES_EX) })
    else {
        return FALSE;
    };
    let ok = unsafe { original(process, modules, capacity, needed, filter) };
    if ok.as_bool() && same_current_process(process) {
        unsafe { filter_module_array(modules, needed) };
    }
    ok
}

unsafe extern "system" fn module32_first_hook(
    snapshot: HANDLE,
    entry: *mut MODULEENTRY32W,
) -> BOOL {
    let Some(original) = (unsafe { orig::<Module32Fn>(&ORIG_MODULE32_FIRST) }) else {
        return FALSE;
    };
    let own = own_base();
    loop {
        let ok = unsafe { original(snapshot, entry) };
        if !ok.as_bool() || own == 0 || !is_own_module_entry(entry, own) {
            return ok;
        }
    }
}

unsafe extern "system" fn module32_next_hook(snapshot: HANDLE, entry: *mut MODULEENTRY32W) -> BOOL {
    let Some(original) = (unsafe { orig::<Module32Fn>(&ORIG_MODULE32_NEXT) }) else {
        return FALSE;
    };
    let own = own_base();
    loop {
        let ok = unsafe { original(snapshot, entry) };
        if !ok.as_bool() || own == 0 || !is_own_module_entry(entry, own) {
            return ok;
        }
    }
}

unsafe extern "system" fn module_handle_hook(name: PCWSTR) -> HMODULE {
    let Some(original) = (unsafe { orig::<GetModuleHandleFn>(&ORIG_MODULE_HANDLE) }) else {
        return HMODULE(std::ptr::null_mut());
    };
    let found = unsafe { original(name) };
    if found.0 as usize == own_base() {
        return HMODULE(std::ptr::null_mut());
    }
    found
}

unsafe extern "system" fn module_handle_ex_hook(
    flags: u32,
    name: PCWSTR,
    module: *mut HMODULE,
) -> BOOL {
    let Some(original) = (unsafe { orig::<GetModuleHandleExFn>(&ORIG_MODULE_HANDLE_EX) }) else {
        return FALSE;
    };
    let ok = unsafe { original(flags, name, module) };
    if ok.as_bool() && !module.is_null() && unsafe { (*module).0 as usize } == own_base() {
        unsafe { (*module).0 = std::ptr::null_mut() };
        return FALSE;
    }
    ok
}

unsafe extern "system" fn module_file_name_hook(module: HMODULE, buffer: PWSTR, size: u32) -> u32 {
    if module.0 as usize == own_base() {
        return 0;
    }
    match unsafe { orig::<GetModuleFileNameFn>(&ORIG_MODULE_FILE_NAME) } {
        Some(original) => unsafe { original(module, buffer, size) },
        None => 0,
    }
}

/// `GetProcAddress` returns the replacement for a watched export. The real
/// export is resolved first, so a name the module does not export is unchanged.
unsafe extern "system" fn get_proc_address_hook(module: HMODULE, name: PCSTR) -> FARPROC {
    let original = unsafe { orig::<GetProcAddressFn>(&ORIG_GET_PROC_ADDRESS) }?;
    let resolved = unsafe { original(module, name) };
    if resolved.is_none() || name.is_null() {
        return resolved;
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(name.0.cast()) }.to_bytes();
    if let Some(target) = target_table().iter().find(|target| target.name == bytes) {
        let original_pointer = resolved.map(|function| function as usize).unwrap_or(0);
        let _ = target.original.compare_exchange(
            0,
            original_pointer,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        return Some(unsafe { std::mem::transmute_copy(&target.replacement) });
    }
    resolved
}

/// `LdrGetProcedureAddress` is the native resolver behind many loader paths.
/// It returns the same replacements for a watched export.
unsafe extern "system" fn ldr_get_procedure_address_hook(
    module: HMODULE,
    name: *const AnsiString,
    ordinal: u32,
    address: *mut *mut std::ffi::c_void,
) -> i32 {
    let Some(original) =
        (unsafe { orig::<LdrGetProcedureAddressFn>(&ORIG_LDR_GET_PROCEDURE_ADDRESS) })
    else {
        return -1;
    };
    let status = unsafe { original(module, name, ordinal, address) };
    if status < 0 || name.is_null() || address.is_null() {
        return status;
    }
    let ansi = unsafe { &*name };
    if ansi.buffer.is_null() || ansi.length == 0 || ansi.length > 256 {
        return status;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ansi.buffer, ansi.length as usize) };
    if let Some(target) = target_table().iter().find(|target| target.name == bytes) {
        let real = unsafe { *address } as usize;
        let _ = target
            .original
            .compare_exchange(0, real, Ordering::AcqRel, Ordering::Acquire);
        unsafe { *address = target.replacement as *mut std::ffi::c_void };
    }
    status
}

// ---------------------------------------------------------------------------
// Native process list and PEB loader list
// ---------------------------------------------------------------------------#[cfg(target_arch = "x86_64")]
const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
/// `UniqueProcessId` offset in `SYSTEM_PROCESS_INFORMATION` on x64.
#[cfg(target_arch = "x86_64")]
const SYSTEM_PROCESS_ID_OFFSET: usize = 0x50;

unsafe extern "system" fn nt_query_system_information_hook(
    class: u32,
    info: *mut std::ffi::c_void,
    length: u32,
    returned: *mut u32,
) -> i32 {
    let Some(original) =
        (unsafe { orig::<NtQuerySystemInformationFn>(&ORIG_NT_QUERY_SYSTEM_INFORMATION) })
    else {
        return -1;
    };
    let status = unsafe { original(class, info, length, returned) };
    #[cfg(target_arch = "x86_64")]
    {
        if status < 0
            || class != SYSTEM_PROCESS_INFORMATION_CLASS
            || info.is_null()
            || returned.is_null()
        {
            return status;
        }
        let hidden = state::hud_pid();
        if hidden == 0 {
            return status;
        }
        unsafe { filter_process_list(info.cast(), *returned as usize, hidden) };
    }
    status
}

/// Removes the HUD process from a `SystemProcessInformation` result by
/// relinking the offsets. A caller that reads the native list directly then
/// sees the same process set as the Toolhelp hooks. The offsets are x64-only.
#[cfg(target_arch = "x86_64")]
unsafe fn filter_process_list(buffer: *mut u8, length: usize, hidden: u32) {
    if length <= SYSTEM_PROCESS_ID_OFFSET + 8 {
        return;
    }
    let end = unsafe { buffer.add(length) };
    let mut previous: *mut u8 = std::ptr::null_mut();
    let mut current = buffer;
    for _ in 0..16_384 {
        if unsafe { current.add(SYSTEM_PROCESS_ID_OFFSET + 8) } > end {
            return;
        }
        let offset = unsafe { std::ptr::read_unaligned(current as *const u32) } as usize;
        let pid = unsafe {
            std::ptr::read_unaligned(current.add(SYSTEM_PROCESS_ID_OFFSET) as *const usize)
        } as u32;
        let next = if offset == 0 {
            std::ptr::null_mut()
        } else {
            if unsafe { current.add(offset) } >= end {
                return;
            }
            unsafe { current.add(offset) }
        };

        if pid == hidden {
            if previous.is_null() {
                if next.is_null() {
                    return;
                }
                let shift = next as usize - buffer as usize;
                unsafe { std::ptr::copy(next, buffer, length - shift) };
                continue;
            }
            if next.is_null() {
                unsafe { std::ptr::write_unaligned(previous as *mut u32, 0) };
                return;
            }
            let new_offset = next as usize - previous as usize;
            if new_offset > u32::MAX as usize {
                return;
            }
            unsafe { std::ptr::write_unaligned(previous as *mut u32, new_offset as u32) };
            current = next;
            continue;
        }

        if next.is_null() {
            return;
        }
        previous = current;
        current = next;
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ListEntry {
    flink: *mut ListEntry,
    blink: *mut ListEntry,
}

/// PEB pointer from the TEB. `PEB->Ldr` is at offset 0x18 on x64.
fn peb_ldr() -> *mut u8 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let peb: *mut u8;
        core::arch::asm!(
            "mov {}, gs:[0x60]",
            out(reg) peb,
            options(nostack, preserves_flags, readonly)
        );
        if peb.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::read_unaligned(peb.add(0x18) as *const *mut u8)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        std::ptr::null_mut()
    }
}

/// Unlinks this image from the three PEB loader lists. The entry memory stays
/// valid, so module functions on the handle keep working. A direct PEB walk no
/// longer sees the payload. Returns the entry so the loader hash can be fixed.
unsafe fn unlink_loader_entry(base: usize) -> Option<*mut u8> {
    let ldr = peb_ldr();
    if base == 0 || ldr.is_null() {
        return None;
    }
    let head = unsafe { ldr.add(0x10) as *mut ListEntry };
    let mut node = unsafe { (*head).flink };
    for _ in 0..4096 {
        if node == head {
            return None;
        }
        let entry = node as *mut u8;
        let dll_base = unsafe { std::ptr::read_unaligned(entry.add(0x30) as *const usize) };
        if dll_base == base {
            for offset in [0usize, 0x10, 0x20] {
                let links = unsafe { entry.add(offset) as *mut ListEntry };
                let flink = unsafe { (*links).flink };
                let blink = unsafe { (*links).blink };
                if !flink.is_null() && !blink.is_null() {
                    unsafe {
                        (*flink).blink = blink;
                        (*blink).flink = flink;
                    }
                }
            }
            return Some(entry);
        }
        node = unsafe { (*node).flink };
    }
    None
}

/// Unlinks the entry from `LdrpHashTable`. `HashLinks` sits after the three
/// list links and `BaseDllName`; the back-pointers are checked before the write,
/// so a wrong offset is a no-op instead of memory corruption.
unsafe fn unlink_hash_entry(entry: *mut u8) -> bool {
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = entry;
        false
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let links = entry.add(0x70) as *mut ListEntry;
        let flink = (*links).flink;
        let blink = (*links).blink;
        if flink.is_null() || blink.is_null() {
            return false;
        }
        if (*flink).blink != links || (*blink).flink != links {
            return false;
        }
        (*flink).blink = blink;
        (*blink).flink = flink;
        true
    }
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

struct Target {
    name: &'static [u8],
    replacement: usize,
    original: &'static AtomicUsize,
}

unsafe fn patch_iat(base: *mut u8, targets: &[Target]) -> usize {
    if base.is_null() || base as usize == own_base() {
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
                if let Some(target) = targets.iter().find(|target| target.name == bytes) {
                    let slot = unsafe { slots.add(index) };
                    let current = unsafe { std::ptr::read_unaligned(slot) };
                    if current != target.replacement
                        && pointer_slot_protect(slot, target.replacement)
                    {
                        record_site(slot as usize, current);
                        let _ = target.original.compare_exchange(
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

fn target_table() -> [Target; 32] {
    [
        Target {
            name: b"EnumWindows",
            replacement: hook_addr(enum_windows_hook as *const ()),
            original: &ORIG_ENUM_WINDOWS,
        },
        Target {
            name: b"EnumChildWindows",
            replacement: hook_addr(enum_child_windows_hook as *const ()),
            original: &ORIG_ENUM_CHILD_WINDOWS,
        },
        Target {
            name: b"EnumThreadWindows",
            replacement: hook_addr(enum_thread_windows_hook as *const ()),
            original: &ORIG_ENUM_THREAD_WINDOWS,
        },
        Target {
            name: b"GetWindowDisplayAffinity",
            replacement: hook_addr(display_affinity_hook as *const ()),
            original: &ORIG_DISPLAY_AFFINITY,
        },
        Target {
            name: b"GetClassNameW",
            replacement: hook_addr(class_name_hook as *const ()),
            original: &ORIG_CLASS_NAME,
        },
        Target {
            name: b"GetWindowTextW",
            replacement: hook_addr(window_text_hook as *const ()),
            original: &ORIG_WINDOW_TEXT,
        },
        Target {
            name: b"GetWindowTextLengthW",
            replacement: hook_addr(window_text_len_hook as *const ()),
            original: &ORIG_WINDOW_TEXT_LEN,
        },
        Target {
            name: b"GetWindowThreadProcessId",
            replacement: hook_addr(window_thread_pid_hook as *const ()),
            original: &ORIG_WINDOW_THREAD_PID,
        },
        Target {
            name: b"GetClassNameA",
            replacement: hook_addr(class_name_a_hook as *const ()),
            original: &ORIG_CLASS_NAME_A,
        },
        Target {
            name: b"GetWindowTextA",
            replacement: hook_addr(window_text_a_hook as *const ()),
            original: &ORIG_WINDOW_TEXT_A,
        },
        Target {
            name: b"GetWindowTextLengthA",
            replacement: hook_addr(window_text_len_a_hook as *const ()),
            original: &ORIG_WINDOW_TEXT_LEN_A,
        },
        Target {
            name: b"NtUserBuildHwndList",
            replacement: hook_addr(nt_user_build_hwnd_list_hook as *const ()),
            original: &ORIG_NT_USER_BUILD_HWND_LIST,
        },
        Target {
            name: b"NtUserQueryWindow",
            replacement: hook_addr(nt_user_query_window_hook as *const ()),
            original: &ORIG_NT_USER_QUERY_WINDOW,
        },
        Target {
            name: b"FindWindowW",
            replacement: hook_addr(find_window_hook as *const ()),
            original: &ORIG_FIND_WINDOW,
        },
        Target {
            name: b"FindWindowExW",
            replacement: hook_addr(find_window_ex_hook as *const ()),
            original: &ORIG_FIND_WINDOW_EX,
        },
        Target {
            name: b"Process32FirstW",
            replacement: hook_addr(process32_first_hook as *const ()),
            original: &ORIG_PROCESS32_FIRST,
        },
        Target {
            name: b"Process32NextW",
            replacement: hook_addr(process32_next_hook as *const ()),
            original: &ORIG_PROCESS32_NEXT,
        },
        Target {
            name: b"EnumProcesses",
            replacement: hook_addr(enum_processes_hook as *const ()),
            original: &ORIG_ENUM_PROCESSES,
        },
        Target {
            name: b"K32EnumProcesses",
            replacement: hook_addr(enum_processes_hook as *const ()),
            original: &ORIG_K32_ENUM_PROCESSES,
        },
        Target {
            name: b"NtQuerySystemInformation",
            replacement: hook_addr(nt_query_system_information_hook as *const ()),
            original: &ORIG_NT_QUERY_SYSTEM_INFORMATION,
        },
        Target {
            name: b"GetProcAddress",
            replacement: hook_addr(get_proc_address_hook as *const ()),
            original: &ORIG_GET_PROC_ADDRESS,
        },
        Target {
            name: b"LdrGetProcedureAddress",
            replacement: hook_addr(ldr_get_procedure_address_hook as *const ()),
            original: &ORIG_LDR_GET_PROCEDURE_ADDRESS,
        },
        Target {
            name: b"EnumProcessModules",
            replacement: hook_addr(enum_process_modules_hook as *const ()),
            original: &ORIG_ENUM_PROCESS_MODULES,
        },
        Target {
            name: b"EnumProcessModulesEx",
            replacement: hook_addr(enum_process_modules_ex_hook as *const ()),
            original: &ORIG_ENUM_PROCESS_MODULES_EX,
        },
        Target {
            name: b"K32EnumProcessModules",
            replacement: hook_addr(k32_enum_process_modules_hook as *const ()),
            original: &ORIG_K32_ENUM_PROCESS_MODULES,
        },
        Target {
            name: b"K32EnumProcessModulesEx",
            replacement: hook_addr(k32_enum_process_modules_ex_hook as *const ()),
            original: &ORIG_K32_ENUM_PROCESS_MODULES_EX,
        },
        Target {
            name: b"Module32FirstW",
            replacement: hook_addr(module32_first_hook as *const ()),
            original: &ORIG_MODULE32_FIRST,
        },
        Target {
            name: b"Module32NextW",
            replacement: hook_addr(module32_next_hook as *const ()),
            original: &ORIG_MODULE32_NEXT,
        },
        Target {
            name: b"GetModuleHandleW",
            replacement: hook_addr(module_handle_hook as *const ()),
            original: &ORIG_MODULE_HANDLE,
        },
        Target {
            name: b"GetModuleHandleExW",
            replacement: hook_addr(module_handle_ex_hook as *const ()),
            original: &ORIG_MODULE_HANDLE_EX,
        },
        Target {
            name: b"GetModuleFileNameW",
            replacement: hook_addr(module_file_name_hook as *const ()),
            original: &ORIG_MODULE_FILE_NAME,
        },
        Target {
            name: b"RtlPcToFileHeader",
            replacement: hook_addr(pc_to_file_header_hook as *const ()),
            original: &ORIG_PC_TO_FILE_HEADER,
        },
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

/// Lowercase Windows and System32 directory prefixes. Modules under either
/// prefix are Windows images; their import tables stay untouched, so a
/// forwarded API cannot call a hook inside the system DLL that forwards it.
fn system_prefixes() -> &'static [String] {
    static PREFIXES: OnceLock<Vec<String>> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let mut prefixes = Vec::new();
        let mut buffer = [0u16; 260];
        unsafe {
            let len = GetWindowsDirectoryW(Some(&mut buffer)) as usize;
            if len > 0 {
                let dir = String::from_utf16_lossy(&buffer[..len.min(buffer.len())]);
                prefixes.push(format!("{}\\", dir.trim_end_matches('\\')).to_ascii_lowercase());
            }
            let len = GetSystemDirectoryW(Some(&mut buffer)) as usize;
            if len > 0 {
                let dir = String::from_utf16_lossy(&buffer[..len.min(buffer.len())]);
                prefixes.push(format!("{}\\", dir.trim_end_matches('\\')).to_ascii_lowercase());
            }
        }
        prefixes
    })
}

fn module_image_path(base: *mut u8) -> Option<String> {
    let mut buffer = [0u16; 512];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base.cast())), &mut buffer) } as usize;
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len.min(buffer.len())]).to_ascii_lowercase())
}

fn is_system_module(base: *mut u8) -> bool {
    let Some(path) = module_image_path(base) else {
        return false;
    };
    system_prefixes()
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

static RESTORE: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Re-patches modules that the target loads after the first install.
fn start_watchdog() {
    if WATCHDOG.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        while !STOP_WATCHDOG.load(Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if STOP_WATCHDOG.load(Ordering::Acquire) {
                break;
            }
            let targets = target_table();
            let mut patched = 0usize;
            for base in module_bases() {
                if is_system_module(base) {
                    continue;
                }
                patched += unsafe { patch_iat(base, &targets) };
            }
            if patched > 0 {
                PATCHED_SITES.fetch_add(patched, Ordering::AcqRel);
            }
        }
    });
}

/// Patches every non-system module's import table. Idempotent, and retries
/// briefly to catch a module that the target loads right after injection.
pub fn install_hooks() -> usize {
    if INSTALLED.load(Ordering::Acquire) {
        return PATCHED_SITES.load(Ordering::Acquire);
    }
    own_base();
    let targets = target_table();
    let mut patched = 0usize;
    for attempt in 0..10 {
        for base in module_bases() {
            if is_system_module(base) {
                continue;
            }
            patched += unsafe { patch_iat(base, &targets) };
        }
        if patched > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
    }
    INSTALLED.store(true, Ordering::Release);
    PATCHED_SITES.store(patched, Ordering::Release);
    if let Some(entry) = unsafe { unlink_loader_entry(own_base()) } {
        PEB_UNLINKED.store(true, Ordering::Release);
        if unsafe { unlink_hash_entry(entry) } {
            HASH_UNLINKED.store(true, Ordering::Release);
        }
    }
    start_watchdog();
    patched
}

pub fn uninstall_hooks() -> usize {
    STOP_WATCHDOG.store(true, Ordering::Release);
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

/// Bit 0: PEB loader lists unlinked. Bit 1: loader hash unlinked.
#[unsafe(no_mangle)]
pub extern "system" fn OcGuardHidden() -> u32 {
    u32::from(PEB_UNLINKED.load(Ordering::Acquire))
        | (u32::from(HASH_UNLINKED.load(Ordering::Acquire)) << 1)
}
