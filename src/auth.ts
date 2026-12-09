import crypto from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';

const COOKIE_NAME = 'oc_admin';
const SESSION_TTL_MS = 1000 * 60 * 60 * 12;

export function getAdminSecret(): string {
  return (process.env.ADMIN_SECRET ?? '').trim();
}

function safeEqual(a: string, b: string): boolean {
  const bufA = Buffer.from(a, 'utf8');
  const bufB = Buffer.from(b, 'utf8');
  if (bufA.length !== bufB.length) return false;
  return crypto.timingSafeEqual(bufA, bufB);
}

export function signSessionToken(secret: string, expiresAtMs = Date.now() + SESSION_TTL_MS): string {
  const payload = String(expiresAtMs);
  const sig = crypto.createHmac('sha256', secret).update(payload).digest('base64url');
  return `${payload}.${sig}`;
}

export function verifySessionToken(token: string, secret: string, nowMs = Date.now()): boolean {
  const dotIdx = token.indexOf('.');
  if (dotIdx <= 0) return false;
  const payload = token.slice(0, dotIdx);
  const sig = token.slice(dotIdx + 1);
  const expiresAt = Number(payload);
  if (!Number.isFinite(expiresAt) || expiresAt < nowMs) return false;
  const expectedSig = crypto.createHmac('sha256', secret).update(payload).digest('base64url');
  return safeEqual(sig, expectedSig);
}

function parseCookies(cookieHeader: string | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  if (!cookieHeader) return out;
  for (const part of cookieHeader.split(';')) {
    const eq = part.indexOf('=');
    if (eq === -1) continue;
    const key = part.slice(0, eq).trim();
    const val = part.slice(eq + 1).trim();
    if (key) out[key] = decodeURIComponent(val);
  }
  return out;
}

export function isAuthorizedAdmin(req: IncomingMessage): { ok: boolean; status: number; error?: string } {
  const secret = getAdminSecret();
  if (!secret) {
    return {
      ok: false,
      status: 503,
      error: 'ADMIN_SECRET environment variable is not configured on the server.',
    };
  }

  const authHeader = req.headers.authorization;
  if (typeof authHeader === 'string' && authHeader.toLowerCase().startsWith('bearer ')) {
    const token = authHeader.slice(7).trim();
    if (safeEqual(token, secret)) {
      return { ok: true, status: 200 };
    }
  }

  const cookies = parseCookies(req.headers.cookie);
  const cookieToken = cookies[COOKIE_NAME];
  if (cookieToken && verifySessionToken(cookieToken, secret)) {
    return { ok: true, status: 200 };
  }

  return { ok: false, status: 401, error: 'Unauthorized' };
}

export function setAdminCookie(res: ServerResponse, token: string): void {
  const isProd = process.env.NODE_ENV === 'production' || Boolean(process.env.VERCEL);
  const parts = [
    `${COOKIE_NAME}=${encodeURIComponent(token)}`,
    'Path=/',
    'HttpOnly',
    'SameSite=Strict',
    `Max-Age=${Math.floor(SESSION_TTL_MS / 1000)}`,
  ];
  if (isProd) {
    parts.push('Secure');
  }
  res.setHeader('Set-Cookie', parts.join('; '));
}

export function clearAdminCookie(res: ServerResponse): void {
  res.setHeader(
    'Set-Cookie',
    `${COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0`
  );
}

export function verifySubmittedSecret(submitted: string, configuredSecret: string): boolean {
  return Boolean(submitted) && safeEqual(submitted.trim(), configuredSecret);
}
