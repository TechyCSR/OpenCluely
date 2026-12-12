# Proctor guard

Proctor guard closes the four detection gaps that `docs/STEALTH.md` lists for
the overlay. It does not change the overlay itself. It changes what a
proctoring agent can observe.

## Gaps and fixes

| Gap | Fix |
| --- | --- |
| `WDA_EXCLUDEFROMCAPTURE` is readable by any process | The injected payload hooks `GetWindowDisplayAffinity` for the HUD window and returns `WDA_NONE` |
| `LLKHF_INJECTED` marks every `SendInput` key | Optional hardware HID path through a CH9329 board or a Pico bridge |
| The process and window names are enumerable | The payload hooks `EnumWindows`, `EnumChildWindows`, `EnumThreadWindows`, `GetClassNameW`, `GetWindowTextW`, `GetWindowTextLengthW`, `FindWindowW/ExW`, `Process32FirstW/NextW` and `EnumProcesses` |
| The microphone indicator shows when the app records | Not changed here. The existing audio path decides that. |

The first three gaps are covered by `src-tauri/proctor-guard`.

## How it works

1. The app creates the shared state `Local\OpenCluelyProctorGuard_v1` with its
   own PID, a flag word and the HUD class name.
2. `Guard` polls the process list every 2 seconds for known exam browsers
   (`chrome`, `msedge`, `firefox`, `safe-exam-browser`, `lockdown-browser`,
   plus any name in `OPENCLUELY_PROCTOR_PATTERNS`).
3. For each new target it calls `CreateRemoteThread(LoadLibraryW)` with
   `oc_guard.dll`. The DLL finds the shared state, reads the HUD PID and hooks
   the import tables of the target's own modules and its non-system DLLs.
4. Windows DLLs stay untouched, so a forwarded API cannot call a hook inside
   the DLL that forwards it.
5. The hooks return "no window" and "no process" for the HUD only. Other
   windows and processes pass through unchanged.
6. `GetProcAddress` returns the same replacements to a caller that resolves an
   API at run time, and a watchdog re-patches modules that load later.
7. The payload hides its own module from `Module32FirstW/NextW`,
   `EnumProcessModules*`, `GetModuleHandleW/ExW` and `GetModuleFileNameW`.

The hooks are in the target process. They do not patch kernel structures and
they do not need a driver. When the target exits, the hooks exit with it.

## Build

```
powershell -File scripts/build-oc-guard.ps1
```

The script builds `proctor-guard` and copies the DLL to
`src-tauri/resources/oc_guard.dll`. Tauri copies that file next to the app
binary and into the NSIS bundle.

Set `OPENCLUELY_GUARD_DLL` to use a different payload file.

## Settings

`proctorGuard` in `AppSettings` defaults to `true`. The Stealth tab has a
**Proctor Guard** switch. `update_settings` starts or stops the guard to match
the value.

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
and prints PASS when the marker, the window, the process entries, the payload
module and the run-time `GetProcAddress` path are all hidden.

## Limits

- A browser that runs elevated rejects the remote thread. The guard reports the
  denied `OpenProcess`, and restarting OpenCluely as administrator fixes it.
  Protected Process Light (PPL) rejects the same call even for an
  administrator, and only a signed driver can inject.
- Kernel drivers, ETW providers and screen captures taken below the window
  manager still see the HUD. `WDA_EXCLUDEFROMCAPTURE` hides the window from
  `PrintWindow` and the Desktop Duplication API, not from a camera pointed at
  the screen.
- An agent that walks the PEB loader list directly, without `Module32*`,
  `EnumProcessModules*` or `GetModuleHandleW`, can still find `oc_guard.dll`.
  The guard hides the module from those APIs, not from raw PEB reads.
- Hooks cover the import tables of non-system modules. A target that calls
  `ntdll` directly (`NtQuerySystemInformation`, `NtUserBuildHwndList`) bypasses
  them.
- The HID path maps characters with the active keyboard layout. Characters
  that need Ctrl or Alt, and characters that are not on the keyboard, return an
  error. The clipboard path covers them.
