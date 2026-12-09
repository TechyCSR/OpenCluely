import type { VercelRequest, VercelResponse } from '@vercel/node';

export function getClientIp(req: VercelRequest): string {
  const fwd = req.headers['x-forwarded-for'];
  if (typeof fwd === 'string' && fwd.trim()) {
    return fwd.split(',')[0]?.trim() || 'unknown';
  }
  if (Array.isArray(fwd) && fwd[0]) {
    return fwd[0].trim();
  }
  return req.socket?.remoteAddress || 'unknown';
}

export function sendJson(res: VercelResponse, status: number, payload: unknown): void {
  res.status(status).setHeader('Content-Type', 'application/json; charset=utf-8').send(JSON.stringify(payload));
}

export function sendNoContent(res: VercelResponse, reason?: string): void {
  if (reason) {
    res.setHeader('X-OpenCluely-Update-Status', reason);
  }
  res.status(204).end();
}

export function readBodyWithLimit(req: VercelRequest, maxBytes: number): { ok: true; body: unknown } | { ok: false; status: number; error: string } {
  const contentLen = Number(req.headers['content-length'] ?? 0);
  if (Number.isFinite(contentLen) && contentLen > maxBytes) {
    return { ok: false, status: 413, error: 'Payload too large' };
  }
  let body = req.body;
  if (typeof body === 'string') {
    if (Buffer.byteLength(body, 'utf8') > maxBytes) {
      return { ok: false, status: 413, error: 'Payload too large' };
    }
    try {
      body = JSON.parse(body);
    } catch {
      return { ok: false, status: 400, error: 'Invalid JSON' };
    }
  } else if (body && typeof body === 'object') {
    const encoded = JSON.stringify(body);
    if (Buffer.byteLength(encoded, 'utf8') > maxBytes) {
      return { ok: false, status: 413, error: 'Payload too large' };
    }
  }
  return { ok: true, body };
}

export function queryParam(req: VercelRequest, name: string): string {
  const val = req.query?.[name];
  if (Array.isArray(val)) return String(val[0] ?? '');
  return typeof val === 'string' ? val : '';
}
