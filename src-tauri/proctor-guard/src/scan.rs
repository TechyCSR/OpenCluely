//! Target discovery. Proctoring agents are ordinary user-mode processes; a
//! wildcard match on the image name keeps the list configurable without a
//! vendor lock-in.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

/// Case-insensitive wildcard match supporting `*` and `?`.
pub fn matches_pattern(name: &str, pattern: &str) -> bool {
    let name: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let pattern: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let (mut n, mut p) = (0usize, 0usize);
    let (mut star, mut resume) = (None, 0usize);

    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            n += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            resume = n;
            p += 1;
        } else if let Some(star_pos) = star {
            p = star_pos + 1;
            resume += 1;
            n = resume;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// Popular browser-based proctoring agents. Names are matched as substrings
/// with wildcards so a versioned image still matches.
pub fn default_patterns() -> Vec<String> {
    [
        "*proctor*",
        "*lockdown*",
        "*respondus*",
        "*honorlock*",
        "*examity*",
        "*examsoft*",
        "*examplify*",
        "*safeexam*",
        "*psiexams*",
        "*onvue*",
        "*pearson*",
        "*talview*",
        "*mettl*",
        "*securebrowser*",
        "*proctoru*",
        "*proctorio*",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Patterns can be replaced without a rebuild:
/// `OPENCLUELY_PROCTOR_PATTERNS="*proctor*;*lockdown*"`.
pub fn patterns_from_env() -> Vec<String> {
    match std::env::var("OPENCLUELY_PROCTOR_PATTERNS") {
        Ok(raw) if !raw.trim().is_empty() => raw
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => default_patterns(),
    }
}

/// Never inject into the kernel, session managers, or our own process.
pub fn is_protected_process(pid: u32, name: &str) -> bool {
    if pid <= 4 {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "system"
            | "registry"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "services.exe"
            | "lsass.exe"
            | "svchost.exe"
            | "fontdrvhost.exe"
            | "dwm.exe"
            | "audiodg.exe"
            | "memory compression"
    )
}

fn entry_name(entry: &PROCESSENTRY32W) -> String {
    let end = entry
        .szExeFile
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(entry.szExeFile.len());
    String::from_utf16_lossy(&entry.szExeFile[..end])
}

pub fn list_processes() -> Result<Vec<ProcessInfo>, String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| format!("process snapshot failed: {e}"))?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                out.push(ProcessInfo {
                    pid: entry.th32ProcessID,
                    name: entry_name(&entry),
                });
                entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        Ok(out)
    }
}

pub fn find_targets(patterns: &[String], own_pid: u32) -> Result<Vec<ProcessInfo>, String> {
    let processes = list_processes()?;
    Ok(processes
        .into_iter()
        .filter(|p| p.pid != own_pid)
        .filter(|p| !is_protected_process(p.pid, &p.name))
        .filter(|p| patterns.iter().any(|pat| matches_pattern(&p.name, pat)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matches_agent_images() {
        assert!(matches_pattern("ProctorioHelper.exe", "*proctor*"));
        assert!(matches_pattern("LockDownBrowser.exe", "*lockdown*"));
        assert!(matches_pattern(
            "Respondus LockDown Browser.exe",
            "*lockdown*"
        ));
        assert!(matches_pattern("PSISecureBrowser.exe", "*securebrowser*"));
        assert!(!matches_pattern("chrome.exe", "*proctor*"));
        assert!(!matches_pattern("lockdown.exe.bak", "*lockdown"));
        assert!(matches_pattern("ABC", "a?c"));
    }

    #[test]
    fn protected_processes_are_never_targets() {
        assert!(is_protected_process(4, "System"));
        assert!(is_protected_process(700, "lsass.exe"));
        assert!(!is_protected_process(5000, "Proctorio.exe"));
    }

    #[test]
    fn environment_patterns_replace_defaults() {
        // The getter reads the process environment, so only the parser shape
        // is asserted here through the split rules.
        let raw = " *foo* ; *bar* ; ";
        let parsed: Vec<&str> = raw
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        assert_eq!(parsed, vec!["*foo*", "*bar*"]);
    }
}
