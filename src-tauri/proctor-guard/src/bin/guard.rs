//! Operator CLI and self-test harness.
//!
//! `proctor-guard demo` is the end-to-end proof: it creates a capture-hidden
//! window that looks exactly like the HUD, runs a scanner with no hook, then
//! runs the same scanner with the payload injected. The first must find the
//! window and its `WDA_EXCLUDEFROMCAPTURE` flag; the second must find neither.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use proctor_guard::guard::{Guard, GuardConfig};
use proctor_guard::scan::patterns_from_env;
use proctor_guard::state::{self, StateWriter};
use proctor_guard::{hid, inject, resolve_hook_dll};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("help");
    let rest = if args.is_empty() {
        &args[..]
    } else {
        &args[1..]
    };
    let result = match command {
        "run" => run_guard(rest),
        "inject" => inject_one(rest),
        "rva" => (|| {
            let name = take_flag(rest, "--name").unwrap_or_else(|| "OcGuardInstall".to_string());
            let dll = dll_or_default(take_flag(rest, "--dll"))?;
            let rva = inject::pe_export_rva(&dll, &name)?;
            println!("{name} RVA=0x{rva:X} in {}", dll.display());
            Ok(())
        })(),
        "status" => {
            println!("hud_pid={}", state::hud_pid());
            Ok(())
        }
        "probe" => probe(rest),
        "hid-type" => hid_type(rest),
        "__hud" => hud_process(),
        "__probe" => probe(rest),
        "demo" => demo(),
        _ => {
            usage();
            return;
        }
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn usage() {
    println!(
        "proctor-guard 0.1.0\n\
         \n\
         run      --pid <opencluely-pid> [--dll <path>] [--seconds N] [--patterns \"a;b\"]\n\
         inject   --pid <target-pid> [--dll <path>]\n\
         rva      [--name OcGuardInstall] [--dll <path>]\n\
         status\n\
         probe    [--json] [--hwnd <hex-or-dec>] [--wait <ms>]\n\
         hid-type --port COM5 [--wpm 90] <text>\n\
         demo"
    );
}

fn take_flag(args: &[String], name: &str) -> Option<String> {
    let idx = args.iter().position(|a| a == name)?;
    args.get(idx + 1).cloned()
}

fn dll_or_default(explicit: Option<String>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        let path = PathBuf::from(path);
        return path
            .is_file()
            .then_some(path.clone())
            .ok_or_else(|| format!("no hook DLL at {}", path.display()));
    }
    resolve_hook_dll()
        .ok_or_else(|| "no hook DLL found; pass --dll or set OPENCLUELY_GUARD_DLL".to_string())
}

fn inject_one(args: &[String]) -> Result<(), String> {
    let pid = take_flag(args, "--pid")
        .ok_or("inject needs --pid")?
        .parse::<u32>()
        .map_err(|_| "--pid must be a number".to_string())?;
    let dll = dll_or_default(take_flag(args, "--dll"))?;
    inject::inject_dll(pid, &dll)?;
    println!("injected {} into pid {pid}", dll.display());
    Ok(())
}

fn run_guard(args: &[String]) -> Result<(), String> {
    let app_pid = take_flag(args, "--pid")
        .ok_or("run needs --pid (the OpenCluely process to protect)")?
        .parse::<u32>()
        .map_err(|_| "--pid must be a number".to_string())?;
    let dll = dll_or_default(take_flag(args, "--dll"))?;
    let patterns = take_flag(args, "--patterns")
        .map(|raw| {
            raw.split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(patterns_from_env);
    let seconds = take_flag(args, "--seconds").and_then(|v| v.parse::<u64>().ok());

    let mut config = GuardConfig::new(app_pid, dll);
    config.patterns = patterns;
    let mut guard = Guard::start(config)?;
    println!(
        "guard running for pid {app_pid}; patterns: {}",
        guard.status().dll_path
    );

    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(3));
        let status = guard.status();
        println!(
            "targets=[{}] injected={:?} error={:?}",
            status.targets.join(", "),
            status.injected,
            status.last_error
        );
        if seconds.is_some_and(|limit| start.elapsed() >= Duration::from_secs(limit)) {
            break;
        }
    }
    guard.stop();
    Ok(())
}

fn hid_type(args: &[String]) -> Result<(), String> {
    let mut port = None;
    let mut wpm = 95u16;
    let mut text_parts = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--port" => port = iter.next().cloned(),
            "--wpm" => wpm = iter.next().and_then(|v| v.parse().ok()).unwrap_or(95),
            other => text_parts.push(other.to_string()),
        }
    }
    let port = port
        .or_else(hid::configured_port)
        .ok_or("hid-type needs --port COMx or OPENCLUELY_HID_PORT")?;
    hid::type_text(&port, &text_parts.join(" "), wpm, &|| false, &mut |_| {})
}

// ---------------------------------------------------------------------------
// Probe
// ---------------------------------------------------------------------------

struct ProbeRow {
    hwnd: usize,
    class: String,
    title: String,
    affinity: u32,
    affinity_ok: bool,
    visible: bool,
}

struct ProbeCtx {
    pid: u32,
    rows: Vec<ProbeRow>,
}

fn wide_string(buf: &[u16], len: i32) -> String {
    let len = len.max(0) as usize;
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

unsafe extern "system" fn probe_callback(
    hwnd: windows::Win32::Foundation::HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    use windows::Win32::Foundation::TRUE;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowDisplayAffinity, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };

    let ctx = unsafe { &mut *(lparam.0 as *mut ProbeCtx) };
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
    if owner != ctx.pid {
        return TRUE;
    }

    let mut class_buf = [0u16; 256];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let mut title_buf = [0u16; 512];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    let mut affinity = 0u32;
    let affinity_ok = unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok();

    ctx.rows.push(ProbeRow {
        hwnd: hwnd.0 as usize,
        class: wide_string(&class_buf, class_len),
        title: wide_string(&title_buf, title_len),
        affinity,
        affinity_ok,
        visible: unsafe { IsWindowVisible(hwnd).as_bool() },
    });
    TRUE
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn parse_hwnd(raw: &str) -> Option<usize> {
    if let Some(hex) = raw.strip_prefix("0x") {
        usize::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

#[cfg(target_arch = "x86_64")]
#[repr(C)]
struct PebListEntry {
    flink: *mut PebListEntry,
    blink: *mut PebListEntry,
}

/// Walks the PEB loader list directly. Returns (payload DLL present, probe exe
/// present). The second value proves the walk works.
fn peb_module_flags() -> (bool, bool) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let peb: *mut u8;
        std::arch::asm!(
            "mov {}, gs:[0x60]",
            out(reg) peb,
            options(nostack, preserves_flags, readonly)
        );
        if peb.is_null() {
            return (false, false);
        }
        let ldr = std::ptr::read_unaligned(peb.add(0x18) as *const *mut u8);
        if ldr.is_null() {
            return (false, false);
        }
        let head = ldr.add(0x10) as *mut PebListEntry;
        let mut node = (*head).flink;
        let mut dll = false;
        let mut exe = false;
        for _ in 0..4096 {
            if node == head {
                break;
            }
            let entry = node as *const u8;
            let name_len = std::ptr::read_unaligned(entry.add(0x58) as *const u16) as usize;
            let name_buf = std::ptr::read_unaligned(entry.add(0x60) as *const *const u16);
            if !name_buf.is_null() && (2..=512).contains(&name_len) {
                let units = std::slice::from_raw_parts(name_buf, name_len / 2);
                let name = String::from_utf16_lossy(units).to_ascii_lowercase();
                if name.ends_with("proctor_guard.dll") || name.ends_with("oc_guard.dll") {
                    dll = true;
                }
                if name.ends_with(".exe") {
                    exe = true;
                }
            }
            node = (*node).flink;
        }
        (dll, exe)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (false, false)
    }
}

/// `NtQuerySystemInformation(SystemProcessInformation)` resolved at run time.
fn pid_in_nt_query(pid: u32) -> bool {
    type NtQueryFn = unsafe extern "system" fn(u32, *mut std::ffi::c_void, u32, *mut u32) -> i32;

    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};

    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).unwrap_or_default();
        let Some(raw) = GetProcAddress(ntdll, s!("NtQuerySystemInformation")) else {
            return false;
        };
        let query: NtQueryFn = std::mem::transmute(raw);
        let mut length = 1u32 << 20;
        let mut buffer = vec![0u8; length as usize];
        let mut needed = 0u32;
        let mut status = query(5, buffer.as_mut_ptr().cast(), length, &mut needed);
        if status == 0xC000_0004u32 as i32 {
            length = needed.saturating_add(65_536);
            buffer.resize(length as usize, 0);
            status = query(5, buffer.as_mut_ptr().cast(), length, &mut needed);
        }
        if status < 0 {
            return false;
        }
        let used = (needed as usize).min(buffer.len());
        let mut offset = 0usize;
        while offset + 0x58 <= used {
            let next = u32::from_le_bytes(buffer[offset..offset + 4].try_into().unwrap()) as usize;
            let found =
                u32::from_le_bytes(buffer[offset + 0x50..offset + 0x54].try_into().unwrap());
            if found == pid {
                return true;
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
        false
    }
}

/// `NtQuerySystemInformation` resolved through the native
/// `LdrGetProcedureAddress` path.
fn pid_in_ldr_processes(pid: u32) -> bool {
    #[repr(C)]
    struct AnsiString {
        length: u16,
        maximum_length: u16,
        buffer: *mut u8,
    }

    type LdrFn = unsafe extern "system" fn(
        HMODULE,
        *const AnsiString,
        u32,
        *mut *mut std::ffi::c_void,
    ) -> i32;
    type NtQueryFn = unsafe extern "system" fn(u32, *mut std::ffi::c_void, u32, *mut u32) -> i32;

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};

    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).unwrap_or_default();
        let Some(raw) = GetProcAddress(ntdll, s!("LdrGetProcedureAddress")) else {
            return false;
        };
        let ldr: LdrFn = std::mem::transmute(raw);
        let mut name = b"NtQuerySystemInformation\0".to_vec();
        let length = (name.len() - 1) as u16;
        let ansi = AnsiString {
            length,
            maximum_length: length + 1,
            buffer: name.as_mut_ptr(),
        };
        let mut address: *mut std::ffi::c_void = std::ptr::null_mut();
        if ldr(ntdll, &ansi, 0, &mut address) < 0 || address.is_null() {
            return false;
        }
        let query: NtQueryFn = std::mem::transmute(address);
        let mut size = 1u32 << 20;
        let mut buffer = vec![0u8; size as usize];
        let mut needed = 0u32;
        let mut status = query(5, buffer.as_mut_ptr().cast(), size, &mut needed);
        if status == 0xC000_0004u32 as i32 {
            size = needed.saturating_add(65_536);
            buffer.resize(size as usize, 0);
            status = query(5, buffer.as_mut_ptr().cast(), size, &mut needed);
        }
        if status < 0 {
            return false;
        }
        let used = (needed as usize).min(buffer.len());
        let mut offset = 0usize;
        while offset + 0x58 <= used {
            let next = u32::from_le_bytes(buffer[offset..offset + 4].try_into().unwrap()) as usize;
            let found =
                u32::from_le_bytes(buffer[offset + 0x50..offset + 0x54].try_into().unwrap());
            if found == pid {
                return true;
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
        false
    }
}

/// `EnumProcesses` pointer resolved with `GetProcAddress` at run time. This
/// exercises the payload's `GetProcAddress` hook.
fn pid_in_enum_processes_via_getproc(pid: u32) -> bool {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{BOOL, s, w};

    type EnumProcessesFn = unsafe extern "system" fn(*mut u32, u32, *mut u32) -> BOOL;

    unsafe {
        let psapi = GetModuleHandleW(w!("psapi.dll")).unwrap_or_default();
        let Some(raw) = GetProcAddress(psapi, s!("EnumProcesses")) else {
            return false;
        };
        let enumerate: EnumProcessesFn = std::mem::transmute(raw);
        let mut buffer = vec![0u32; 8192];
        let mut needed = 0u32;
        let bytes = (buffer.len() * 4) as u32;
        if !enumerate(buffer.as_mut_ptr(), bytes, &mut needed).as_bool() {
            return false;
        }
        let count = (needed / 4) as usize;
        buffer[..count.min(buffer.len())].contains(&pid)
    }
}

/// True when the payload DLL is visible in this process's module list.
fn self_module_visible() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };

    unsafe {
        let Ok(snapshot) =
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, std::process::id())
        else {
            return false;
        };
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut visible = false;
        if Module32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = String::from_utf16_lossy(&entry.szModule).to_ascii_lowercase();
                if name.contains("proctor_guard") || name.contains("oc_guard") {
                    visible = true;
                    break;
                }
                entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
                if Module32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        visible
    }
}

/// `EnumProcesses` path that the injected payload hooks.
fn pid_in_enum_processes(pid: u32) -> bool {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    let mut buffer = vec![0u32; 8192];
    let mut needed = 0u32;
    let bytes = (buffer.len() * 4) as u32;
    if unsafe { EnumProcesses(buffer.as_mut_ptr(), bytes, &mut needed) }.is_err() {
        return false;
    }
    let count = (needed / 4) as usize;
    buffer[..count.min(buffer.len())].contains(&pid)
}

/// Resolves an export from win32u or user32. These are the native window APIs
/// that bypass the documented win32 wrappers.
fn native_window_export(name: &[u8]) -> Option<usize> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{PCSTR, w};

    let module = unsafe { GetModuleHandleW(w!("win32u.dll")) }
        .or_else(|_| unsafe { GetModuleHandleW(w!("user32.dll")) })
        .ok()?;
    let raw = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }?;
    Some(raw as usize)
}

fn window_in_native_list(target: usize) -> bool {
    use windows::Win32::Foundation::HWND;

    type BuildListFn =
        unsafe extern "system" fn(isize, HWND, i32, i32, u32, u32, *mut HWND, *mut u32) -> i32;

    let Some(raw) = native_window_export(b"NtUserBuildHwndList\0") else {
        return false;
    };
    let build: BuildListFn = unsafe { std::mem::transmute(raw) };
    let mut list = vec![HWND(std::ptr::null_mut()); 4096];
    let mut count = 0u32;
    let capacity = list.len() as u32;
    let status = unsafe {
        build(
            0,
            HWND(std::ptr::null_mut()),
            0,
            0,
            0,
            capacity,
            list.as_mut_ptr(),
            &mut count,
        )
    };
    if status < 0 {
        return false;
    }
    let used = (count as usize).min(list.len());
    list[..used].iter().any(|hwnd| hwnd.0 as usize == target)
}

fn pid_via_ntuser_query(hwnd_value: usize) -> u32 {
    use windows::Win32::Foundation::HWND;

    type QueryWindowFn = unsafe extern "system" fn(HWND, u32) -> usize;

    let Some(raw) = native_window_export(b"NtUserQueryWindow\0") else {
        return 0;
    };
    let query: QueryWindowFn = unsafe { std::mem::transmute(raw) };
    unsafe { query(HWND(hwnd_value as *mut _), 0) as u32 }
}

fn probe(args: &[String]) -> Result<(), String> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowDisplayAffinity};

    let json = args.iter().any(|a| a == "--json");
    let wait_ms = take_flag(args, "--wait")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    if wait_ms > 0 {
        std::thread::sleep(Duration::from_millis(wait_ms));
    }

    let pid = state::hud_pid();
    let mut ctx = ProbeCtx {
        pid,
        rows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(probe_callback), LPARAM(&mut ctx as *mut _ as isize));
    }

    let direct_hwnd = take_flag(args, "--hwnd").and_then(|raw| parse_hwnd(&raw));
    let direct = direct_hwnd.map(|raw| {
        let hwnd = windows::Win32::Foundation::HWND(raw as *mut _);
        let mut affinity = 0u32;
        let ok = unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok();
        (ok, affinity)
    });
    let window_pid = direct_hwnd.map(|raw| {
        let hwnd = windows::Win32::Foundation::HWND(raw as *mut _);
        let mut owner = 0u32;
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                hwnd,
                Some(&mut owner),
            );
        }
        owner
    });
    let window_pid_json = window_pid
        .map(|owner| format!(",\"window_pid\":{owner}"))
        .unwrap_or_default();
    let window_native = direct_hwnd.is_some_and(window_in_native_list);
    let window_query_pid = direct_hwnd.map(pid_via_ntuser_query);
    let native_json = direct_hwnd
        .map(|_| {
            format!(
                ",\"window_native\":{window_native},\"window_query_pid\":{}",
                window_query_pid.unwrap_or(0)
            )
        })
        .unwrap_or_default();

    let proc_toolhelp = if pid == 0 {
        false
    } else {
        proctor_guard::scan::list_processes()
            .map(|list| list.iter().any(|entry| entry.pid == pid))
            .unwrap_or(false)
    };
    let proc_enum = pid != 0 && pid_in_enum_processes(pid);
    let self_module = self_module_visible();
    let proc_enum_getproc = pid != 0 && pid_in_enum_processes_via_getproc(pid);
    let proc_ldr = pid != 0 && pid_in_ldr_processes(pid);
    let (peb_visible, peb_exe) = peb_module_flags();
    let proc_ntquery = pid != 0 && pid_in_nt_query(pid);
    let proc_json = format!(
        ",\"proc_toolhelp\":{proc_toolhelp},\"proc_enum\":{proc_enum},\"self_module\":{self_module},\"proc_enum_getproc\":{proc_enum_getproc},\"proc_ldr\":{proc_ldr},\"peb_visible\":{peb_visible},\"peb_exe\":{peb_exe},\"proc_ntquery\":{proc_ntquery}{window_pid_json}{native_json}"
    );

    if json {
        let visible: Vec<&ProbeRow> = ctx.rows.iter().filter(|row| row.visible).collect();
        let first = visible.first().copied();
        let direct_json = direct
            .map(|(ok, value)| {
                if ok {
                    format!(",\"affinity_direct\":{value}")
                } else {
                    ",\"affinity_direct\":null".to_string()
                }
            })
            .unwrap_or_default();
        let rows_json = ctx
            .rows
            .iter()
            .map(|row| {
                format!(
                    "{{\"hwnd\":{},\"class\":\"{}\",\"title\":\"{}\",\"affinity\":{},\"visible\":{}}}",
                    row.hwnd,
                    json_escape(&row.class),
                    json_escape(&row.title),
                    if row.affinity_ok {
                        row.affinity.to_string()
                    } else {
                        "null".to_string()
                    },
                    row.visible
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let (first_hwnd, first_affinity) = match first {
            Some(row) => (
                row.hwnd.to_string(),
                if row.affinity_ok {
                    row.affinity.to_string()
                } else {
                    "null".to_string()
                },
            ),
            None => ("0".to_string(), "null".to_string()),
        };
        println!(
            "{{\"hud_pid\":{pid},\"hud_windows\":{},\"first_hwnd\":{first_hwnd},\"affinity\":{first_affinity},\"rows\":[{rows_json}]{direct_json}{proc_json}}}",
            visible.len()
        );
    } else {
        println!(
            "hud_pid={pid} windows={} proc_toolhelp={proc_toolhelp} proc_enum={proc_enum} self_module={self_module} proc_enum_getproc={proc_enum_getproc}",
            ctx.rows.len()
        );
        for row in &ctx.rows {
            println!(
                "  hwnd=0x{:X} class={:?} title={:?} affinity={} visible={}",
                row.hwnd,
                row.class,
                row.title,
                if row.affinity_ok {
                    format!("0x{:X}", row.affinity)
                } else {
                    "error".to_string()
                },
                row.visible
            );
        }
        if let Some((ok, affinity)) = direct {
            println!("  direct affinity ok={ok} value=0x{affinity:X}");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fake HUD process (test fixture)
// ---------------------------------------------------------------------------

fn hud_process() -> Result<(), String> {
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GetMessageW, MSG, RegisterClassW, SW_SHOWNOACTIVATE,
        SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::w;

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let instance = HINSTANCE(module.0);
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: w!("Chrome_WidgetWin_0"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err("RegisterClassW failed".to_string());
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Chrome_WidgetWin_0"),
            w!("OpenCluely HUD"),
            WS_POPUP,
            60,
            60,
            460,
            180,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        println!(
            "hud hwnd=0x{:X} pid={}",
            hwnd.0 as usize,
            std::process::id()
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // No input handling; the window only has to exist.
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Demo
// ---------------------------------------------------------------------------

fn parse_json_u64(output: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let start = output.find(&needle)? + needle.len();
    let rest = &output[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn parse_json_bool(output: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\":");
    let start = output.find(&needle)? + needle.len();
    let rest = &output[start..];
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn spawn_probe(exe: &PathBuf, json: bool, hwnd: Option<usize>, wait_ms: u64) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("__probe");
    if json {
        cmd.arg("--json");
    }
    if let Some(hwnd) = hwnd {
        cmd.arg("--hwnd").arg(format!("0x{hwnd:X}"));
    }
    if wait_ms > 0 {
        cmd.arg("--wait").arg(wait_ms.to_string());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

fn demo() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let dll = resolve_hook_dll().ok_or("no proctor_guard.dll next to the harness")?;

    let mut hud = Command::new(&exe)
        .arg("__hud")
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn hud fixture failed: {e}"))?;
    std::thread::sleep(Duration::from_millis(700));

    let _writer = {
        let mut writer = StateWriter::create(hud.id())?;
        writer.set_active(true);
        writer.set_class_name("Chrome_WidgetWin_0");
        writer
    };

    let baseline = spawn_probe(&exe, true, None, 0)
        .output()
        .map_err(|e| format!("baseline probe failed: {e}"))?;
    let baseline_out = String::from_utf8_lossy(&baseline.stdout).to_string();
    let baseline_windows = parse_json_u64(&baseline_out, "hud_windows").unwrap_or(0);
    let baseline_affinity = parse_json_u64(&baseline_out, "affinity");
    let hwnd = parse_json_u64(&baseline_out, "first_hwnd").unwrap_or(0) as usize;
    let baseline_toolhelp = parse_json_bool(&baseline_out, "proc_toolhelp").unwrap_or(false);
    let baseline_enum = parse_json_bool(&baseline_out, "proc_enum").unwrap_or(false);
    let baseline_enum_getproc =
        parse_json_bool(&baseline_out, "proc_enum_getproc").unwrap_or(false);
    let baseline_ldr = parse_json_bool(&baseline_out, "proc_ldr").unwrap_or(false);
    let baseline_ntquery = parse_json_bool(&baseline_out, "proc_ntquery").unwrap_or(false);
    let baseline_peb_exe = parse_json_bool(&baseline_out, "peb_exe").unwrap_or(false);
    let baseline_hud_pid = parse_json_u64(&baseline_out, "hud_pid").unwrap_or(0);

    if baseline_windows == 0 || hwnd == 0 {
        let _ = hud.kill();
        return Err(format!(
            "baseline probe did not see the fixture: {}",
            baseline_out.trim()
        ));
    }

    let check = spawn_probe(&exe, true, Some(hwnd), 0)
        .output()
        .map_err(|e| format!("baseline window probe failed: {e}"))?;
    let check_out = String::from_utf8_lossy(&check.stdout).to_string();
    let baseline_window_pid = parse_json_u64(&check_out, "window_pid").unwrap_or(0);
    let baseline_window_native = parse_json_bool(&check_out, "window_native").unwrap_or(false);
    let baseline_query_pid = parse_json_u64(&check_out, "window_query_pid").unwrap_or(0);

    let scanned = spawn_probe(&exe, true, Some(hwnd), 3_500)
        .spawn()
        .map_err(|e| format!("hooked probe failed to start: {e}"))?;
    std::thread::sleep(Duration::from_millis(800));
    let injected = inject::inject_dll(scanned.id(), &dll);
    let output = scanned
        .wait_with_output()
        .map_err(|e| format!("hooked probe wait failed: {e}"))?;
    let hooked_out = String::from_utf8_lossy(&output.stdout).to_string();
    if !output.stderr.is_empty() {
        eprintln!(
            "probe stderr: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let hooked_windows = parse_json_u64(&hooked_out, "hud_windows").unwrap_or(u64::MAX);
    let hooked_affinity = parse_json_u64(&hooked_out, "affinity_direct");
    let hooked_toolhelp = parse_json_bool(&hooked_out, "proc_toolhelp").unwrap_or(true);
    let hooked_enum = parse_json_bool(&hooked_out, "proc_enum").unwrap_or(true);
    let hooked_self_module = parse_json_bool(&hooked_out, "self_module").unwrap_or(true);
    let hooked_enum_getproc = parse_json_bool(&hooked_out, "proc_enum_getproc").unwrap_or(true);
    let hooked_ldr = parse_json_bool(&hooked_out, "proc_ldr").unwrap_or(true);
    let hooked_peb_visible = parse_json_bool(&hooked_out, "peb_visible").unwrap_or(true);
    let hooked_peb_exe = parse_json_bool(&hooked_out, "peb_exe").unwrap_or(false);
    let hooked_ntquery = parse_json_bool(&hooked_out, "proc_ntquery").unwrap_or(true);
    let hooked_window_pid = parse_json_u64(&hooked_out, "window_pid").unwrap_or(u64::MAX);
    let hooked_window_native = parse_json_bool(&hooked_out, "window_native").unwrap_or(true);
    let hooked_query_pid = parse_json_u64(&hooked_out, "window_query_pid").unwrap_or(u64::MAX);
    let _ = hud.kill();

    println!("baseline: {baseline_out}");
    println!("hooked:   {hooked_out}");
    if let Err(err) = injected {
        return Err(format!("injection failed: {err}"));
    }
    let baseline_flagged = baseline_affinity == Some(0x11)
        && baseline_toolhelp
        && baseline_enum
        && baseline_enum_getproc
        && baseline_ldr
        && baseline_ntquery
        && baseline_peb_exe
        && baseline_window_pid == baseline_hud_pid
        && baseline_window_native
        && baseline_query_pid == baseline_hud_pid;
    let hooked_clean = hooked_windows == 0
        && hooked_affinity == Some(0)
        && !hooked_toolhelp
        && !hooked_enum
        && !hooked_self_module
        && !hooked_enum_getproc
        && !hooked_ldr
        && !hooked_peb_visible
        && hooked_peb_exe
        && !hooked_ntquery
        && hooked_window_pid == 0
        && !hooked_window_native
        && hooked_query_pid == 0;
    println!(
        "baseline visible={} affinity=0x{:X} toolhelp={} enum={} enum_getproc={} ldr={} ntquery={} | hooked visible={} affinity={:?} toolhelp={} enum={} self_module={} enum_getproc={} ldr={} peb={} ntquery={} native_window={} query_pid={}",
        baseline_windows,
        baseline_affinity.unwrap_or(0),
        baseline_toolhelp,
        baseline_enum,
        baseline_enum_getproc,
        baseline_ldr,
        baseline_ntquery,
        hooked_windows,
        hooked_affinity,
        hooked_toolhelp,
        hooked_enum,
        hooked_self_module,
        hooked_enum_getproc,
        hooked_ldr,
        hooked_peb_visible,
        hooked_ntquery,
        hooked_window_native,
        hooked_query_pid
    );
    if baseline_flagged && hooked_clean {
        println!("PASS: window, process, module and run-time resolver paths all hidden");
        Ok(())
    } else {
        Err("FAIL: hook did not hide the complete detection surface".to_string())
    }
}
