import type { VercelRequest, VercelResponse } from '@vercel/node';
import { getClientIp, readBodyWithLimit, sendJson } from '../src/http.js';
import { checkRateLimit, saveDiagnosticReport } from '../src/storage.js';
import { sanitizeIncomingReport } from '../src/updaterLogic.js';

const MAX_REPORT_BYTES = 256 * 1024;
const MAX_REPORTS_PER_HOUR = 10;

async function notifyWebhook(reportId: string, appVersion: string, os: string, summary?: string): Promise<void> {
  const webhookUrl = (process.env.DISCORD_WEBHOOK_URL ?? '').trim();
  if (!webhookUrl) return;
  try {
    await fetch(webhookUrl, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      signal: AbortSignal.timeout(3000),
      body: JSON.stringify({
        content: `**OpenCluely Diagnostic Report \`${reportId}\`**\nVersion: \`${appVersion}\` · OS: \`${os}\`${summary ? `\nNote: ${summary.slice(0, 300)}` : ''}`,
      }),
    });
  } catch {
    // Best-effort notification only
  }
}

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  if (req.method !== 'POST') {
    sendJson(res, 405, { error: 'Method not allowed' });
    return;
  }

  const ip = getClientIp(req);
  const allowed = await checkRateLimit(`reports:${ip}`, MAX_REPORTS_PER_HOUR, 3600);
  if (!allowed) {
    sendJson(res, 429, { error: 'Too many diagnostic reports from this IP. Please try again later.' });
    return;
  }

  const parsedBody = readBodyWithLimit(req, MAX_REPORT_BYTES);
  if (!parsedBody.ok) {
    sendJson(res, parsedBody.status, { error: parsedBody.error });
    return;
  }

  const sanitized = sanitizeIncomingReport(parsedBody.body);
  if (!sanitized.ok) {
    sendJson(res, 400, { error: sanitized.error });
    return;
  }

  await saveDiagnosticReport(sanitized.report);
  await notifyWebhook(
    sanitized.report.reportId,
    sanitized.report.appVersion,
    sanitized.report.os,
    sanitized.report.summary
  );

  sendJson(res, 201, {
    ok: true,
    reportId: sanitized.report.reportId,
    createdAt: sanitized.report.createdAt,
  });
}
