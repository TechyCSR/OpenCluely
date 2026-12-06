<div align="center">

# @OpenCluely V2

**The invisible, 100% local-first AI desktop copilot.**

Rebuilt from scratch in **Tauri v2, Rust, and Svelte 5**. It stays lightweight (~6 MB), stays hidden from Zoom, Google Meet, Microsoft Teams, Discord, and OBS, hears both your mic and call audio offline, reads your screen in milliseconds, moves clean code into its own sidebar, and types solutions smoothly into your editor.

<p>
  <a href="https://github.com/TechyCSR/OpenCluely/stargazers"><img src="https://img.shields.io/github/stars/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="GitHub Stars" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases/latest"><img src="https://img.shields.io/github/v/release/TechyCSR/OpenCluely?style=for-the-badge&label=Latest&color=111111&labelColor=000000" alt="Latest release" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases"><img src="https://img.shields.io/github/downloads/TechyCSR/OpenCluely/total?style=for-the-badge&color=111111&labelColor=000000" alt="Total Downloads" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/network/members"><img src="https://img.shields.io/github/forks/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="Forks" /></a>
  <img src="https://img.shields.io/badge/License-MIT-111111?style=for-the-badge&labelColor=000000" alt="MIT License" />
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111?style=for-the-badge&labelColor=000000" alt="Platform Windows x64" />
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

**OpenCluely V2** is a free, private, open-source AI desktop helper built for coding interviews, live debugging, calls, and daily coding. It floats quietly above your apps while staying invisible on Zoom, Google Meet, Microsoft Teams, Discord, and OBS.

No accounts, no monthly fees, and zero telemetry. Every API key stays encrypted on your computer inside Windows Credential Manager, your chats stay saved locally until you delete them, and requests go straight from your PC to the AI provider you pick (or stay 100% offline with Ollama + Whisper).

---

## What Is New in V2

Compared to the [v1 Electron edition (`v1` branch)](https://github.com/TechyCSR/OpenCluely/tree/v1), **V2** moves the entire app to native **Rust + Tauri v2**:

| Area | OpenCluely v1 ([`v1`](https://github.com/TechyCSR/OpenCluely/tree/v1)) | **@OpenCluely V2** |
| :--- | :--- | :--- |
| **Desktop Runtime** | Electron + Chromium bundle | **Tauri v2 + Rust Core + Svelte 5** (~6 MB installer) |
| **Screen-Share Stealth** | Basic content protection | **Windows Capture Hiding (`WDA_EXCLUDEFROMCAPTURE`) + Non-Focus Mode (`WS_EX_NOACTIVATE`)** |
| **Audio & Voice** | Python Whisper CLI / Azure | **Dual Capture (Mic + Speaker Loopback) + Silero VAD v5 + built-in `whisper.cpp`** |
| **Screen Reading** | Full JPEG upload only | **Multi-Monitor Region Snip + Instant Windows OCR + Vision Fallback** |
| **AI Providers (BYOK)** | Gemini primary | **7 Providers With Auto Failover** (Gemini, Groq, OpenRouter, OpenAI, Claude, Ollama, Custom) |
| **Code Workflow** | Inline Markdown blocks | **Dedicated Code Sidebar (Comment-Free) + Humanized Auto-Type (`Play` / `Pause` / `End`) + Admin `Ctrl+V` Fallback** |
| **Chat Memory** | In-memory single view | **Saved Multi-Chat Sessions (`chats.json`) With `< >` Arrows & Isolated Context** |
| **Dependencies** | Required Node/Python setup | **Self-contained C++ runtime, automatic WebView2 check, bundled Inter font** |

---

## Core Highlights

- **Invisible on Screen Share & Focus-Safe:** Hides from Zoom, Teams, Meet, Discord, and OBS. Toolbar and answer buttons never steal keyboard focus, preventing unwanted tab-switch alerts in standard browsers.
- **Offline Dual Audio Input:** Captures both your microphone and computer speaker audio together on Windows. Built-in Whisper voice models (`Base`, `Small`, `Large v3 Turbo`) run locally on CPU with Pause/Resume/Cancel download controls and zero cloud voice cost. Stopping listening (`Alt+R`) flushes any trailing spoken sentence automatically.
- **Gemini Live Real-Time Voice (Optional):** Pick **Gemini Live (Real-Time)** in **Settings -> Audio & Whisper** to stream audio to Google's `gemini-3.5-transcribe-live` model with your existing Gemini key. The **Gemini Live Model** list comes from Google for your key, and you can pick only the models that give captions: voice-chat models such as `gemini-3.8-live` reply only with audio, so Google closes the session. Captions update while people speak, your mic and the speaker audio each get their own session (so labels stay correct), short pauses join into one question, and sessions renew before Google's 10-minute limit. **Auto-Answer Speaker Questions** (off by default, works with every voice engine) sends each finished Speaker question to the AI without a click.
- **Your Own Local Speech Models:** Add any whisper.cpp GGML model (`.bin`) from a file, a download link, or the models folder, or send speech to a local STT server that you run (the whisper.cpp server on your GPU, Speaches, or another OpenAI-style server). Set **Speech Language** to a code such as `ta`, or to `auto`. Setup steps: [docs/LOCAL_STT_MODELS.md](docs/LOCAL_STT_MODELS.md).
- **Full Screen Snap & Multi-Monitor Region Snip:** Snap your whole monitor (`Ctrl+Shift+S`) or drag a box over just the problem on whichever monitor your cursor is on (`Ctrl+Shift+A`). Local Windows OCR extracts problem text in milliseconds before falling back to vision for diagrams.
- **Clean Code Sidebar & Auto-Type:** Cuts code blocks out of chat replies into a clean right-hand Code Sidebar (preventing duplicate clutter) stripped of comments for quick copying or humanized Auto-Type (`Play`, `Pause`, `End`/`Esc`). If targeting an Administrator window blocked by Windows UIPI, code is copied automatically for quick `Ctrl+V`.
- **Saved Multi-Chat History (`< >`):** Every Screen Snap, Region Snip, Voice Question, Dropped File, and Chat Follow-up goes straight to your active chat. Switch saved chats anytime with `< >` arrows, create `+ New Chat`, or delete individual chats.
- **Drag-and-Drop Solving & Resume Profile:** Drop screenshots (`.png`, `.jpg`, `.webp`) or code/text files directly onto the toolbar or answer box to solve, or drop a `.txt`/`.md` resume in Preferences to personalize behavioral answers.
- **In-App Guide, Logs & Polish:** Live filtered logs (`ALL`, `ERROR`, `WARN`, `INFO`) in **Preferences -> Guide & Logs**, plain-English `(i)` tooltips across every setting, one-click **Reset Defaults**, and an **About** tab with live GitHub repository metrics.

---

## Download

| Platform | Installer | Status & Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | [OpenCluely V2 Setup `.exe`](https://github.com/TechyCSR/OpenCluely/releases/latest) | **NSIS Installer (~6 MB):** Self-contained runtime, silent WebView2 check, clean upgrade overwrite, and solid dark Setup Wizard on first run. |
| **macOS & Linux** | Available in `v1` | Pre-built V2 installers currently target Windows x64. For macOS and Linux Electron builds, see the [`v1` branch](https://github.com/TechyCSR/OpenCluely/tree/v1). |

> **First-Time Windows SmartScreen Notice:** Direct unsigned GitHub builds show *"Windows protected your PC -> More info -> Run anyway"* until signed with an Authenticode certificate. Every release ships with `SHA256SUMS.txt` for verification.

---

## How It Works

1. **First Launch Setup:** Opens the solid dark **@OpenCluely V2** Onboarding walkthrough. Verify screen-share invisibility, choose your AI provider (**Google Gemini**, **Groq**, **OpenRouter**, or offline **Ollama**) and click **Test**, then pick your default offline Whisper model.
2. **Whole Screen (`Ctrl+Shift+S`) or Region Snip (`Ctrl+Shift+A`):** Captures your problem and opens the Answer Box immediately with a loading card, streaming explanations on the left and clean code into the **Code Sidebar** on the right.
3. **Live Voice & Dictation (`Alt+R`):** Listens to your mic and speaker audio simultaneously, shows live captions, and dictates directly into your active chat session.
4. **Stay in One Chat or Switch Chats (`< >`):** All queries stay connected in the selected chat until you click `+ New Chat` or delete it.
5. **Auto-Type Into Editors:** Click **Type** inside the Code Sidebar, focus your editor, and pause, resume, or stop anytime with `Play` / `Pause` / `End` (or `Esc`). Typing waits while you hold `Ctrl`, `Alt` or `Win`, so no typed key becomes a shortcut.

---

## Keyboard Shortcuts

| Action | Shortcut | Description |
| :--- | :--- | :--- |
| **Snap Screen** | `Ctrl + Shift + S` | Capture the whole monitor under your cursor and stream solution into active chat |
| **Snip Area** | `Ctrl + Shift + A` | Drag across any region on the monitor under your cursor to solve |
| **Toggle Voice** | `Alt + R` | Start / stop dual mic + speaker transcription (drains trailing speech) |
| **Open / Focus Chat** | `Ctrl + Shift + C` | Open the Answer & Code Sidebar window and focus follow-up input |
| **Click-Through Mode** | `Alt + A` | Let mouse clicks pass straight through the floating Toolbar & Answer Box |
| **Show / Hide Overlay** | `Ctrl + Shift + V` | Instantly hide or restore all OpenCluely windows |
| **Preferences** | `Ctrl + ,` | Open / close Preferences (`Models`, `Audio`, `Skills`, `Stealth`, `Logs`, `About`) |
| **Panic Clear** | `Ctrl + Shift + Q` | Immediately hide overlay, stop audio/typing/Auto-Watch, and wipe the active chat (other chats stay) |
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

OpenCluely collects zero analytics, sends zero telemetry, and requires zero accounts. Audio capture, VAD, Whisper transcription, Windows OCR, chat storage (`chats.json`), and settings (`settings.json`) stay strictly on your local disk, and API keys stay encrypted by **Windows Credential Manager**. Requests only leave your machine to the AI or cloud STT endpoints you explicitly enable.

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
