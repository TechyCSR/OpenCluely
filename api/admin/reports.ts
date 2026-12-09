import type { VercelRequest, VercelResponse } from '@vercel/node';
import { isAuthorizedAdmin } from '../../src/auth.js';
import { queryParam, sendJson } from '../../src/http.js';
import { deleteDiagnosticReport, hasPersistentStorage, listDiagnosticReports } from '../../src/storage.js';

export default async function handler(req: VercelRequest, res: VercelResponse): Promise<void> {
  const auth = isAuthorizedAdmin(req);
  if (!auth.ok) {
    sendJson(res, auth.status, { error: auth.error ?? 'Unauthorized' });
    return;
  }

  if (req.method === 'GET') {
    const reports = await listDiagnosticReports();
    sendJson(res, 200, {
      reports,
      persistentStorage: hasPersistentStorage(),
    });
    return;
  }

  if (req.method === 'DELETE') {
    const id = queryParam(req, 'id').trim();
    if (!id) {
      sendJson(res, 400, { error: 'Missing report id query parameter' });
      return;
    }
    const deleted = await deleteDiagnosticReport(id);
    if (!deleted) {
      sendJson(res, 404, { error: `Report ${id} not found` });
      return;
    }
    sendJson(res, 200, { ok: true, deletedId: id });
    return;
  }

  sendJson(res, 405, { error: 'Method not allowed' });
}
