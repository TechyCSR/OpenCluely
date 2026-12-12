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
   the import tables of every loaded module.
4. The hooks return "no window" and "no process" for the HUD only. Other
   windows and processes pass through unchanged.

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

Characters outside the US HID keymap (for example `é`) return an error. The
clipboard paste path still works for those.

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
and prints PASS when the marker, the window and the process entry are all
hidden.

## Limits

- The payload needs the same integrity level as the target. A browser that
  runs elevated, or with a protected process light policy, rejects the
  remote thread.
- Kernel drivers, ETW providers and screen captures taken below the window
  manager still see the HUD. `WDA_EXCLUDEFROMCAPTURE` hides the window from
  `PrintWindow` and the Desktop Duplication API, not from a camera pointed at
  the screen.
- The guard does not stop an agent from listing loaded modules in its own
  process. The DLL name, `oc_guard.dll`, is visible there.
- Hook coverage is per import table. A target that resolves a function with
  `GetProcAddress` at runtime, or calls the native API directly, bypasses the
  hook.
- The US HID keymap is the only layout. Non-US layouts type wrong characters.
