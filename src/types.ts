export interface RolloutPolicy {
  paused: boolean;
  blockedVersions: string[];
  pinnedTag: string | null;
  reason: string | null;
  updatedAt: string;
}

export interface UpdaterPlatformAsset {
  signature: string;
  url: string;
}

export interface UpdaterManifest {
  version: string;
  notes?: string;
  pub_date?: string;
  platforms: Record<string, UpdaterPlatformAsset>;
}

export interface DiagnosticLogEntry {
  timestampMs?: number;
  level: string;
  source: string;
  message: string;
}

export interface DiagnosticReportInput {
  appVersion: string;
  os: string;
  osVersion?: string;
  summary?: string;
  logs: DiagnosticLogEntry[];
}

export interface StoredDiagnosticReport extends DiagnosticReportInput {
  reportId: string;
  createdAt: string;
}
