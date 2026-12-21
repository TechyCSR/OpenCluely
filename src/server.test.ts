import type { VercelRequest, VercelResponse } from '@vercel/node';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import adminLoginHandler from '../api/admin/login.js';
import adminPolicyHandler from '../api/admin/policy.js';
import adminReportsHandler from '../api/admin/reports.js';
import reportsHandler from '../api/reports.js';
import updaterHandler from '../api/updater/[target]/[arch]/[currentVersion].js';
import { signSessionToken, verifySessionToken, verifySubmittedSecret } from './auth.js';
import { compareSemver } from './semver.js';
import { resetMemoryStoreForTests, setRolloutPolicy } from './storage.js';
import type { UpdaterManifest } from './types.js';
import {
  clearManifestCacheForTests,
  evaluateUpdateRequest,
  manifestUrlForTag,
  redactSensitiveText,
  sanitizeIncomingReport,
} from './updaterLogic.js';

const SAMPLE_MANIFEST: UpdaterManifest = {
  version: 'v2.0.4',
  notes: 'Signed auto-updater release',
  pub_date: '2026-12-09T10:00:00Z',
  platforms: {
    'windows-x86_64': {
      signature: 'MINISIGN_SIG',
      url: 'https://github.com/TechyCSR/OpenCluely/releases/download/v2.0.4/OpenCluely_2.0.4_x64-setup.exe',
    },
  },
};

function createMockReq(opts: {
  method: string;
  url?: string;
  query?: Record<string, string>;
  headers?: Record<string, string>;
  body?: unknown;
}): VercelRequest {
  return {
    method: opts.method,
    url: opts.url ?? '/',
    query: opts.query ?? {},
    headers: opts.headers ?? {},
    body: opts.body,
    socket: { remoteAddress: '127.0.0.1' },
  } as unknown as VercelRequest;
}

function createMockRes() {
  let statusCode = 200;
  const headers: Record<string, string | string[]> = {};
  let body = '';
  const res = {
    status(code: number) {
      statusCode = code;
      return res;
    },
    setHeader(name: string, val: string | string[]) {
      headers[name.toLowerCase()] = val;
      return res;
    },
    send(payload: string) {
      body = payload;
      return res;
    },
    end() {
      return res;
    },
  } as unknown as VercelResponse;
  return {
    res,
    getStatus: () => statusCode,
    getHeaders: () => headers,
    getJson: () => (body ? JSON.parse(body) : null),
  };
}

describe('semver comparator', () => {
  it('compares normal and prerelease versions properly', () => {
    expect(compareSemver('v2.0.4', '2.0.3')).toBeGreaterThan(0);
    expect(compareSemver('2.0.4', '2.0.4')).toBe(0);
    expect(compareSemver('2.0.3', '2.0.4')).toBeLessThan(0);
    expect(compareSemver('2.0.4', '2.0.4-alpha.1')).toBeGreaterThan(0);
    expect(compareSemver('2.0.4-beta.1', '2.0.4-alpha.9')).toBeGreaterThan(0);
  });
});

describe('rollout kill-switch & manifest evaluation', () => {
  beforeEach(() => {
    resetMemoryStoreForTests();
    clearManifestCacheForTests();
    process.env.ADMIN_SECRET = 'test-super-secret';
  });

  afterEach(() => {
    vi.restoreAllMocks();
    delete process.env.ADMIN_SECRET;
  });

  it('returns 204 immediately when rollout is paused', () => {
    const decision = evaluateUpdateRequest({
      target: 'windows',
      arch: 'x86_64',
      currentVersion: '2.0.3',
      policy: {
        paused: true,
        blockedVersions: [],
        pinnedTag: null,
        reason: 'Investigating regression',
        updatedAt: new Date().toISOString(),
      },
      manifest: SAMPLE_MANIFEST,
    });
    expect(decision).toEqual({ status: 204, reason: 'Investigating regression' });
  });

  it('returns 204 when upstream version is blocked or not newer', () => {
    const blocked = evaluateUpdateRequest({
      target: 'windows',
      arch: 'x86_64',
      currentVersion: '2.0.3',
      policy: {
        paused: false,
        blockedVersions: ['v2.0.4'],
        pinnedTag: null,
        reason: null,
        updatedAt: new Date().toISOString(),
      },
      manifest: SAMPLE_MANIFEST,
    });
    expect(blocked.status).toBe(204);

    const upToDate = evaluateUpdateRequest({
      target: 'windows',
      arch: 'x86_64',
      currentVersion: '2.0.4',
      policy: {
        paused: false,
        blockedVersions: [],
        pinnedTag: null,
        reason: null,
        updatedAt: new Date().toISOString(),
      },
      manifest: SAMPLE_MANIFEST,
    });
    expect(upToDate.status).toBe(204);
  });

  it('builds pinned tag URL cleanly and serves 200 when eligible', () => {
    expect(manifestUrlForTag('v2.0.4', 'TechyCSR/OpenCluely')).toBe(
      'https://github.com/TechyCSR/OpenCluely/releases/download/v2.0.4/latest.json'
    );
    const ok = evaluateUpdateRequest({
      target: 'windows',
      arch: 'x86_64',
      currentVersion: '2.0.3',
      policy: {
        paused: false,
        blockedVersions: [],
        pinnedTag: null,
        reason: null,
        updatedAt: new Date().toISOString(),
      },
      manifest: SAMPLE_MANIFEST,
    });
    expect(ok.status).toBe(200);
    if (ok.status === 200) {
      expect(ok.manifest.version).toBe('2.0.4');
      expect(ok.manifest.platforms['windows-x86_64']?.signature).toBe('MINISIGN_SIG');
    }
  });

  it('serves 200 and switches to 204 when admin toggles Kill-Switch via HTTP handler', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify(SAMPLE_MANIFEST), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    );

    const firstRes = createMockRes();
    await updaterHandler(
      createMockReq({
        method: 'GET',
        query: { target: 'windows', arch: 'x86_64', currentVersion: '2.0.3' },
      }),
      firstRes.res
    );
    expect(firstRes.getStatus()).toBe(200);
    expect(firstRes.getJson().version).toBe('2.0.4');

    // Admin pauses downloads
    const pauseRes = createMockRes();
    await adminPolicyHandler(
      createMockReq({
        method: 'PUT',
        headers: { authorization: 'Bearer test-super-secret' },
        body: { paused: true, reason: 'Stop v2.0.4' },
      }),
      pauseRes.res
    );
    expect(pauseRes.getStatus()).toBe(200);
    expect(pauseRes.getJson().sampleDecision.status).toBe(204);

    // Client check immediately gets 204
    const haltedRes = createMockRes();
    await updaterHandler(
      createMockReq({
        method: 'GET',
        query: { target: 'windows', arch: 'x86_64', currentVersion: '2.0.3' },
      }),
      haltedRes.res
    );
    expect(haltedRes.getStatus()).toBe(204);
  });
});

describe('admin auth & diagnostic reports', () => {
  beforeEach(() => {
    resetMemoryStoreForTests();
    process.env.ADMIN_SECRET = 'test-super-secret';
  });

  afterEach(() => {
    delete process.env.ADMIN_SECRET;
  });

  it('signs and verifies admin session tokens and rejects wrong secrets', () => {
    expect(verifySubmittedSecret('test-super-secret', 'test-super-secret')).toBe(true);
    expect(verifySubmittedSecret('wrong', 'test-super-secret')).toBe(false);

    const token = signSessionToken('test-super-secret', Date.now() + 60_000);
    expect(verifySessionToken(token, 'test-super-secret')).toBe(true);
    expect(verifySessionToken(token, 'other-secret')).toBe(false);

    const expired = signSessionToken('test-super-secret', Date.now() - 1000);
    expect(verifySessionToken(expired, 'test-super-secret')).toBe(false);
  });

  it('redacts sensitive tokens in submitted diagnostic reports', () => {
    const clean = redactSensitiveText(
      'key AIzaSyAbCdEfGhIjKlMnOpQrStUvWxYz1234 and sk-proj-abcdefghijklmnop1234 and gsk_abcdefghijklmnop1234 and Bearer mysecrettoken123'
    );
    expect(clean).not.toContain('AIzaSyAbCdEf');
    expect(clean).not.toContain('sk-proj-abcdef');
    expect(clean).not.toContain('gsk_abcdefgh');
    expect(clean).not.toContain('mysecrettoken123');

    const sanitized = sanitizeIncomingReport({
      appVersion: '2.0.3',
      os: 'windows',
      summary: 'Crash with key AIzaSyAbCdEfGhIjKlMnOpQrStUvWxYz1234',
      logs: [{ level: 'error', source: 'ai', message: 'failed with gsk_abcdefghijklmnop1234' }],
    });
    expect(sanitized.ok).toBe(true);
    if (sanitized.ok) {
      expect(sanitized.report.reportId).toMatch(/^OC-[0-9A-F]{4}$/);
      expect(sanitized.report.summary).toContain('***REDACTED***');
      expect(sanitized.report.logs[0]?.message).toContain('***REDACTED***');
    }
  });

  it('accepts report submission, requires auth to list/delete, and supports login cookie', async () => {
    const unauthRes = createMockRes();
    await adminReportsHandler(createMockReq({ method: 'GET' }), unauthRes.res);
    expect(unauthRes.getStatus()).toBe(401);

    const postRes = createMockRes();
    await reportsHandler(
      createMockReq({
        method: 'POST',
        body: {
          appVersion: '2.0.3',
          os: 'windows',
          summary: 'Capture failed',
          logs: [{ level: 'ERROR', source: 'capture', message: 'BitBlt failed' }],
        },
      }),
      postRes.res
    );
    expect(postRes.getStatus()).toBe(201);
    const { reportId } = postRes.getJson();
    expect(reportId).toMatch(/^OC-[0-9A-F]{4}$/);

    const loginRes = createMockRes();
    await adminLoginHandler(
      createMockReq({ method: 'POST', body: { secret: 'test-super-secret' } }),
      loginRes.res
    );
    expect(loginRes.getStatus()).toBe(200);
    const cookieHeader = String(loginRes.getHeaders()['set-cookie'] ?? '').split(';')[0] ?? '';

    const listRes = createMockRes();
    await adminReportsHandler(
      createMockReq({ method: 'GET', headers: { cookie: cookieHeader } }),
      listRes.res
    );
    expect(listRes.getStatus()).toBe(200);
    expect(listRes.getJson().reports).toHaveLength(1);
    expect(listRes.getJson().reports[0].reportId).toBe(reportId);

    await setRolloutPolicy({ paused: false });
    const delRes = createMockRes();
    await adminReportsHandler(
      createMockReq({
        method: 'DELETE',
        query: { id: reportId },
        headers: { cookie: cookieHeader },
      }),
      delRes.res
    );
    expect(delRes.getStatus()).toBe(200);
  });

  it('serves macOS prerelease builds to darwin without affecting Windows stable clients', async () => {
    resetMemoryStoreForTests();
    clearManifestCacheForTests();
    const macBetaManifest: UpdaterManifest = {
      version: '2.1.0-beta.2',
      notes: 'macOS Beta 2',
      pub_date: '2026-12-21T04:00:00Z',
      platforms: {
        'windows-x86_64': SAMPLE_MANIFEST.platforms['windows-x86_64']!,
        'darwin-aarch64': {
          signature: 'MAC_ARM_SIG',
          url: 'https://github.com/TechyCSR/OpenCluely/releases/download/v2.1.0-beta.2/OpenCluely_2.1.0-beta.2_aarch64.app.tar.gz',
        },
        'darwin-x86_64': {
          signature: 'MAC_X64_SIG',
          url: 'https://github.com/TechyCSR/OpenCluely/releases/download/v2.1.0-beta.2/OpenCluely_2.1.0-beta.2_x64.app.tar.gz',
        },
      },
    };

    const releasesList = [
      {
        tag_name: 'v2.1.0-beta.2',
        draft: false,
        prerelease: true,
        assets: [{ name: 'latest.json' }],
      },
      {
        tag_name: 'v2.0.4',
        draft: false,
        prerelease: false,
        assets: [{ name: 'latest.json' }],
      },
    ];

    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/releases/latest/download/latest.json')) {
        return new Response(JSON.stringify(SAMPLE_MANIFEST), { status: 200 });
      }
      if (url.includes('/repos/TechyCSR/OpenCluely/releases?')) {
        return new Response(JSON.stringify(releasesList), { status: 200 });
      }
      if (url.includes('/releases/download/v2.1.0-beta.2/latest.json')) {
        return new Response(JSON.stringify(macBetaManifest), { status: 200 });
      }
      return new Response('Not found', { status: 404 });
    });

    const winRes = createMockRes();
    await updaterHandler(
      createMockReq({ method: 'GET', query: { target: 'windows', arch: 'x86_64', currentVersion: '2.0.4' } }),
      winRes.res
    );
    expect(winRes.getStatus()).toBe(204);
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    const macRes = createMockRes();
    await updaterHandler(
      createMockReq({ method: 'GET', query: { target: 'darwin', arch: 'aarch64', currentVersion: '2.1.0-beta.1' } }),
      macRes.res
    );
    expect(macRes.getStatus()).toBe(200);
    expect(macRes.getJson().version).toBe('2.1.0-beta.2');
    expect(macRes.getJson().platforms['darwin-aarch64']?.signature).toBe('MAC_ARM_SIG');
  });
});
