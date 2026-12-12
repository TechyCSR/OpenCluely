# Proctor guard

Proctor guard closes the four detection gaps that `docs/STEALTH.md` lists for
the overlay. It does not change the overlay itself. It changes what a
proctoring agent can observe.

## Gaps and fixes

| Gap | Fix |
| --- | --- |
| `WDA_EXCLUDEFROMCAPTURE` is readable by any process | The injected payload hooks `GetWindowDisplayAffinity` for the HUD window and returns `WDA_NONE` |
| `LLKHF_INJECTED` marks every `SendInput` key | Optional hardware HID path through a CH9329 board or a Pico bridge |
| The process and window names are enumerable | The payload hooks `EnumWindows`, `EnumChildWindows`, `EnumThreadWindows`, `GetClassNameA/W`, `GetWindowTextA/W`, `GetWindowTextLengthA/W`, `GetWindowThreadProcessId`, `NtUserBuildHwndList`, `NtUserQueryWindow`, `FindWindowW/ExW`, `Process32FirstW/NextW`, `EnumProcesses`, `NtQuerySystemInformation`, the module APIs and both resolver paths (`GetProcAddress`, `LdrGetProcedureAddress`) |
| The microphone indicator shows when the app records | `proctorGuardAudio` switches a guarded session to loopback capture, so the indicator stays off |

The first three gaps are covered by `src-tauri/proctor-guard`. The fourth is a
capture-mode setting.

## How it works

1. The app creates a session-local shared mapping with its own PID, a flag
   word and the HUD class name. The object name does not contain the product
   name.
2. `Guard` polls the process list every 2 seconds for known exam browsers
   (`chrome`, `msedge`, `firefox`, `safe-exam-browser`, `lockdown-browser`,
   plus any name in `OPENCLUELY_PROCTOR_PATTERNS`).
3. For each new target it calls `CreateRemoteThread(LoadLibraryW)` with
   `oc_guard.dll`. The DLL finds the shared state, reads the HUD PID and hooks
   the import tables of the target's own modules and its non-system DLLs. An
   elevated target gets one UAC prompt and `oc_guard_cli_x64.exe`. A WOW64
   target gets `oc_guard_cli_x86.exe`.
4. Windows DLLs stay untouched, so a forwarded API cannot call a hook inside
   the DLL that forwards it.
5. The hooks return "no window" and "no process" for the HUD only. Other
   windows and processes pass through unchanged. `GetWindowThreadProcessId`
   and `NtUserQueryWindow` return 0 for a HUD window, so an agent that walks
   `GetWindow` cannot link the window to the app.
6. `GetProcAddress` and `LdrGetProcedureAddress` return the same replacements to
   a caller that resolves an API at run time, and a watchdog re-patches modules
   that load later. The first hit for a name also stores the real function, so
   a hook works even when no import table names it.
7. The payload hides its own module from `Module32FirstW/NextW`,
   `EnumProcessModules*`, `GetModuleHandleW/ExW`, `GetModuleFileNameW` and
   `RtlPcToFileHeader`, and unlinks its entry from the PEB lists and the loader
   hash table. `OcGuardHidden` reports both unlinks.
8. `NtQuerySystemInformation(SystemProcessInformation)` is filtered, and the
   `NtUserBuildHwndList` array drops the HUD window.

The hooks are in the target process. They do not patch kernel structures and
they do not need a driver. When the target exits, the hooks exit with it.

## Build

```
powershell -File scripts/build-oc-guard.ps1
```

The script builds `proctor-guard` and copies the DLL to
`src-tauri/resources/oc_guard.dll`. Tauri copies that file next to the app
binary and into the NSIS bundle.

The script also stages `oc_guard_cli_x64.exe`, the helper that injects through
UAC when a target runs elevated, and the 32-bit payload and helper when the
`i686-pc-windows-gnu` Rust target and a 32-bit MinGW linker are installed.
`Guard` runs the 32-bit helper for a WOW64 target, because a 64-bit process
cannot resolve the 32-bit `LoadLibraryW` address or place the path in low
memory. Without the x86 build, a 32-bit target reports a machine mismatch.

Set `OPENCLUELY_GUARD_DLL` to use a different payload file.

## Settings

`proctorGuard` in `AppSettings` defaults to `true`. The Stealth tab has a
**Proctor Guard** switch. `update_settings` starts or stops the guard to match
the value.

`proctorGuardAudio` defaults to `true`. While the guard is on, audio capture
uses system loopback, so the Windows 11 microphone indicator stays off. Turn
it off to use the microphone and accept the indicator.

Commands:

- `get_proctor_guard_status` returns support, running state, target patterns,
  injected PIDs, the DLL path and the HID port.
- `set_proctor_guard` starts or stops the guard without saving settings.

## Hardware HID path

`SendInput` sets `LLKHF_INJECTED` on every key. A CH9329 board or the
`firmware/pico_ch9329` bridge sends real USB reports instead.

1. Wire the board. See `src-tauri/proctor-guard/firmware/pico_ch9329/README.md`.
2. Set `OPENCLUELY_HID_PORT=COM5` (any free COM port).
3. If the board is not at 115200 baud, set `OPENCLUELY_HID_BAUD` (a factory
   CH9329 runs at 9600).
4. Restart the app. `type_armed_with_gen` checks the variable first and uses
   the HID path for the whole session.

The HID path ignores `typer_trim_indent`. Indentation is typed as written.

`key_for` resolves each character with the active keyboard layout, so AZERTY,
QWERTZ and other layouts type their own characters. Characters that need Ctrl
or Alt (for example AltGr symbols) and characters that are not on the keyboard
return an error. The clipboard paste path still works for those.

## CLI

```
proctor-guard.exe status
proctor-guard.exe inject --pid 1234
proctor-guard.exe run --pid <app-pid> --seconds 30
proctor-guard.exe probe --json
proctor-guard.exe hid-type --port COM5 "hello"
proctor-guard.exe demo
```

`demo` starts a fixture HUD, runs one probe before injection and one after,
and prints PASS when the marker, the window, the window-to-process link, the
window lists (`EnumWindows`, native `NtUserBuildHwndList`), the process lists
(Toolhelp, `EnumProcesses`, native `NtQuerySystemInformation`), the payload
module (module APIs and the PEB loader list) and the run-time resolver paths
(`GetProcAddress`, `LdrGetProcedureAddress`) are all hidden.

## Limits

- A browser that runs at a higher integrity level triggers one UAC prompt. The
  guard starts `oc_guard_cli_x64.exe` through UAC and the helper injects. If
  the prompt is declined, the target stays unprotected.
- A browser with Protected Process Light (PPL) rejects injection. PPL accepts
  only images signed by Microsoft's anti-malware certificate. A self-built
  driver cannot load while HVCI is on, which is the default on Windows 11, and
  PPL ignores unsigned code even when a driver loads.
- Kernel callbacks, ETW providers and screen captures taken below the window
  manager stay visible. Hiding them needs a signed kernel driver that patches
  ETW and object callbacks. HVCI and the Microsoft vulnerable driver blocklist
  reject such drivers.
- The HID path maps characters with the active keyboard layout. Characters that
  need Ctrl or Alt, and characters that are not on the keyboard, return an
  error. The clipboard path covers them.
- A 32-bit target needs `oc_guard_x86.dll` and `oc_guard_cli_x86.exe`. The
  build script creates them only when the `i686-pc-windows-gnu` target and
  `i686-w64-mingw32-gcc` are present.
