# Contributing to OpenCluely V2

Thanks for wanting to make OpenCluely better. Whether you're squashing a tiny bug or tuning the UX, keeping PRs clean makes everyone's life way easier.

## The Golden Rules (Read Before Coding)

1. **One thing per PR.** Fix one bug or add one focused feature at a time. Huge multi-feature mega-PRs are hard to review and usually get sent back to split up.
2. **Respect existing hotkeys & defaults.** Don't remap global shortcuts (like Panic `Ctrl+Alt+Q`, Hide `Ctrl+Shift+V`, or `Ctrl+Shift+Q` browser quit conflicts) or drop in heavy UI bloat without opening an issue to discuss first.
3. **Zero telemetry & stealth first.** OpenCluely never phones home silently, steals focus (`WS_EX_NOACTIVATE`), or leaks overlays onto screen shares (`WDA_EXCLUDEFROMCAPTURE`). Any UI change must stay screen-share invisible and non-activating unless explicitly meant to unlock input.
4. **Keep tests green.** New behavior or bug fixes should ship with unit/UI tests that prove the fix works.

---

## Local Dev Setup (Windows 10/11 x64)

Make sure you have:
- **Node.js 22+** and **npm**
- **Rust (`stable-x86_64-pc-windows-msvc`)**
- **Visual Studio 2022 Build Tools** (`Desktop development with C++`, Windows SDK, CMake, Ninja)
- **LLVM (`libclang.dll`)** for `whisper-rs-sys` (`$env:LIBCLANG_PATH` pointing to the folder with `libclang.dll`)

```powershell
git clone https://github.com/TechyCSR/OpenCluely.git
cd OpenCluely
npm ci
npm run tauri dev
```

To build the installer, or to use the Nemotron offline voice model in a debug build, first run
`npm run fetch:sherpa-onnx`. It puts the sherpa-onnx runtime DLLs and their license texts into `src-tauri/sherpa-onnx`.

---

## Checks to Run Before Opening a PR

Run these locally before pushing (CI checks all of them):

```powershell
# Frontend typecheck, Vitest unit tests, and production bundle
npm run check
npm test
npm run build

# Rust formatting, strict Clippy, and unit tests
cd src-tauri
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

---

## PR Workflow

1. Branch off the latest `main` (`git checkout -b fix/your-topic`).
2. Keep commits clear and focused (`fix(...)`, `feat(...)`, `docs(...)`).
3. Fill out the PR template honestly: link the issue if there is one and explain *what* broke and *how* you tested it.
4. Maintainer (`@TechyCSR`) will review, approve CI if needed, and merge cleanly.
