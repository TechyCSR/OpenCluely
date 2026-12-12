//! Remote DLL injection by `CreateRemoteThread(LoadLibraryW)`.
//!
//! The hook DLL exports `OcGuardInstall`. A second remote thread calls it after
//! the module is mapped. The export RVA is read from the PE file on disk
//! because the DLL is not loaded in the guard process.

use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, IsWow64Process, OpenProcess, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, WaitForSingleObject,
};
use windows::core::{BOOL, s, w};

const INSTALL_EXPORT: &str = "OcGuardInstall";

fn remote_thread(
    process: HANDLE,
    start: usize,
    parameter: Option<*const c_void>,
    timeout_ms: u32,
) -> Result<u32, String> {
    unsafe {
        let start: windows::Win32::System::Threading::LPTHREAD_START_ROUTINE =
            std::mem::transmute(start);
        let thread = CreateRemoteThread(process, None, 0, start, parameter, 0, None)
            .map_err(|e| format!("CreateRemoteThread failed: {e}"))?;
        let wait = WaitForSingleObject(thread, timeout_ms);
        let mut exit_code = 0u32;
        let read = GetExitCodeThread(thread, &mut exit_code);
        let _ = CloseHandle(thread);
        if wait != WAIT_OBJECT_0 {
            return Err("remote thread did not finish before the timeout".to_string());
        }
        read.map_err(|e| format!("GetExitCodeThread failed: {e}"))?;
        Ok(exit_code)
    }
}

/// Starts the 64-bit helper through UAC. The helper injects and exits, so the
/// OpenCluely process does not have to restart or run elevated itself.
pub fn inject_elevated(cli: &Path, pid: u32, dll: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, w};

    let file = HSTRING::from(cli.as_os_str());
    let parameters = HSTRING::from(format!("inject --pid {pid} --dll \"{}\"", dll.display()));
    let result = unsafe { ShellExecuteW(None, w!("runas"), &file, &parameters, None, SW_HIDE) };
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!(
            "elevation was cancelled or failed (ShellExecute code {code})"
        ))
    }
}

/// Injects through a 32-bit helper, for a WOW64 target. A 64-bit process cannot
/// resolve the 32-bit `LoadLibraryW` address or place the path in low memory.
pub fn inject_via_helper(cli: &Path, pid: u32, dll: &Path) -> Result<(), String> {
    let output = std::process::Command::new(cli)
        .arg("inject")
        .arg("--pid")
        .arg(pid.to_string())
        .arg("--dll")
        .arg(dll)
        .output()
        .map_err(|e| format!("32-bit injector failed to start: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr.trim();
    Err(if message.is_empty() {
        format!("32-bit injector exited with {}", output.status)
    } else {
        message.to_string()
    })
}

/// True when the target runs as a 32-bit process under WOW64.
pub fn is_process_32bit(pid: u32) -> Option<bool> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut wow64 = BOOL(0);
        let ok = IsWow64Process(process, &mut wow64).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| wow64.as_bool())
    }
}

fn strip_extended_prefix(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

/// Full 64-bit load address of a module in the target. `GetExitCodeThread`
/// only returns a 32-bit value, so the `LoadLibraryW` result cannot be used as
/// an address on x64. The module list has the real base.
fn remote_module_base(pid: u32, module_name: &str) -> Result<usize, String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
            .map_err(|e| format!("module snapshot for pid {pid} failed: {e}"))?;
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = None;
        if Module32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szModule
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szModule.len());
                if String::from_utf16_lossy(&entry.szModule[..end])
                    .eq_ignore_ascii_case(module_name)
                {
                    found = Some(entry.modBaseAddr as usize);
                    break;
                }
                entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
                if Module32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        found.ok_or_else(|| format!("module {module_name} is not loaded in pid {pid}"))
    }
}

pub fn inject_dll(pid: u32, dll: &Path) -> Result<(), String> {
    let dll = std::fs::canonicalize(dll)
        .map_err(|e| format!("hook DLL not found at {}: {e}", dll.display()))?;
    let dll_text = strip_extended_prefix(&dll.to_string_lossy()).to_string();
    let machine = pe_machine(&dll)?;
    let export_rva = pe_export_rva(&dll, INSTALL_EXPORT)?;

    unsafe {
        let process = OpenProcess(
            PROCESS_CREATE_THREAD
                | PROCESS_QUERY_INFORMATION
                | PROCESS_VM_OPERATION
                | PROCESS_VM_WRITE
                | PROCESS_VM_READ
                | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
        .map_err(|e| {
            if e.code().0 as u32 == 5 {
                format!(
                    "OpenProcess({pid}) was denied; the target runs at a higher integrity level. Restart OpenCluely as administrator."
                )
            } else {
                format!("OpenProcess({pid}) failed: {e}")
            }
        })?;

        let result = (|| -> Result<(), String> {
            let mut wow64 = BOOL(0);
            let target_32 = IsWow64Process(process, &mut wow64).is_ok() && wow64.as_bool();
            let expected = if target_32 || !cfg!(target_arch = "x86_64") {
                0x014C // IMAGE_FILE_MACHINE_I386
            } else {
                0x8664 // IMAGE_FILE_MACHINE_AMD64
            };
            if machine != expected {
                return Err(format!(
                    "payload machine 0x{machine:X} does not match the target; expected 0x{expected:X}"
                ));
            }

            let utf16: Vec<u16> = dll_text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = utf16.len() * 2;
            let remote_path = VirtualAllocEx(
                process,
                None,
                bytes,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if remote_path.is_null() {
                return Err("VirtualAllocEx for the DLL path failed".to_string());
            }

            let write =
                WriteProcessMemory(process, remote_path, utf16.as_ptr().cast(), bytes, None);
            if let Err(e) = write {
                let _ = VirtualFreeEx(process, remote_path, 0, MEM_RELEASE);
                return Err(format!("WriteProcessMemory of the DLL path failed: {e}"));
            }

            let kernel32 = GetModuleHandleW(w!("kernel32.dll"))
                .map_err(|e| format!("GetModuleHandleW(kernel32) failed: {e}"))?;
            let load_library = GetProcAddress(kernel32, s!("LoadLibraryW"))
                .ok_or_else(|| "GetProcAddress(LoadLibraryW) returned null".to_string())?;
            let loaded = remote_thread(process, load_library as usize, Some(remote_path), 10_000)?;
            let _ = VirtualFreeEx(process, remote_path, 0, MEM_RELEASE);
            if loaded == 0 {
                return Err("LoadLibraryW in the target returned a null module".to_string());
            }

            let module_name = dll
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .ok_or_else(|| "hook DLL path has no file name".to_string())?;
            let base = remote_module_base(pid, &module_name)?;

            let ping_rva = pe_export_rva(&dll, "OcGuardPing")?;
            let ping = remote_thread(process, base + ping_rva as usize, None, 5_000)
                .map_err(|e| format!("OcGuardPing did not return in the target: {e}"))?;
            if ping != 0x0C6D_0001 {
                return Err(format!(
                    "OcGuardPing returned 0x{ping:X}; the payload did not start correctly"
                ));
            }
            let started = remote_thread(process, base + export_rva as usize, None, 20_000)
                .map_err(|e| format!("{e} (module loaded at 0x{base:X})"))?;
            if started == 0 {
                return Err("OcGuardInstall returned failure inside the target".to_string());
            }
            if let Ok(hidden_rva) = pe_export_rva(&dll, "OcGuardHidden")
                && let Ok(flags) = remote_thread(process, base + hidden_rva as usize, None, 5_000)
            {
                eprintln!("proctor-guard: hidden flags=0x{flags:X} (bit0 PEB, bit1 hash)");
            }
            Ok(())
        })();

        let _ = CloseHandle(process);
        result
    }
}

// ---------------------------------------------------------------------------
// Minimal PE reader (export directory only)
// ---------------------------------------------------------------------------

fn u16_at(buf: &[u8], off: usize) -> Result<u16, String> {
    buf.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "PE read out of bounds (u16)".to_string())
}

fn u32_at(buf: &[u8], off: usize) -> Result<u32, String> {
    buf.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "PE read out of bounds (u32)".to_string())
}

fn c_name(buf: &[u8], off: usize) -> Option<&str> {
    let tail = buf.get(off..)?;
    let end = tail.iter().position(|b| *b == 0)?;
    std::str::from_utf8(&tail[..end]).ok()
}

struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_pointer: u32,
    raw_size: u32,
}

/// Maps a relative virtual address to a file offset. The export directory and
/// the name strings live at RVAs, not file offsets, so every read needs this.
fn rva_to_offset(buf: &[u8], sections: &[Section], rva: u32) -> Result<usize, String> {
    for section in sections {
        let span = section.virtual_size.max(section.raw_size);
        if rva >= section.virtual_address && rva < section.virtual_address.saturating_add(span) {
            let delta = rva - section.virtual_address;
            if delta < section.raw_size {
                return Ok((section.raw_pointer + delta) as usize);
            }
            return Err(format!("RVA 0x{rva:X} is in uninitialized section data"));
        }
    }
    if (rva as usize) < buf.len() {
        return Ok(rva as usize); // header RVA
    }
    Err(format!("RVA 0x{rva:X} is not inside any section"))
}

/// Returns the `Machine` field of a PE32 or PE32+ image.
fn pe_machine(path: &Path) -> Result<u16, String> {
    let buf = std::fs::read(path).map_err(|e| format!("read {} failed: {e}", path.display()))?;
    if u16_at(&buf, 0)? != 0x5A4D {
        return Err("not an MZ image".to_string());
    }
    let nt = u32_at(&buf, 0x3C)? as usize;
    if u32_at(&buf, nt)? != 0x0000_4550 {
        return Err("not a PE image".to_string());
    }
    u16_at(&buf, nt + 4)
}

/// Returns the RVA of a named export in a PE32/PE32+ image.
pub fn pe_export_rva(path: &Path, name: &str) -> Result<u32, String> {
    let buf = std::fs::read(path).map_err(|e| format!("read {} failed: {e}", path.display()))?;
    if u16_at(&buf, 0)? != 0x5A4D {
        return Err("not an MZ image".to_string());
    }
    let nt = u32_at(&buf, 0x3C)? as usize;
    if u32_at(&buf, nt)? != 0x0000_4550 {
        return Err("not a PE image".to_string());
    }
    let coff = nt + 4;
    let section_count = u16_at(&buf, coff + 2)? as usize;
    let size_optional = u16_at(&buf, coff + 16)? as usize;
    let optional = coff + 20;
    if optional + size_optional > buf.len() {
        return Err("truncated optional header".to_string());
    }
    let magic = u16_at(&buf, optional)?;
    let data_dir = match magic {
        0x20B => optional + 112, // PE32+
        0x10B => optional + 96,  // PE32
        _ => return Err(format!("unknown optional header magic 0x{magic:X}")),
    };

    let section_table = optional + size_optional;
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let base = section_table + index * 40;
        sections.push(Section {
            virtual_size: u32_at(&buf, base + 8)?,
            virtual_address: u32_at(&buf, base + 12)?,
            raw_size: u32_at(&buf, base + 16)?,
            raw_pointer: u32_at(&buf, base + 20)?,
        });
    }

    let export_rva = u32_at(&buf, data_dir)?;
    if export_rva == 0 {
        return Err("image has no export directory".to_string());
    }
    let export = rva_to_offset(&buf, &sections, export_rva)?;
    let number_of_names = u32_at(&buf, export + 24)? as usize;
    let functions_rva = u32_at(&buf, export + 28)?;
    let names_rva = u32_at(&buf, export + 32)?;
    let ordinals_rva = u32_at(&buf, export + 36)?;
    let functions = rva_to_offset(&buf, &sections, functions_rva)?;
    let names = rva_to_offset(&buf, &sections, names_rva)?;
    let ordinals = rva_to_offset(&buf, &sections, ordinals_rva)?;

    for index in 0..number_of_names {
        let name_rva = u32_at(&buf, names + index * 4)?;
        let name_offset = rva_to_offset(&buf, &sections, name_rva)?;
        if c_name(&buf, name_offset) == Some(name) {
            let ordinal = u16_at(&buf, ordinals + index * 2)? as usize;
            return u32_at(&buf, functions + ordinal * 4);
        }
    }
    Err(format!("export `{name}` not found in {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_prefix_is_stripped() {
        assert_eq!(strip_extended_prefix(r"\\?\C:\x\y.dll"), r"C:\x\y.dll");
        assert_eq!(strip_extended_prefix(r"C:\x\y.dll"), r"C:\x\y.dll");
    }

    #[test]
    fn truncated_images_are_rejected() {
        let dir = std::env::temp_dir();
        let path = dir.join("oc_guard_pe_test.bin");
        std::fs::write(&path, b"MZ").unwrap();
        assert!(pe_export_rva(&path, "x").is_err());
        let _ = std::fs::remove_file(&path);
    }
}
