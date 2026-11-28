# OpenCluely (`rebuild`)

A clean-slate rebuild of OpenCluely powered by **Tauri v2**, a **modular Rust core**, and an ultra-minimal **Svelte 5 + TailwindCSS v4** glassmorphic HUD.

- **Platform Focus (Milestone 1):** Windows 10 (2004+) / Windows 11 (`x64` / `arm64`) with native Win32 stealth (`WDA_EXCLUDEFROMCAPTURE`, `WS_EX_NOACTIVATE`, optional opaque mode), WASAPI dual audio capture (speaker loopback + microphone), Silero VAD + embedded `whisper.cpp`, DPI-aware snipping + `Windows.Media.Ocr`, and multi-provider BYOK streaming.
- **Mac-Ready Architecture:** OS abstractions live behind Rust traits (`src-tauri/src/platform/traits.rs`) so macOS (`NSPanel`, `ScreenCaptureKit`, Apple Vision) scales cleanly in Milestone 2.
- **Privacy Guarantee:** 100% local-first, zero accounts, zero telemetry, Windows Credential Manager key storage.

## Local Development (Windows)

Prerequisites:
- Node.js 20+
- Rust (`rustup` / `cargo` `stable-x86_64-pc-windows-msvc`)
- Visual Studio C++ Build Tools (MSVC + Windows 10/11 SDK) + CMake + LLVM (`libclang`)

```bash
npm install
npm test
npm run tauri dev
```
