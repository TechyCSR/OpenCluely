import type { VercelRequest, VercelResponse } from '@vercel/node';
import { isAuthorizedAdmin } from '../../src/auth.js';
import { readBodyWithLimit, sendJson } from '../../src/http.js';
import { getRolloutPolicy, hasPersistentStorage, setRolloutPolicy } from '../../src/storage.js';
import type { RolloutPolicy } from '../../src/types.js';
import { evaluateUpdateRequest, fetchGitHubManifest } from '../../src/updaterLogic.js';

async function buildAdminPolicySnapshot(policy: RolloutPolicy) {
  let upstreamVersion: string | null = null;
  let upstreamError: string | null = null;
  let sampleDecision: { status: number; reason?: string; offeredVersion?: string } = { status: 404 };

  try {
    const manifest = await fetchGitHubManifest(policy.pinnedTag);
    upstreamVersion = manifest?.version ?? null;
    const evalRes = evaluateUpdateRequest({
      target: 'windows',
      arch: 'x86_64',
      currentVersion: '0.0.0',
      policy,
      manifest,
    });
    if (evalRes.status === 200) {
      sampleDecision = { status: 200, offeredVersion: evalRes.manifest.version };
    } else {
      sampleDecision = { status: evalRes.status, reason: evalRes.reason };
    }
  } catch (err) {
    upstreamError = err instanceof Error ? err.message : 'Upstream check failed';
    sampleDecision = { status: 502, reason: upstreamError };
  }

  return {
    policy,
    persistentStorage: hasPersistentStorage(),
    upstreamVersion,
    upstreamError,
    sampleDecision,
  };
}

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  const auth = isAuthorizedAdmin(req);
  if (!auth.ok) {
    sendJson(res, auth.status, { error: auth.error ?? 'Unauthorized' });
    return;
  }

  if (req.method === 'GET') {
    const policy = await getRolloutPolicy();
    sendJson(res, 200, await buildAdminPolicySnapshot(policy));
    return;
  }

  if (req.method === 'PUT' || req.method === 'POST') {
    const parsed = readBodyWithLimit(req, 16 * 1024);
    if (!parsed.ok) {
      sendJson(res, parsed.status, { error: parsed.error });
      return;
    }
    if (!parsed.body || typeof parsed.body !== 'object') {
      sendJson(res, 400, { error: 'Expected JSON object' });
      return;
    }
    const nextPolicy = await setRolloutPolicy(parsed.body as Partial<RolloutPolicy>);
    sendJson(res, 200, await buildAdminPolicySnapshot(nextPolicy));
    return;
  }

  sendJson(res, 405, { error: 'Method not allowed' });
}
