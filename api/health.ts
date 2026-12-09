import type { VercelRequest, VercelResponse } from '@vercel/node';
import { sendJson } from '../src/http.js';
import { getRolloutPolicy, hasPersistentStorage } from '../src/storage.js';

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  if (req.method !== 'GET') {
    sendJson(res, 405, { error: 'Method not allowed' });
    return;
  }
  try {
    const policy = await getRolloutPolicy();
    sendJson(res, 200, {
      ok: true,
      service: 'opencluely-server',
      persistentStorage: hasPersistentStorage(),
      paused: policy.paused,
      blockedCount: policy.blockedVersions.length,
      pinnedTag: policy.pinnedTag,
    });
  } catch (err) {
    sendJson(res, 500, { ok: false, error: err instanceof Error ? err.message : 'Health check error' });
  }
}
