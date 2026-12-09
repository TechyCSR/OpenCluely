import type { VercelRequest, VercelResponse } from '@vercel/node';
import {
  clearAdminCookie,
  getAdminSecret,
  isAuthorizedAdmin,
  setAdminCookie,
  signSessionToken,
  verifySubmittedSecret,
} from '../../src/auth.js';
import { readBodyWithLimit, sendJson } from '../../src/http.js';
import { hasPersistentStorage } from '../../src/storage.js';

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  const configured = Boolean(getAdminSecret());

  if (req.method === 'GET') {
    const auth = isAuthorizedAdmin(req);
    sendJson(res, 200, {
      authenticated: auth.ok,
      adminConfigured: configured,
      persistentStorage: hasPersistentStorage(),
    });
    return;
  }

  if (req.method === 'DELETE') {
    clearAdminCookie(res);
    sendJson(res, 200, { authenticated: false });
    return;
  }

  if (req.method !== 'POST') {
    sendJson(res, 405, { error: 'Method not allowed' });
    return;
  }

  const secret = getAdminSecret();
  if (!secret) {
    sendJson(res, 503, { error: 'ADMIN_SECRET is not configured in Vercel environment variables.' });
    return;
  }

  const bodyRes = readBodyWithLimit(req, 4096);
  if (!bodyRes.ok) {
    sendJson(res, bodyRes.status, { error: bodyRes.error });
    return;
  }
  const submitted =
    bodyRes.body && typeof bodyRes.body === 'object' && 'secret' in bodyRes.body
      ? String((bodyRes.body as { secret?: unknown }).secret ?? '')
      : '';

  if (!verifySubmittedSecret(submitted, secret)) {
    sendJson(res, 401, { error: 'Invalid admin secret' });
    return;
  }

  const token = signSessionToken(secret);
  setAdminCookie(res, token);
  sendJson(res, 200, {
    authenticated: true,
    persistentStorage: hasPersistentStorage(),
  });
}
