export type HudWindowLabel = 'pill' | 'answer' | 'snipper' | 'settings' | 'onboarding';

export type AudioSourceMode = 'mic' | 'loopback' | 'dual';

export type ResponseSpeedMode = 'instant' | 'balanced' | 'deep';

export type LlmProviderId =
  | 'gemini'
  | 'groq'
  | 'openrouter'
  | 'openai'
  | 'anthropic'
  | 'ollama'
  | 'custom';

export type SttEngineMode =
  | 'local_whisper'
  | 'groq_whisper'
  | 'deepgram'
  | 'azure_rest'
  | 'gemini_live';

export type WhisperModelId = 'base.en.q5_1' | 'small.q5_0' | 'large-v3-turbo-q5_0';

export interface StealthConfig {
  excludeFromCapture: boolean;
  nonActivating: boolean;
  opaqueMode: boolean;
  clickThrough: boolean;
  lockCursor: boolean;
  opacity: number;
}

export interface StealthStatus {
  captureExcluded: boolean;
  nonActivating: boolean;
  layeredStripped: boolean;
  summary: string;
}

export interface HudVisibilitySnapshot {
  hudVisible: boolean;
  answerOpen: boolean;
  settingsOpen: boolean;
  snipperOpen: boolean;
  onboardingOpen: boolean;
  focusUnlocked: boolean;
}

export interface PlatformInfo {
  os: string;
  stealth: StealthStatus;
}

export interface CodingLanguageMeta {
  id: string;
  label: string;
  shortLabel: string;
  shikiLang: string;
}

export interface SkillMeta {
  id: string;
  name: string;
  shortLabel: string;
  description: string;
  requiresCodeLanguage?: boolean;
}

export interface ProviderRoute {
  provider: LlmProviderId;
  model: string;
  baseUrl?: string;
  enabled: boolean;
}

/** Reply of one short test prompt sent through a route. */
export interface RouteTestReport {
  reply: string;
  elapsedMs: number;
}

export type AnswerSourceKind =
  | 'screen'
  | 'snip'
  | 'voice'
  | 'chat'
  | 'live_auto';

export interface AnswerEntry {
  id: string;
  prompt: string;
  source: AnswerSourceKind;
  skillId: string;
  provider?: string;
  model?: string;
  latencyMs?: number;
  ocrElapsedMs?: number;
  content: string;
  streaming: boolean;
  error?: string;
  createdAt: number;
}

export interface DialogueTurn {
  id: string;
  speaker: 'you' | 'interviewer' | string;
  text: string;
  timestampMs: number;
}

export interface ChatSession {
  id: string;
  title: string;
  createdAt: number;
  updatedAt: number;
  entries: AnswerEntry[];
}

export interface ChatStorePayload {
  sessions: ChatSession[];
  activeSessionId: string;
}

export interface GitHubRepoStats {
  stars: number;
  downloads: number;
  forks: number;
  repoUrl: string;
}

export interface TranscriptLine {
  id: string;
  speaker: 'you' | 'interviewer';
  text: string;
  timestamp: number;
  isFinal: boolean;
}

export interface StreamDelta {
  sessionId?: string;
  requestId: string;
  kind: 'start' | 'chunk' | 'done' | 'error';
  provider?: string;
  model?: string;
  text?: string;
  error?: string;
  latencyMs?: number;
}

export interface WhisperModelSpec {
  id: WhisperModelId;
  filename: string;
  url: string;
  approxMb: number;
  installed: boolean;
}

export interface ModelDownloadProgress {
  modelId: WhisperModelId;
  downloadedBytes: number;
  totalBytes?: number;
  percent: number;
  done: boolean;
  status: 'downloading' | 'paused' | 'cancelled' | 'error' | 'done';
  error?: string | null;
}

export interface LogEntry {
  id: number;
  timestampMs: number;
  level: string;
  source: string;
  message: string;
}

export interface AttachedDocument {
  id: string;
  label: string;
  fileName: string;
  content: string;
}

export interface ParsedDocument {
  fileName: string;
  extension: string;
  text: string;
  pageCount?: number | null;
  wordCount: number;
  truncated: boolean;
}

export interface CandidateProfile {
  resumeSummary: string;
  resumeFileName?: string;
  targetRole: string;
  jobDescription: string;
  extraDocs?: AttachedDocument[];
  distilledBrief?: string;
}

export interface CaptureRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface AnswerInitPayload {
  sessionId?: string;
  requestId: string;
  prompt: string;
  source: AnswerSourceKind;
  skillId: string;
  ocrElapsedMs?: number;
}

export interface TyperStatusPayload {
  state: 'idle' | 'countdown' | 'typing' | 'paused' | 'tap' | 'done' | 'cancelled';
  typedChars: number;
  totalChars: number;
  remainingSecs?: number | null;
}

export type AppUpdateStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'up_to_date'
  | 'downloading'
  | 'installing'
  | 'error';

export interface AppUpdateState {
  currentVersion: string;
  status: AppUpdateStatus;
  availableVersion?: string | null;
  releaseNotes?: string | null;
  pubDate?: string | null;
  downloadedBytes: number;
  totalBytes?: number | null;
  percent: number;
  error?: string | null;
  canCancel: boolean;
}

export interface AppSettings {
  codingLanguage: string;
  activeSkill: string;
  audioSourceMode: AudioSourceMode;
  sttEngine: SttEngineMode;
  whisperModel: WhisperModelId;
  /** Live API model for the Gemini Live voice engine. */
  geminiLiveModel: string;
  whisperLanguage: string;
  vadSilenceMs: number;
  liveCaptions: boolean;
  liveAutoAnswer: boolean;
  liveTeleprompterStyle: boolean;
  responseSpeed: ResponseSpeedMode;
  ocrPreferTextFastPath: boolean;
  liveWatchEnabled: boolean;
  liveWatchIntervalMs: number;
  stealth: StealthConfig;
  windowGapPx: number;
  routes: ProviderRoute[];
  typerWpm: number;
  typerTrimIndent: boolean;
  typerDelaySecs: number;
  typerTapEnabled: boolean;
  onboardingCompleted: boolean;
}
