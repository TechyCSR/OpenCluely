# OpenCluely Server (`server.opencluely.techycsr.dev`)

Vercel Serverless API + Maintainer Dashboard for OpenCluely's update rollout control and opt-in diagnostic reports.
Kept on an independent orphan `server` branch (just like `web`) so desktop app builds on `main` stay isolated.

## Endpoints

### 1. Updater Control Endpoint
- `GET /api/updater/:target/:arch/:currentVersion`
  - Reads the active rollout policy (`paused`, `blockedVersions`, `pinnedTag`) and fetches the signed `latest.json` from GitHub Releases.
  - Returns **`HTTP 204 No Content`** when:
    - Rollout is globally paused via the Admin Kill-Switch (`paused: true`)
    - The latest upstream version is in `blockedVersions`
    - Client is already on or ahead of the allowed version
  - Returns **`HTTP 200 OK`** with the signed manifest JSON when a newer allowed version is available.

### 2. Opt-In Crash & Diagnostic Reports
- `POST /api/reports`
  - Accepts sanitized JSON `{ appVersion, os, osVersion, summary, logs }` (max 256 KB, IP rate-limited to 10/hour).
  - Applies defense-in-depth token redaction (`AIza...`, `sk-...`, `gsk_...`, `Bearer ...`) and returns `{ ok: true, reportId: "OC-XXXX" }`.

### 3. Maintainer Dashboard & Admin APIs
- Dashboard UI: `/` (`public/index.html`)
- `GET | POST | DELETE /api/admin/login`
- `GET | PUT /api/admin/policy`
- `GET | DELETE /api/admin/reports`

## Vercel Deployment Setup

1. Create a Vercel project pointing at the **`server` branch** (Domain: `server.opencluely.techycsr.dev`).
2. Add Environment Variables in Vercel:
   - `ADMIN_SECRET` (**Required**): secret password used to sign into `/` and authenticate `/api/admin/*`.
   - Connect **Upstash Redis / Vercel KV** (`KV_REST_API_URL` & `KV_REST_API_TOKEN`, or `UPSTASH_REDIS_REST_URL` & `UPSTASH_REDIS_REST_TOKEN`) so Kill-Switch toggles and crash reports persist across serverless cold starts.
   - `DISCORD_WEBHOOK_URL` *(Optional)*: notifies your Discord channel when a diagnostic report is submitted.
   - `GITHUB_REPO` *(Optional, defaults to `TechyCSR/OpenCluely`)*.
3. Local verification:
   ```bash
   npm install
   npm run check
   npm test
   ```
