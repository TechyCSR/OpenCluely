<div align="center">

# OpenCluely V2

**Your invisible, zero-BS, local-first AI desktop copilot.**

Rebuilt from the ground up in **Tauri v2, Rust, and Svelte 5**. It stays tiny (~6 MB), vanishes on Zoom, Google Meet, Microsoft Teams, Discord, and OBS, hears your mic + call audio offline, reads your screen in milliseconds, splits clean code into its own sidebar, types solutions smoothly into editors, and auto-updates cleanly inside the app.

<p>
  <a href="https://github.com/TechyCSR/OpenCluely/stargazers"><img src="https://img.shields.io/github/stars/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="GitHub Stars" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases/latest"><img src="https://img.shields.io/github/v/release/TechyCSR/OpenCluely?style=for-the-badge&label=Latest&color=111111&labelColor=000000" alt="Latest release" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/releases"><img src="https://img.shields.io/github/downloads/TechyCSR/OpenCluely/total?style=for-the-badge&color=111111&labelColor=000000" alt="Total Downloads" /></a>
  <a href="https://github.com/TechyCSR/OpenCluely/network/members"><img src="https://img.shields.io/github/forks/TechyCSR/OpenCluely?style=for-the-badge&color=111111&labelColor=000000" alt="Forks" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-111111?style=for-the-badge&labelColor=000000" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64%20%7C%20macOS%2013%2B-111111?style=for-the-badge&labelColor=000000" alt="Platform Windows x64 and macOS 13+" />
</p>

<a href="https://opencluely.techycsr.dev"><b>Website</b></a> &nbsp;|&nbsp;
<a href="#download"><b>Download</b></a> &nbsp;|&nbsp;
<a href="#whats-new-in-v2"><b>What's New in V2</b></a> &nbsp;|&nbsp;
<a href="#keyboard-shortcuts"><b>Shortcuts</b></a> &nbsp;|&nbsp;
<a href="#build-from-source"><b>Build From Source</b></a> &nbsp;|&nbsp;
<a href="CONTRIBUTING.md"><b>Contributing</b></a> &nbsp;|&nbsp;
<a href="https://x.com/OpenCluely"><b>X (OpenCluely)</b></a>

</div>

---

## Demo

https://github.com/user-attachments/assets/896a7140-1e85-405d-bfbe-e05c9f3a816b

---

## What It Is

**OpenCluely V2** is a free, private, open-source AI desktop sidekick for coding interviews, live debugging, meetings, and everyday dev work. It floats quietly over your apps while staying invisible on Zoom, Google Meet, Microsoft Teams, Discord, and OBS.

No logins, no subscriptions, no background tracking. Your API keys stay encrypted inside **Windows Credential Manager** or **macOS Keychain**, chats stay on your own drive until you wipe them, and prompts go straight from your PC or Mac to whichever AI provider you pick (or stay 100% offline with Ollama + Whisper).

---

## What's New in V2

Compared to the [v1 Electron edition (`v1` branch)](https://github.com/TechyCSR/OpenCluely/tree/v1), **V2** is a native **Rust + Tauri v2** rebuild:

| Area | OpenCluely v1 ([`v1`](https://github.com/TechyCSR/OpenCluely/tree/v1)) | **OpenCluely V2** |
| :--- | :--- | :--- |
| **Desktop Runtime** | Heavy Electron + Chromium bundle | **Tauri v2 + Rust + Svelte 5** (~6 MB installer) |
| **Screen-Share Stealth** | Basic content protection | **Capture Hiding (`WDA_EXCLUDEFROMCAPTURE` / `NSWindowSharingNone`) + Non-Focus Mode** |
| **Audio & Voice** | Python Whisper CLI / Azure | **Dual Capture (WASAPI / CoreAudio + ScreenCaptureKit) + Silero VAD v5 + `whisper.cpp`** |
| **Screen Reading** | Full JPEG upload only | **Cursor-Monitor Snap + Region Snip + Native OCR (Windows OCR / Apple Vision) + Vision Fallback** |
| **AI Providers (BYOK)** | Gemini primary | **7 Providers With Auto Failover** (Gemini, Groq, OpenRouter, OpenAI, Claude, Ollama, Custom) |
| **Code Workflow** | Inline Markdown blocks | **Dedicated Code Sidebar (Comment-Free) + Auto-Type (`Play` / `Pause` / `End`) + Tap-to-Type** |
| **Chat & Updates** | In-memory single view, manual updates | **Saved Multi-Chat Sessions (`chats.json`) + Signed In-App Auto-Updater (`v2.0.4+`)** |
| **Setup & Runtime** | Required Node/Python setup | **Self-contained C++ runtime, silent WebView2 check, bundled Inter font** |

---

## Core Highlights

- **Invisible on Screen Share & Focus-Safe:** Hides from Zoom, Teams, Meet, Discord, and OBS. Buttons never steal keyboard focus so standard browsers don't fire random *"tab switched"* alerts. Even if you hide the overlay (`Ctrl+Shift+V`) and relaunch the app shortcut, single-instance relaunch brings your HUD right back cleanly.
- **Offline Dual Audio + Smart Captions:** Listens to your mic and speaker loopback together (WASAPI on Windows, CoreAudio + ScreenCaptureKit on macOS). Local Whisper models (`Base`, `Small`, `Large v3 Turbo`) run on CPU with Pause/Resume/Cancel downloads and $0 voice bills, plus automatic trailing-sentence drain when you stop (`Alt+R` / `Ctrl+Option+R`).
- **Gemini Live Real-Time Voice (Optional):** Pick **Gemini Live (Real-Time)** in **Settings -> Audio & Whisper** to stream audio to Google's `gemini-3.5-transcribe-live` model with your existing Gemini key. Captions update while people speak, your mic and the speaker audio each get their own session (so labels stay correct), short pauses join into one question, and sessions renew before Google's 10-minute limit.
- **Cursor-Monitor Snap, Region Snip & Live Watch:** Hit `Ctrl+Shift+S` to snap the monitor under your cursor (or `Ctrl+Shift+A` to drag a region). Native OCR (Windows OCR / Apple Vision) reads text in milliseconds before falling back to vision for diagrams. Need hands-free tracking? Toggle **Live Watch** for automatic interval checks.
- **Clean Code Sidebar, Auto-Type & Tap-to-Type:** Moves code blocks into a right-hand sidebar stripped of comments. Use humanized **Auto-Type** (with live countdown + `Play`, `Pause`, `End`/`Esc`), or flip on **Tap-to-Type** *(Experimental)* to type one character of the solution per key tap at your own pace. Administrator windows blocked by UIPI fall back to auto-clipboard + `Ctrl+V`.
- **Saved Multi-Chat Sessions (`< >`):** Every Snap, Snip, Voice turn, Dropped File, and follow-up lands in your active chat. Hop between chats with `< >`, start `+ New Chat`, or wipe an active session anytime.
- **Drag-and-Drop Solving & Profile Context:** Drop screenshots (`.png`, `.jpg`, `.webp`) or code/text files straight onto the pill or Answer Box, or drop a `.txt`/`.md` resume in Preferences to tailor behavioral answers.
- **Signed In-App Auto-Updater (`v2.0.4+`):** Checks quietly after startup and keeps a **Check Updates** button right in the Settings header and **Preferences -> About**. When a new version drops, a subtle `i` icon lights up on the pill and an **Install** button shows in Settings (verified with Minisign + rollout control at `server.opencluely.techycsr.dev`, with cancellable downloads and zero settings/key loss across updates).
- **Guide, Logs & Honest UI:** Filterable live logs (`ALL`, `ERROR`, `WARN`, `INFO`) in **Preferences -> Guide & Logs**, plain-English `(i)` tooltips across settings, one-click **Reset Defaults**, and live repo stats in **About**.

---

## Download

| Platform | Installer | How to Install |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | 1-Line Installer or [Setup `.exe`](https://github.com/TechyCSR/OpenCluely/releases/latest) | **1-Line PowerShell Install (Recommended):**<br>`irm https://opencluely.techycsr.dev/install-win.ps1 \| iex`<br>Or run the NSIS `.exe` directly (click **More info -> Run anyway** on SmartScreen), preserves settings & auto-updates in-app (`v2.0.4+`). |
| **macOS 13+ (Apple Silicon & Intel)** | 1-Line Installer or [`.dmg` Downloads](https://github.com/TechyCSR/OpenCluely/releases/latest) | **1-Line Terminal Install (Recommended):**<br>`curl -fsSL https://opencluely.techycsr.dev/install-mac.sh \| bash`<br>Or download `_aarch64.dmg` (M1-M4) / `_x64.dmg` (Intel), drag to **Applications**, and run `xattr -cr /Applications/OpenCluely.app`. |
| **Linux** | Available in `v1` | For Linux Electron builds, check the [`v1` branch](https://github.com/TechyCSR/OpenCluely/tree/v1). |

> **macOS Spotlight & Permissions Note:** After installing into `/Applications`, search **OpenCluely** in Spotlight (`Cmd + Space`) or Applications/Launchpad, and grant **Screen & System Audio Recording** and **Microphone** in Onboarding (plus **Accessibility** for Auto-Type). Both Windows and macOS ship signed in-app auto-updates via `server.opencluely.techycsr.dev`.

---

## Quick Flow

1. **Setup Wizard:** First launch opens the Onboarding walkthrough: check screen-share invisibility, drop in an AI key (**Google Gemini**, **Groq**, **OpenRouter**, **OpenAI**, **Claude**, or local **Ollama**) and hit **Test**, then pick your default offline Whisper model.
2. **Snap (`Ctrl+Shift+S`) or Snip (`Ctrl+Shift+A`):** Captures your problem and opens the Answer Box with streaming explanations on the left and clean code in the **Code Sidebar** on the right.
3. **Live Voice (`Alt+R`):** Captures mic + speaker audio with live captions so you can solve spoken questions straight in the active chat.
4. **Stay in Context (`< >`):** Follow-ups, voice turns, files, and screenshots stay grouped per chat session.
5. **Type Cleanly:** Hit **Type** (or enable **Tap** when turned on in Settings) and steer anytime with `Play` / `Pause` / `End` or `Esc`. Typing waits while you hold `Ctrl`, `Alt` or `Win`, so no typed key becomes a shortcut.

---

## Keyboard Shortcuts

| Action | Shortcut | Description |
| :--- | :--- | :--- |
| **Snap Screen** | `Ctrl + Shift + S` | Capture the whole monitor under your cursor and solve |
| **Snip Area** | `Ctrl + Shift + A` | Drag across any region on your cursor's monitor to solve |
| **Toggle Voice** | `Alt + R` *(Win)* / `Ctrl + Option + R` *(Mac)* | Start / stop dual mic + speaker transcription (drains trailing speech) |
| **Open / Focus Chat** | `Ctrl + Shift + C` | Open the Answer & Code Sidebar window and focus follow-up input |
| **Click-Through Mode** | `Alt + A` *(Win)* / `Ctrl + Option + A` *(Mac)* | Let mouse clicks pass straight through the floating Toolbar & Answer Box |
| **Show / Hide Overlay** | `Ctrl + Shift + V` | Instantly hide or restore all OpenCluely windows |
| **Preferences** | `Ctrl + ,` | Open / close Preferences (`Models`, `Audio`, `Skills`, `Stealth`, `Logs`, `About`) |
| **Panic Clear** | `Ctrl + Alt + Q` *(Win)* / `Ctrl + Option + Q` *(Mac)* | Immediately hide overlay, stop audio/typing/Auto-Watch, and wipe active session state |
| **Stop Action** | `Esc` | Abort Auto-Type / Tap-to-Type immediately or cancel an active region snip |

---

## Build From Source

### Prerequisites (Windows 10 / 11 x64)

- **Node.js 22+** and **npm**
- **Rust (`stable-x86_64-pc-windows-msvc`)** via [rustup.rs](https://rustup.rs)
- **Visual Studio 2022 Build Tools** (`Desktop development with C++`, Windows 10/11 SDK, CMake, Ninja)
- **LLVM (`libclang.dll`)** for `whisper-rs-sys` bindgen (`$env:LIBCLANG_PATH` set to the folder containing `libclang.dll`)

### Run Checks & Dev Mode

```powershell
git clone https://github.com/TechyCSR/OpenCluely.git
cd OpenCluely
npm ci

# Frontend typechecks & Vitest suite
npm run check
npm test
npm run build

# Rust formatting, strict Clippy, and unit tests (from VS Developer prompt or with LIBCLANG_PATH + Ninja set)
cd src-tauri
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cd ..

# Launch live desktop dev mode
npm run tauri dev
```

### Build Local Windows NSIS Setup `.exe`

Because release artifacts enable updater signing (`createUpdaterArtifacts: true`), pass an inline config override when building unsigned installers locally without `TAURI_SIGNING_PRIVATE_KEY`:

```powershell
npx tauri build --bundles nsis -c '{"bundle":{"createUpdaterArtifacts":false}}'
```

*(For portable CPU compatibility matching release CI, also set `$env:GGML_NATIVE="OFF"; $env:GGML_AVX512="OFF"` before building.)*

Output installer lands at:
`src-tauri/target/release/bundle/nsis/OpenCluely_<version>_x64-setup.exe`

---

### Build & Run on macOS (Apple Silicon & Intel)

#### Prerequisites (macOS 13.0+)

- **macOS 13.0 (Ventura) or newer** (required by `ScreenCaptureKit` for native system audio capture)
- **Xcode Command Line Tools** + **Homebrew packages** (`cmake`, `llvm`, `node`, `rust`):

```zsh
xcode-select --install
brew install cmake llvm node rust
# Apple Silicon Macs: load Homebrew into your current terminal PATH (and persist for new terminals)
echo 'eval "$(/opt/homebrew/bin/brew shellenv)"' >> ~/.zprofile
eval "$(/opt/homebrew/bin/brew shellenv)"
```

*(Prefer `rustup` instead of Homebrew `rust`? Run `brew install rustup && rustup-init -y && source "$HOME/.cargo/env"`.)*

#### Compile, Test & Run in Dev Mode

```zsh
git clone https://github.com/TechyCSR/OpenCluely.git
cd OpenCluely
eval "$(/opt/homebrew/bin/brew shellenv)" 2>/dev/null || true
export LIBCLANG_PATH="$(brew --prefix llvm)/lib"

npm ci
npm run check
npm test
npm run build

cd src-tauri
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cd ..

npm run tauri dev
```

#### Build `.app` & `.dmg` Bundle Locally

Pass the inline config override so unsigned local builds skip updater signing (`TAURI_SIGNING_PRIVATE_KEY`):

```zsh
eval "$(/opt/homebrew/bin/brew shellenv)" 2>/dev/null || true
export LIBCLANG_PATH="$(brew --prefix llvm)/lib"
export MACOSX_DEPLOYMENT_TARGET=13.0
export CMAKE_OSX_DEPLOYMENT_TARGET=13.0
export GGML_NATIVE=OFF
npx tauri build --bundles app,dmg -c '{"bundle":{"createUpdaterArtifacts":false}}'
```

*(On headless/SSH macOS builds without an active Finder desktop session, prepend `CI=true` so `.dmg` creation skips Finder AppleScript styling.)*

*(Pass `--target universal-apple-darwin` after `rustup target add aarch64-apple-darwin x86_64-apple-darwin` if you want a universal binary.)*

Build outputs land at:
- `src-tauri/target/release/bundle/macos/OpenCluely.app`
- `src-tauri/target/release/bundle/dmg/OpenCluely_<version>_aarch64.dmg` (or `_x64.dmg` on Intel)

#### First-Launch macOS Permissions & Gatekeeper Note

1. **Unsigned Gatekeeper quarantine:** If macOS blocks launching a locally copied or unsigned `.app` ("OpenCluely is damaged / cannot be opened"), strip quarantine and open it cleanly:
   ```bash
   xattr -cr /Applications/OpenCluely.app
   open /Applications/OpenCluely.app
   ```
2. **Privacy & Security permissions** (prompted automatically in Onboarding, or under **System Settings -> Privacy & Security**):
   - **Screen & System Audio Recording:** needed for Snap/Snip captures and system/call loopback audio (`ScreenCaptureKit`).
   - **Microphone:** needed for mic capture.
   - **Accessibility:** needed only for **Auto-Type** and **Tap-to-Type** (`CGEvent` / `CGEventTap`). Without it, snippets copy cleanly to clipboard for `Cmd + V`.
3. **macOS Shortcuts:** OpenCluely uses `Ctrl + Shift + S` (Snap), `Ctrl + Shift + A` (Snip), `Ctrl + Option + R` (Voice), `Ctrl + Shift + C` (Chat), `Ctrl + Option + A` (Click-through), `Ctrl + Shift + V` (Show/Hide), `Ctrl + ,` (Preferences), `Ctrl + Option + Q` (Panic Clear), and `Esc` (Stop).

---

## Contributing & Security

- Wanna contribute? Read [CONTRIBUTING.md](CONTRIBUTING.md) first: keep PRs focused to one bug/feature at a time and follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- Found a security issue? Check [SECURITY.md](SECURITY.md) to report it privately instead of posting in public issues.

---

## Privacy & Ethics

OpenCluely collects zero analytics, sends zero background telemetry, and requires zero accounts. Audio capture, VAD, Whisper transcription, local OCR (Windows OCR / Apple Vision), chat storage (`chats.json`), and settings (`settings.json`) stay strictly on your local disk, and API keys stay encrypted by **Windows Credential Manager** or **macOS Keychain**.

OpenCluely is built for learning, interview prep, and personal productivity. You are responsible for following the rules of any platform, employer, or assessment you join.

---

## License

Released under the [MIT License](LICENSE) | Copyright © 2025–2026 **@TechyCSR**.

---

## Acknowledgments

- [Tauri v2](https://tauri.app/), [whisper.cpp](https://github.com/ggerganov/whisper.cpp) & [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) for the native Rust & offline speech core
- Google Gemini, Groq, OpenRouter, OpenAI, Anthropic, and Ollama for inference backends
- [Vysper by varun-singhh](https://github.com/varun-singhh/Vysper) for original v1 UI and stealth inspiration

---

<div align="center">

Built & maintained by **[@TechyCSR](https://techycsr.dev)** · **[GitHub](https://github.com/TechyCSR)** · **[X (OpenCluely)](https://x.com/OpenCluely)**

If **OpenCluely V2** helped you out, drop a star ⭐

</div>
