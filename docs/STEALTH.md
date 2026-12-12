# Stealth model and hardening notes

This document describes what the overlay hides from, what it cannot hide, and
which controls belong to the build and the operator instead of the code.

## What the overlay hides

- **Screen capture.** `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` keeps
  the HUD out of DXGI Desktop Duplication, Windows Graphics Capture, and
  BitBlt-based capture (Windows 10 2004 and later). Zoom, Teams, Meet, Discord,
  and OBS all use those paths.
- **Focus changes.** `WS_EX_NOACTIVATE`, `SW_SHOWNOACTIVATE`, and the
  `WM_MOUSEACTIVATE` handler stop the overlay from taking foreground and firing
  `blur`/`visibilitychange` in a proctored browser tab.
- **Task switchers.** `WS_EX_TOOLWINDOW` and `skipTaskbar` keep the windows out
  of Alt+Tab and the taskbar.

## What the overlay cannot hide

1. **`WDA_EXCLUDEFROMCAPTURE` is readable.** Any process can call
   `EnumWindows` and `GetWindowDisplayAffinity` and find a top-level window with
   value `0x11`. No supported API hides the flag. A proctoring agent that checks
   for it will find the HUD.
2. **`SendInput` marks every stroke.** The low-level keyboard hook sees
   `LLKHF_INJECTED` on each injected key. `SendInput` cannot change this.
3. **The process and its files are visible.** Image name, window class, titles,
   install path, uninstall entry, log and chat file names, and update DNS lookups
   are all observable.
4. **The microphone privacy indicator is visible.** Windows 11 shows the mic in
   use in the taskbar. Loopback capture of the render endpoint does not trigger
   it; microphone capture does.

## Proctor guard

`docs/PROCTOR.md` describes the countermeasures for items 1-3:

- A payload DLL is injected into detected exam browsers. It spoofs
  `GetWindowDisplayAffinity` for the HUD window and hides the HUD from
  `EnumWindows`, `FindWindow`, `GetClassNameW`, `GetWindowTextW`,
  `Process32FirstW/NextW` and `EnumProcesses`. It also hides itself from
  module lists and resolves the same replacements through `GetProcAddress`.
  The native `NtUserBuildHwndList` and `NtQuerySystemInformation` lists are
  filtered too.
- `proctor_guard::hid` types through a CH9329 board or the Pico bridge in
  `src-tauri/proctor-guard/firmware`. The keys arrive as real USB reports and
  carry no `LLKHF_INJECTED` flag.
- The mic indicator is handled by `proctorGuardAudio`. With the guard on, audio
  capture uses loopback only, so the Windows 11 microphone dot stays off. Turn
  the option off to use the microphone and accept the indicator.

## Controls in this repository

### Typing

- `humanize.rs` gives each key a log-normal hold time (30-135 ms) and a
  log-normal inter-key gap, slower for symbols and capitals.
- Typing runs in bursts of 9-22 characters with a rest between bursts.
- Enter gets a 120-4000 ms pause, sometimes with a longer read-ahead pause.
- About 0.8% of alphanumeric characters are mistyped with a QWERTY neighbour
  and corrected with Backspace.
- Keys go down and up in separate `SendInput` calls, so the dwell is real.

These changes do not remove `LLKHF_INJECTED`. Only a hardware HID path or a
kernel-level injector does that.

### Capture exclusion

- Every window is created hidden (`visible: false`) and shown only after
  `SetWindowDisplayAffinity` succeeds, so no first frame leaks into a capture.
- `WM_DWMCOMPOSITIONCHANGED`, `WM_DISPLAYCHANGE`, and `WM_SETTINGCHANGE`
  re-apply affinity immediately.
- `WindowCoordinator::spawn_affinity_watch` re-applies affinity every two
  seconds, covering driver resets that send no window message.

### Window identity

- All five windows register the class `Chrome_WidgetWin_0`, which is also the
  class of the WebView2 child inside every window. A blocklist on Tauri's
  default `Window Class` no longer matches.

### Clipboard

The Administrator/UIPI fallback no longer writes the full snippet to the
clipboard. Clipboard readers are common in exam tooling, and a paste leaves no
typing trail. The fallback now returns an actionable error.

### Release binary

`strip = "symbols"`, `panic = "abort"`, `lto = "thin"`, and
`codegen-units = 1` remove symbol names and panic strings that a memory or
`strings` scan can match.

## Controls that belong to the build and the operator

These are not code changes. They decide whether the tool survives a real check.

1. **Do not display the answer on the shared screen.** A second display or a
   phone HUD has no window to enumerate and no affinity flag.
2. **Do not use `SendInput` for keystrokes on a proctored host.** Use a hardware
   HID bridge (CH9329, Pi Pico, Pi Zero) or accept the injected flag.
3. **Remove the product identity from the build.** Rename `productName`,
   `mainBinaryName`, and `identifier`; build with `targets: ["app"]` so no
   uninstall key is written; move logs and chats under a neutral name.
4. **Disable the updater during a session.** A DNS query for
   `server.opencluely.techycsr.dev` is a stable indicator.
5. **Prefer loopback capture.** Mix microphone input into the playback device in
   hardware if the microphone is needed.

## Verification

- Unit tests in `humanize.rs` cover dwell and gap bounds, sample variety, the
  log-normal median, newline pauses, and neighbour selection.
- To check capture exclusion by hand: open the Windows Snipping Tool on a
  monitor while the HUD is visible. The HUD must not appear in the snip.
- To check the typing profile by hand: record the keystrokes into a key
  visualizer and confirm the hold time and interval spread.
- To check the proctor guard by hand: run
  `proctor-guard.exe demo`. It must print `PASS` with one visible HUD window and
  affinity `0x11` before injection, and zero windows and affinity `0` after.
