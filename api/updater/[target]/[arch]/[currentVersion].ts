import type { VercelRequest, VercelResponse } from '@vercel/node';
import { queryParam, sendJson, sendNoContent } from '../../../../src/http.js';
import { getRolloutPolicy } from '../../../../src/storage.js';
import { evaluateUpdateRequest, fetchGitHubManifestForPlatform } from '../../../../src/updaterLogic.js';

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  if (req.method !== 'GET') {
    sendJson(res, 405, { error: 'Method not allowed' });
    return;
  }

  let target = queryParam(req, 'target');
  let arch = queryParam(req, 'arch');
  let currentVersion = queryParam(req, 'currentVersion');

  if ((!target || !arch || !currentVersion) && typeof req.url === 'string') {
    const cleanPath = req.url.split('?')[0] ?? '';
    const segments = cleanPath.replace(/^\/+/, '').split('/');
    // Expect api/updater/:target/:arch/:currentVersion
    if (segments.length >= 5) {
      target = target || decodeURIComponent(segments[2] ?? '');
      arch = arch || decodeURIComponent(segments[3] ?? '');
      currentVersion = currentVersion || decodeURIComponent(segments[4] ?? '');
    }
  }

  if (!target || !arch || !currentVersion) {
    sendJson(res, 400, { error: 'Missing target, arch, or currentVersion' });
    return;
  }

  try {
    const policy = await getRolloutPolicy();
    if (policy.paused) {
      sendNoContent(res, 'paused');
      return;
    }

    const manifest = await fetchGitHubManifestForPlatform({
      pinnedTag: policy.pinnedTag,
      target,
      arch,
      currentVersion,
      blockedVersions: policy.blockedVersions,
    });
    const decision = evaluateUpdateRequest({
      target,
      arch,
      currentVersion,
      policy,
      manifest,
    });

    if (decision.status === 204) {
      sendNoContent(res, decision.reason);
      return;
    }
    if (decision.status === 404) {
      sendJson(res, 404, { error: decision.reason });
      return;
    }
    sendJson(res, 200, decision.manifest);
  } catch (err) {
    sendJson(res, 502, {
      error: err instanceof Error ? err.message : 'Failed evaluating release manifest',
    });
  }
}
