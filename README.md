<div align="center">

# @OpenCluely V2

**The invisible, 100% local-first AI desktop copilot.**

Rebuilt from scratch in **Tauri v2, Rust, and Svelte 5** — an ultra-lightweight (~6 MB) stealth overlay that screen sharing cannot see, hears dual mic + speaker audio offline, reads your screen in milliseconds, extracts comment-free code into a dedicated sidebar, and human-types solutions straight into your editor.

<p>
  <a href="https://github.com/TechyCSR/OpenCluely/stargazers"><img src="https://img.shields.io/github/stars/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="GitHub Stars" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases/latest"><img src="https://img.shields.io/github/v/release/TechyCSR/OpenCluely?style=for-the-badge&label=Latest&color=111111&labelColor=000000" alt="Latest release" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases"><img src="https://img.shields.io/github/downloads/TechyCSR/OpenCluely/total?style=for-the-badge&color=111111&labelColor=000000" alt="Total Downloads" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/network/members"><img src="https://img.shields.io/github/forks/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="Forks" /></a>
  <img src="https://img.shields.io/badge/License-MIT-111111?style=for-the-badge&labelColor=000000" alt="MIT License" />
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111?style=for-the-badge&labelColor=000000" alt="Platform Windows x64" />
</p>

<p>
  <b>1,229+ GitHub Stars</b> &nbsp;·&nbsp; <b>10,626+ Release Downloads</b> &nbsp;·&nbsp; <b>289+ Forks</b> &nbsp;·&nbsp; <b>Zero Telemetry &amp; BYOK</b>
</p>

<a href="https://opencluely.techycsr.dev"><b>Website</b></a> &nbsp;|&nbsp;
<a href="#download"><b>Download</b></a> &nbsp;|&nbsp;
<a href="#what-is-new-in-v2"><b>What's New in V2</b></a> &nbsp;|&nbsp;
<a href="#keyboard-shortcuts"><b>Shortcuts</b></a> &nbsp;|&nbsp;
<a href="#build-from-source"><b>Build From Source</b></a> &nbsp;|&nbsp;
<a href="https://x.com/OpenCluely"><b>X @OpenCluely</b></a>

</div>

---

## Demo

https://github.com/user-attachments/assets/896a7140-1e85-405d-bfbe-e05c9f3a816b

---

## What It Is

**OpenCluely V2** is a private, open-source desktop AI copilot built for coding interviews, live debugging, technical discussions, and rapid problem solving. It floats quietly over your workspace while staying hidden from Zoom, Google Meet, Microsoft Teams, Discord, and OBS.

No accounts, no subscriptions, and zero telemetry. Every key is saved locally in **Windows Credential Manager**, chats persist locally on your machine until you delete them, and requests go straight from your PC to the AI provider of your choice (or completely offline via Ollama + local Whisper).

---

## What Is New in V2

Compared to the [v1 Electron runtime (`v1` branch)](https://github.com/TechyCSR/OpenCluely/tree/v1), **V2** moves the entire engine to native **Rust + Win32 + Tauri v2**:

| Area | OpenCluely v1 ([`v1`](https://github.com/TechyCSR/OpenCluely/tree/v1)) | **@OpenCluely V2** |
| :--- | :--- | :--- |
| **Desktop Runtime** | Electron + Chromium bundle | **Tauri v2 + Rust Core + Svelte 5** (~6 MB standalone `.exe`) |
| **Screen-Share Stealth** | Basic content protection | **Win32 Capture Exclusion (`WDA_EXCLUDEFROMCAPTURE`) + Non-Focus Guard (`WS_EX_NOACTIVATE`)** |
| **Audio & Voice** | Python Whisper CLI / Azure | **Native WASAPI Dual Capture (Mic + Speaker Loopback) + Silero VAD v5 + embedded `whisper.cpp`** |
| **Screen Reading** | Full JPEG upload only | **Multi-Monitor Cursor-Aware Snipping + `Windows.Media.Ocr` Fast-Path + Vision Fallback** |
| **AI Providers (BYOK)** | Gemini primary | **7 Providers With Automatic Pre-Token Failover** (Gemini, Groq, OpenRouter, OpenAI, Claude, Ollama, Custom) |
| **Code Workflow** | Inline Markdown blocks | **Dedicated Comment-Free Code Sidebar + Humanized Auto-Type (`Play` / `Pause` / `End`) + Admin `Ctrl+V` Fallback** |
| **Chat Memory** | In-memory single view | **Persistent Multi-Chat Sessions (`chats.json`) With `< >` Arrows & Isolated Context** |
| **Dependencies** | Requires Node/Python runtime on setup | **Static MSVC CRT (no `MSVCP140.dll`), auto WebView2 check, bundled fallback UI font** |

---

## Core Highlights

- **100% Invisible on Screen Share & Focus-Safe** — Hides from Zoom, Teams, Meet, Discord, and OBS. Toolbar and answer buttons never steal keyboard focus, preventing browser tab-switch detection alerts.
- **Invisible Dual Audio Input (Offline)** — Captures your microphone and computer speaker audio simultaneously using native Windows WASAPI. Embedded `whisper.cpp` GGML models (`Base`, `Small`, `Large v3 Turbo`) run locally on CPU with Pause/Resume/Cancel download controls and zero cloud voice cost. Stopping listening (`Alt+R`) flushes any trailing spoken sentence automatically.
- **Instant Whole-Screen Snap & Multi-Monitor Region Snip** — Snap your full screen (`Ctrl+Shift+S`) or drag a region on any active monitor (`Ctrl+Shift+A`). Local Windows OCR extracts problem statements in milliseconds before falling back to vision when diagrams or images are present.
- **Comment-Free Code Sidebar & Auto-Type** — Automatically extracts fenced code snippets out of response prose into a clean right-hand Code Sidebar (eliminating inline duplication) stripped of comments for direct pasting or humanized Auto-Type (`Play`, `Pause`, `End`/`Esc`). If targeting an Administrator window blocked by Windows UIPI, code is copied to clipboard automatically for instant `Ctrl+V`.
- **Persistent Multi-Chat History (`< >`)** — Every Screen Snap, Region Snip, Voice Question, Dropped File, and Chat Follow-up goes strictly to the active chat session. Switch saved chats anytime with `< >` arrows, create `+ New Chat`, or delete individual chats.
- **Drag-and-Drop Solving & Local Profile** — Drop screenshots (`.png`, `.jpg`, `.webp`) or code/text files directly onto the toolbar or answer window to solve, or drop a `.txt`/`.md` resume in Preferences to tailor behavioral answers.
- **In-App Quick Start Guide & Diagnostics Logger** — Live filtered logs (`ALL`, `ERROR`, `WARN`, `INFO`) in **Preferences → Guide & Logs**, plus plain-English `(i)` tooltips across every setting, one-click **Reset Defaults**, and **About** tab with live GitHub repository metrics.

---

## Download

| Platform | Installer | Status & Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | [OpenCluely V2 Setup `.exe`](https://github.com/TechyCSR/OpenCluely/releases/latest) | **NSIS Installer (~6 MB)** · Static CRT, silent WebView2 bootstrapper, clean upgrade overwrite, opens opaque Setup Wizard on first launch. |
| **macOS & Linux** | — | Platform abstractions (`NSPanel` / `ScreenCaptureKit`) are scoped under `src-tauri/src/platform/`; pre-built V2 installers currently target Windows x64. For v1 cross-platform builds, see the [`v1` branch](https://github.com/TechyCSR/OpenCluely/tree/v1). |

> **First-Time Windows SmartScreen Notice:** Direct unsigned GitHub builds show *"Windows protected your PC → More info → Run anyway"* until signed with an Authenticode certificate.

---

## How It Works (0 → 10 Workflow)

1. **First Launch Setup** — Setup opens the solid dark **@OpenCluely V2** Onboarding walkthrough: verify screen-share invisibility, choose your AI provider (**Google Gemini**, **Groq**, **OpenRouter**, or offline **Ollama**) and click **Test**, then pick your default offline Whisper model.
2. **Whole Screen (`Ctrl+Shift+S`) or Region Snip (`Ctrl+Shift+A`)** — Captures your problem and opens the Answer Box immediately with a loading card, streaming explanations on the left and clean code into the **Code Sidebar** on the right.
3. **Live Voice & Dictation (`Alt+R`)** — Listens to your mic and speaker audio simultaneously, shows live captions, and dictates directly into your active chat session.
4. **Stay in One Chat or Switch Chats (`< >`)** — All queries stay connected in the selected chat until you click `+ New Chat` or delete the chat.
5. **Auto-Type Into Editors** — Click **Type** inside the Code Sidebar, focus your editor, and pause, resume, or stop anytime with `Play` / `Pause` / `End` (or `Esc`).

---

## Keyboard Shortcuts

| Action | Shortcut | Description |
| :--- | :--- | :--- |
| **Snap Screen** | `Ctrl + Shift + S` | Capture full screen and stream solution into active chat |
| **Snip Area** | `Ctrl + Shift + A` | Drag across any region on the monitor under your cursor to solve |
| **Toggle Voice** | `Alt + R` | Start / stop dual mic + speaker transcription (drains trailing speech) |
| **Open / Focus Chat** | `Ctrl + Shift + C` | Open the Answer & Code Sidebar window and focus follow-up input |
| **Click-Through Mode** | `Alt + A` | Let mouse clicks pass straight through the floating Toolbar & Answer Box |
| **Show / Hide Overlay** | `Ctrl + Shift + V` | Instantly hide or restore all OpenCluely windows |
| **Preferences** | `Ctrl + ,` | Open / close Preferences (`Models`, `Audio`, `Skills`, `Stealth`, `Logs`, `About`) |
| **Panic Clear** | `Ctrl + Alt + Q` | Immediately hide overlay, stop audio/typing, and wipe active session state |
| **Stop Action** | `Esc` | Abort Auto-Type immediately or cancel an active region snip |

---

## Build From Source

### Prerequisites (Windows 10 / 11 x64)

- **Node.js 22+** and **npm**
- **Rust (`stable-x86_64-pc-windows-msvc`)** via [rustup.rs](https://rustup.rs)
- **Visual Studio 2022 Build Tools** (`Desktop development with C++`, Windows 10/11 SDK, CMake, Ninja)
- **LLVM (`libclang`)** for `whisper-rs-sys` bindgen (set `LIBCLANG_PATH` to the directory containing `libclang.dll`)

### Run Tests & Dev Mode

```powershell
git clone https://github.com/TechyCSR/OpenCluely.git
cd OpenCluely
npm install

# Run frontend type checks & Vitest suite
npm run check
npm test

# Run Rust formatting, linter, and unit tests
cd src-tauri
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cd ..

# Launch live desktop dev mode
npm run tauri dev
```

### Build Windows NSIS Setup `.exe`

```powershell
npx tauri build --bundles nsis
```

Output installer is written to:
`src-tauri/target/release/bundle/nsis/OpenCluely_<version>_x64-setup.exe`

---

## License

OpenCluely is released under the [MIT License](LICENSE).

---

## Privacy & Ethics

OpenCluely collects zero analytics, sends zero telemetry, and requires zero accounts. Audio capture, VAD, Whisper transcription, Windows OCR, chat storage (`chats.json`), and settings (`settings.json`) stay strictly on your local disk, and API keys are stored encrypted by **Windows Credential Manager**. Requests only leave your machine to the AI or cloud STT endpoints you explicitly enable.

OpenCluely is designed for learning, interview practice, and personal productivity. You are responsible for respecting the rules and policies of any platform, employer, or assessment you participate in.

---

## Acknowledgments

- [Tauri v2](https://tauri.app/), [whisper.cpp](https://github.com/ggerganov/whisper.cpp) & [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) for the native Rust & offline speech core
- Google Gemini, Groq, OpenRouter, OpenAI, Anthropic, and Ollama for inference backends
- [Vysper by varun-singhh](https://github.com/varun-singhh/Vysper) for original v1 UI and stealth inspiration

---

<div align="center">

Built & maintained by **[@TechyCSR](https://techycsr.dev)** · **[GitHub](https://github.com/TechyCSR)** · **[X @OpenCluely](https://x.com/OpenCluely)**

If **@OpenCluely V2** helped you, please give the repo a star ⭐

</div>
