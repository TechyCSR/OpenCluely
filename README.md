# OpenCluely Server (`server.opencluely.techycsr.dev`)

Dedicated backend branch for OpenCluely's update rollout control and opt-in diagnostic reports.
Kept on an independent `server` branch (like `web`) so desktop builds on `main` and the Astro website on `web` stay cleanly separated.

## Planned Endpoints

### 1. Updater Feed & Maintainer Kill-Switch
- `GET /api/updater/:target/:arch/:currentVersion`
  - **Active rollout:** Returns `HTTP 200` with Tauri v2 signed manifest JSON (`version`, `notes`, `pub_date`, `url`, `signature`) referencing the GitHub Release NSIS `.exe`.
  - **Paused / halted rollout (Kill-Switch):** Returns **`HTTP 204 No Content`** so clients immediately treat updates as paused without falling back to GitHub Releases.
  - **Pin safe version:** Optionally serves an older safe release manifest when `currentVersion < pinnedSafeVersion`.

### 2. Opt-In Crash & Diagnostic Log Intake
- `POST /api/reports`
  - Receives user-triggered, token-redacted logs (`logger.rs` entries + app version + Windows build).
  - Returns a short Report ID (e.g. `OC-1234`) for easy issue triage.

### 3. Admin Controls
- Maintainer toggle / dashboard to pause all downloads, halt a specific buggy version, and inspect submitted diagnostic reports.
