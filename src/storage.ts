import { normalizeVersion } from './semver.js';
import type { RolloutPolicy, StoredDiagnosticReport } from './types.js';

const POLICY_KEY = 'opencluely:rollout:policy';
const REPORTS_LIST_KEY = 'opencluely:reports:list';
const MAX_STORED_REPORTS = 100;

interface KvConfig {
  url: string;
  token: string;
}

function resolveKvConfig(): KvConfig | null {
  const url = (process.env.KV_REST_API_URL ?? process.env.UPSTASH_REDIS_REST_URL ?? '').trim();
  const token = (process.env.KV_REST_API_TOKEN ?? process.env.UPSTASH_REDIS_REST_TOKEN ?? '').trim();
  if (!url || !token) return null;
  return { url: url.replace(/\/+$/, ''), token };
}

export function hasPersistentStorage(): boolean {
  return resolveKvConfig() !== null;
}

async function kvCommand<T = unknown>(cmd: unknown[]): Promise<T | null> {
  const cfg = resolveKvConfig();
  if (!cfg) return null;
  const res = await fetch(cfg.url, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${cfg.token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(cmd),
  });
  if (!res.ok) {
    throw new Error(`KV command failed with HTTP ${res.status}`);
  }
  const data = (await res.json()) as { result?: T; error?: string };
  if (data.error) {
    throw new Error(`KV error: ${data.error}`);
  }
  return data.result ?? null;
}

function defaultPolicyFromEnv(): RolloutPolicy {
  const paused = /^(1|true|yes)$/i.test((process.env.UPDATER_PAUSED ?? '').trim());
  const blockedRaw = (process.env.UPDATER_BLOCKED_VERSIONS ?? '').trim();
  const blockedVersions = blockedRaw
    ? blockedRaw
        .split(',')
        .map((v) => normalizeVersion(v))
        .filter(Boolean)
    : [];
  const pinnedRaw = (process.env.UPDATER_PINNED_TAG ?? '').trim();
  return {
    paused,
    blockedVersions,
    pinnedTag: pinnedRaw || null,
    reason: paused ? 'Paused via environment setting' : null,
    updatedAt: new Date(0).toISOString(),
  };
}

let memoryPolicy: RolloutPolicy | null = null;
let memoryReports: StoredDiagnosticReport[] = [];
const memoryRateLimits = new Map<string, { count: number; resetAtMs: number }>();

export function sanitizePolicyInput(input: Partial<RolloutPolicy>): RolloutPolicy {
  const blockedVersions = Array.isArray(input.blockedVersions)
    ? Array.from(
        new Set(
          input.blockedVersions
            .map((v) => normalizeVersion(String(v)))
            .filter((v) => /^[0-9A-Za-z._+-]+$/.test(v))
        )
      )
    : [];
  const pinnedTag =
    typeof input.pinnedTag === 'string' && input.pinnedTag.trim()
      ? input.pinnedTag.trim()
      : null;
  const reason =
    typeof input.reason === 'string' && input.reason.trim()
      ? input.reason.trim().slice(0, 240)
      : null;
  return {
    paused: Boolean(input.paused),
    blockedVersions,
    pinnedTag,
    reason,
    updatedAt: new Date().toISOString(),
  };
}

export async function getRolloutPolicy(): Promise<RolloutPolicy> {
  if (hasPersistentStorage()) {
    const raw = await kvCommand<string>(['GET', POLICY_KEY]);
    if (typeof raw === 'string' && raw.trim()) {
      try {
        return JSON.parse(raw) as RolloutPolicy;
      } catch {
        return defaultPolicyFromEnv();
      }
    }
    return defaultPolicyFromEnv();
  }
  return memoryPolicy ?? defaultPolicyFromEnv();
}

export async function setRolloutPolicy(input: Partial<RolloutPolicy>): Promise<RolloutPolicy> {
  const policy = sanitizePolicyInput(input);
  if (hasPersistentStorage()) {
    await kvCommand(['SET', POLICY_KEY, JSON.stringify(policy)]);
  } else {
    memoryPolicy = policy;
  }
  return policy;
}

export async function saveDiagnosticReport(report: StoredDiagnosticReport): Promise<void> {
  if (hasPersistentStorage()) {
    await kvCommand(['LPUSH', REPORTS_LIST_KEY, JSON.stringify(report)]);
    await kvCommand(['LTRIM', REPORTS_LIST_KEY, 0, MAX_STORED_REPORTS - 1]);
  } else {
    memoryReports.unshift(report);
    if (memoryReports.length > MAX_STORED_REPORTS) {
      memoryReports = memoryReports.slice(0, MAX_STORED_REPORTS);
    }
  }
}

export async function listDiagnosticReports(): Promise<StoredDiagnosticReport[]> {
  if (hasPersistentStorage()) {
    const items = await kvCommand<string[]>(['LRANGE', REPORTS_LIST_KEY, 0, MAX_STORED_REPORTS - 1]);
    if (!Array.isArray(items)) return [];
    const parsed: StoredDiagnosticReport[] = [];
    for (const item of items) {
      try {
        parsed.push(JSON.parse(item) as StoredDiagnosticReport);
      } catch {
        // Ignore malformed entries
      }
    }
    return parsed;
  }
  return [...memoryReports];
}

export async function deleteDiagnosticReport(reportId: string): Promise<boolean> {
  const reports = await listDiagnosticReports();
  const filtered = reports.filter((r) => r.reportId !== reportId);
  if (filtered.length === reports.length) return false;
  if (hasPersistentStorage()) {
    await kvCommand(['DEL', REPORTS_LIST_KEY]);
    if (filtered.length > 0) {
      const serialized = filtered.slice().reverse().map((r) => JSON.stringify(r));
      await kvCommand(['LPUSH', REPORTS_LIST_KEY, ...serialized]);
    }
  } else {
    memoryReports = filtered;
  }
  return true;
}

export async function checkRateLimit(key: string, maxRequests: number, windowSeconds: number): Promise<boolean> {
  if (hasPersistentStorage()) {
    const rateKey = `opencluely:rl:${key}`;
    const count = await kvCommand<number>(['INCR', rateKey]);
    if (count === 1) {
      await kvCommand(['EXPIRE', rateKey, windowSeconds]);
    }
    return (count ?? 0) <= maxRequests;
  }
  const now = Date.now();
  const existing = memoryRateLimits.get(key);
  if (!existing || existing.resetAtMs <= now) {
    memoryRateLimits.set(key, { count: 1, resetAtMs: now + windowSeconds * 1000 });
    return true;
  }
  existing.count += 1;
  return existing.count <= maxRequests;
}

export function resetMemoryStoreForTests(): void {
  memoryPolicy = null;
  memoryReports = [];
  memoryRateLimits.clear();
}
