# Security Policy

OpenCluely handles local screen captures, microphone/loopback audio, **Windows Credential Manager** API keys, and signed app updates — so security and user privacy are non-negotiable.

## Supported Versions

| Version | Supported | Notes |
| :--- | :--- | :--- |
| **`2.0.x` (Latest on `main`)** | ✅ Yes | Active security fixes + signed auto-updates (`v2.0.4+`) |
| `<= 2.0.3` / `v1` (`v1` branch) | ❌ No | Please upgrade to the latest release |

---

## Reporting a Vulnerability (Please Don't Drop It in Public Issues)

If you find a security bug — such as:
- HTML/Markdown XSS or UI injection inside the Answer Deck
- API key leakage in logs, requests, or settings files
- Auto-updater signature bypass (`Minisign` / `server.opencluely.techycsr.dev`)
- Screen-capture / stealth leaks or privilege issues

**Report it privately:**
1. **Preferred:** Open a private report via GitHub Security Advisories:
   [Report a Vulnerability](https://github.com/TechyCSR/OpenCluely/security/advisories/new)
2. **Or email directly:** `csr.info.in@gmail.com` with clear repro steps, affected version, and proof of concept.

We'll acknowledge reports within a few days, validate the root cause, ship a patch + release cleanly, and credit you if you want!
