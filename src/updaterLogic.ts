import crypto from 'node:crypto';
import { compareSemver, normalizeVersion } from './semver.js';
import type {
  DiagnosticLogEntry,
  DiagnosticReportInput,
  RolloutPolicy,
  StoredDiagnosticReport,
  UpdaterManifest,
} from './types.js';

const DEFAULT_GITHUB_REPO = 'TechyCSR/OpenCluely';
const MANIFEST_CACHE_TTL_MS = 60_000;

interface CachedManifest {
  fetchedAt: number;
  manifest: UpdaterManifest;
}

interface GitHubReleaseSummary {
  tag_name?: string;
  draft?: boolean;
  prerelease?: boolean;
  assets?: Array<{
    name?: string;
    browser_download_url?: string;
  }>;
}

const manifestCache = new Map<string, CachedManifest>();
const platformManifestCache = new Map<string, { fetchedAt: number; manifest: UpdaterManifest | null }>();

export function manifestUrlForTag(pinnedTag: string | null, repo = process.env.GITHUB_REPO || DEFAULT_GITHUB_REPO): string {
  if (pinnedTag && pinnedTag.trim()) {
    const safeTag = encodeURIComponent(pinnedTag.trim());
    return `https://github.com/${repo}/releases/download/${safeTag}/latest.json`;
  }
  return `https://github.com/${repo}/releases/latest/download/latest.json`;
}

export async function fetchGitHubManifest(
  pinnedTag: string | null,
  fetchImpl: typeof fetch = fetch
): Promise<UpdaterManifest | null> {
  const url = manifestUrlForTag(pinnedTag);
  const cached = manifestCache.get(url);
  if (cached && Date.now() - cached.fetchedAt < MANIFEST_CACHE_TTL_MS) {
    return cached.manifest;
  }

  const res = await fetchImpl(url, {
    signal: AbortSignal.timeout(5000),
    headers: {
      'User-Agent': 'OpenCluely-UpdateServer',
      Accept: 'application/json',
    },
  });

  if (res.status === 404) {
    return null;
  }
  if (!res.ok) {
    throw new Error(`Upstream release manifest returned HTTP ${res.status}`);
  }
  const json = (await res.json()) as UpdaterManifest;
  if (!json || typeof json.version !== 'string' || typeof json.platforms !== 'object') {
    throw new Error('Upstream release manifest JSON is invalid');
  }
  manifestCache.set(url, { fetchedAt: Date.now(), manifest: json });
  return json;
}

function githubHeaders(): Record<string, string> {
  const headers: Record<string, string> = {
    'User-Agent': 'OpenCluely-UpdateServer',
    Accept: 'application/vnd.github+json',
  };
  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }
  return headers;
}

/**
 * Resolves the upstream updater manifest for a specific platform/client channel.
 * Keeps Windows clients strictly on stable `releases/latest` (unless pinned),
 * while allowing macOS clients to discover the latest macOS build (including beta
 * prereleases when `releases/latest` is Windows-only or client runs a prerelease).
 */
export async function fetchGitHubManifestForPlatform(params: {
  pinnedTag: string | null;
  target: string;
  arch: string;
  currentVersion: string;
  blockedVersions?: string[];
  fetchImpl?: typeof fetch;
}): Promise<UpdaterManifest | null> {
  const { pinnedTag, target, arch, currentVersion, blockedVersions = [], fetchImpl = fetch } = params;
  const pinnedOrLatest = await fetchGitHubManifest(pinnedTag, fetchImpl);

  const cleanTarget = target.trim();
  const cleanArch = arch.trim();
  if ((pinnedTag && pinnedTag.trim()) || cleanTarget !== 'darwin') {
    return pinnedOrLatest;
  }

  const platformKey = `${cleanTarget}-${cleanArch}`;
  const wantsPrerelease = normalizeVersion(currentVersion).includes('-');
  const latestAsset = pinnedOrLatest?.platforms?.[platformKey];
  if (latestAsset?.url && latestAsset?.signature && !wantsPrerelease) {
    return pinnedOrLatest;
  }

  const repo = process.env.GITHUB_REPO || DEFAULT_GITHUB_REPO;
  const blockedSet = new Set(blockedVersions.map((v) => normalizeVersion(v)));
  const cacheKey = `${repo}|${platformKey}|${wantsPrerelease ? 'pre' : 'stable'}|${[...blockedSet].sort().join(',')}`;
  const cached = platformManifestCache.get(cacheKey);
  if (cached && Date.now() - cached.fetchedAt < MANIFEST_CACHE_TTL_MS) {
    return cached.manifest ?? pinnedOrLatest;
  }

  try {
    const releasesRes = await fetchImpl(`https://api.github.com/repos/${repo}/releases?per_page=15`, {
      signal: AbortSignal.timeout(5000),
      headers: githubHeaders(),
    });
    if (!releasesRes.ok) {
      return pinnedOrLatest;
    }

    const releases = (await releasesRes.json()) as GitHubReleaseSummary[];
    if (!Array.isArray(releases)) {
      return pinnedOrLatest;
    }

    const candidates = releases
      .filter((rel) => {
        if (!rel || rel.draft || !rel.tag_name) return false;
        const normTag = normalizeVersion(rel.tag_name);
        if (blockedSet.has(normTag)) return false;
        return Boolean(rel.assets?.some((asset) => asset?.name === 'latest.json'));
      })
      .sort((a, b) => compareSemver(normalizeVersion(b.tag_name ?? '0.0.0'), normalizeVersion(a.tag_name ?? '0.0.0')));

    for (const rel of candidates) {
      const candidateManifest = await fetchGitHubManifest(rel.tag_name ?? null, fetchImpl).catch(() => null);
      const asset = candidateManifest?.platforms?.[platformKey];
      if (candidateManifest && asset?.url && asset?.signature) {
        platformManifestCache.set(cacheKey, { fetchedAt: Date.now(), manifest: candidateManifest });
        return candidateManifest;
      }
    }
  } catch {
    // Fall back to latest stable manifest if GitHub Releases listing fails transiently.
  }

  return pinnedOrLatest;
}

export type UpdateDecision =
  | { status: 204; reason: string }
  | { status: 404; reason: string }
  | { status: 200; manifest: UpdaterManifest };

/**
 * Applies rollout policy (`paused`, `blockedVersions`, `pinnedTag`) and SemVer checks.
 * Returns HTTP 204 whenever updates are paused, blocked, unsupported, or already current.
 */
export function evaluateUpdateRequest(params: {
  target: string;
  arch: string;
  currentVersion: string;
  policy: RolloutPolicy;
  manifest: UpdaterManifest | null;
}): UpdateDecision {
  const { target, arch, currentVersion, policy, manifest } = params;

  if (policy.paused) {
    return { status: 204, reason: policy.reason ?? 'Updates paused by maintainer' };
  }

  if (!manifest) {
    return { status: 404, reason: 'No published update manifest found upstream' };
  }

  const normalizedCandidate = normalizeVersion(manifest.version);
  if (policy.blockedVersions.some((v) => normalizeVersion(v) === normalizedCandidate)) {
    return { status: 204, reason: `Version ${normalizedCandidate} is halted` };
  }

  const platformKey = `${target.trim()}-${arch.trim()}`;
  const asset = manifest.platforms[platformKey];
  if (!asset || !asset.url || !asset.signature) {
    return { status: 204, reason: `No release asset for ${platformKey}` };
  }

  if (compareSemver(normalizedCandidate, currentVersion) <= 0) {
    return { status: 204, reason: 'Client is already on latest allowed version' };
  }

  return {
    status: 200,
    manifest: {
      version: normalizedCandidate,
      notes: manifest.notes,
      pub_date: manifest.pub_date,
      platforms: {
        [platformKey]: asset,
      },
    },
  };
}

export function redactSensitiveText(input: string): string {
  return input
    .replace(/AIza[0-9A-Za-z\-_]{20,}/g, 'AIza***REDACTED***')
    .replace(/sk-(?:or-v1-|ant-|proj-)?[0-9A-Za-z\-_]{16,}/g, 'sk-***REDACTED***')
    .replace(/gsk_[0-9A-Za-z]{16,}/g, 'gsk_***REDACTED***')
    .replace(/(Bearer\s+)[0-9A-Za-z\-._~+/]+=*/gi, '$1***REDACTED***');
}

export function sanitizeIncomingReport(raw: unknown): { ok: true; report: StoredDiagnosticReport } | { ok: false; error: string } {
  if (!raw || typeof raw !== 'object') {
    return { ok: false, error: 'JSON object body expected' };
  }
  const obj = raw as Partial<DiagnosticReportInput>;
  const appVersion = typeof obj.appVersion === 'string' ? obj.appVersion.trim().slice(0, 40) : '';
  const os = typeof obj.os === 'string' ? obj.os.trim().slice(0, 40) : '';
  if (!appVersion || !os) {
    return { ok: false, error: 'appVersion and os are required' };
  }
  const osVersion = typeof obj.osVersion === 'string' ? obj.osVersion.trim().slice(0, 80) : undefined;
  const summary =
    typeof obj.summary === 'string' && obj.summary.trim()
      ? redactSensitiveText(obj.summary.trim().slice(0, 1000))
      : undefined;

  const rawLogs = Array.isArray(obj.logs) ? obj.logs.slice(-400) : [];
  const logs: DiagnosticLogEntry[] = [];
  for (const item of rawLogs) {
    if (!item || typeof item !== 'object') continue;
    const entry = item as Partial<DiagnosticLogEntry>;
    const msg = typeof entry.message === 'string' ? redactSensitiveText(entry.message.trim().slice(0, 1200)) : '';
    if (!msg) continue;
    logs.push({
      timestampMs: typeof entry.timestampMs === 'number' && Number.isFinite(entry.timestampMs) ? entry.timestampMs : undefined,
      level: typeof entry.level === 'string' ? entry.level.trim().toUpperCase().slice(0, 12) : 'INFO',
      source: typeof entry.source === 'string' ? entry.source.trim().slice(0, 48) : 'app',
      message: msg,
    });
  }

  const randomHex = crypto.randomBytes(2).toString('hex').toUpperCase();
  return {
    ok: true,
    report: {
      reportId: `OC-${randomHex}`,
      createdAt: new Date().toISOString(),
      appVersion,
      os,
      osVersion,
      summary,
      logs,
    },
  };
}

export function clearManifestCacheForTests(): void {
  manifestCache.clear();
  platformManifestCache.clear();
}
