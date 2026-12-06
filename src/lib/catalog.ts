import type { CodingLanguageMeta, LlmProviderId, SkillMeta } from './types';

export const CODING_LANGUAGES: readonly CodingLanguageMeta[] = [
  { id: 'cpp', label: 'C++', shortLabel: 'C++', shikiLang: 'cpp' },
  { id: 'python', label: 'Python', shortLabel: 'Py', shikiLang: 'python' },
  { id: 'java', label: 'Java', shortLabel: 'Java', shikiLang: 'java' },
  { id: 'javascript', label: 'JavaScript', shortLabel: 'JS', shikiLang: 'javascript' },
  { id: 'typescript', label: 'TypeScript', shortLabel: 'TS', shikiLang: 'typescript' },
  { id: 'c', label: 'C', shortLabel: 'C', shikiLang: 'c' },
  { id: 'go', label: 'Go', shortLabel: 'Go', shikiLang: 'go' },
  { id: 'rust', label: 'Rust', shortLabel: 'Rust', shikiLang: 'rust' },
  { id: 'csharp', label: 'C#', shortLabel: 'C#', shikiLang: 'csharp' },
  { id: 'kotlin', label: 'Kotlin', shortLabel: 'Kt', shikiLang: 'kotlin' },
  { id: 'swift', label: 'Swift', shortLabel: 'Swift', shikiLang: 'swift' },
  { id: 'php', label: 'PHP', shortLabel: 'PHP', shikiLang: 'php' },
  { id: 'ruby', label: 'Ruby', shortLabel: 'Rb', shikiLang: 'ruby' },
  { id: 'bash', label: 'Bash', shortLabel: 'Sh', shikiLang: 'bash' },
];

export const BUILTIN_SKILLS: readonly SkillMeta[] = [
  {
    id: 'dsa',
    name: 'DSA & Coding',
    shortLabel: 'DSA',
    description: 'Optimal algorithms, clean code, and Big-O complexity.',
    requiresCodeLanguage: true,
  },
  {
    id: 'system_design',
    name: 'System Design',
    shortLabel: 'Sys',
    description: 'Scalable architecture, bottlenecks, storage, and trade-offs.',
  },
  {
    id: 'sql',
    name: 'SQL & Data',
    shortLabel: 'SQL',
    description: 'Production queries, window functions, and schema indexing.',
  },
  {
    id: 'mcq',
    name: 'Quiz / MCQ',
    shortLabel: 'MCQ',
    description: 'Fastest accurate option selection with brief verification.',
    requiresCodeLanguage: false,
  },
  {
    id: 'behavioral',
    name: 'Behavioral (STAR)',
    shortLabel: 'STAR',
    description: 'Concise Situation-Task-Action-Result answers grounded in resume/JD.',
    requiresCodeLanguage: false,
  },
  {
    id: 'webdev',
    name: 'Web Dev & Debug',
    shortLabel: 'Web',
    description: 'Frontend/backend bugs, APIs, React/Svelte, CSS, and SQL fixes.',
    requiresCodeLanguage: true,
  },
  {
    id: 'general',
    name: 'General & Meeting',
    shortLabel: 'Gen',
    description: 'Direct answers, dictation help, and open-ended technical Q&A.',
  },
  {
    id: 'custom',
    name: 'Custom Prompt',
    shortLabel: 'Custom',
    description: 'User-authored system instruction profile.',
  },
];

export interface ProviderPresetMeta {
  id: LlmProviderId;
  name: string;
  defaultModel: string;
  requiresKey: boolean;
  defaultBaseUrl?: string;
  hint: string;
}

export const PROVIDER_PRESETS: readonly ProviderPresetMeta[] = [
  {
    id: 'gemini',
    name: 'Google Gemini',
    defaultModel: 'gemini-2.5-flash',
    requiresKey: true,
    hint: 'Fast multimodal default via Google AI Studio key.',
  },
  {
    id: 'groq',
    name: 'Groq',
    defaultModel: 'llama-3.3-70b-versatile',
    requiresKey: true,
    hint: 'Sub-300ms token generation & fast Whisper fallback.',
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    defaultModel: 'openrouter/auto',
    requiresKey: true,
    hint: 'Access free and frontier models behind one BYOK key.',
  },
  {
    id: 'openai',
    name: 'OpenAI',
    defaultModel: 'gpt-4.1-mini',
    requiresKey: true,
    hint: 'Vision & reasoning fallback via OpenAI key.',
  },
  {
    id: 'anthropic',
    name: 'Anthropic Claude',
    defaultModel: 'claude-sonnet-4-20250514',
    requiresKey: true,
    hint: 'Deep coding and system design reasoning.',
  },
  {
    id: 'ollama',
    name: 'Ollama (Local)',
    defaultModel: 'qwen2.5-coder:7b',
    requiresKey: false,
    defaultBaseUrl: 'http://127.0.0.1:11434',
    hint: '100% offline local inference with zero API keys.',
  },
  {
    id: 'custom',
    name: 'OpenAI-Compatible',
    defaultModel: 'llama-3.3-70b-instruct',
    requiresKey: false,
    defaultBaseUrl: 'http://127.0.0.1:1234/v1',
    hint: 'Meta, DeepSeek, LM Studio, or vLLM compatible endpoint.',
  },
];

export interface ShortcutMeta {
  keys: string;
  action: string;
}

export const GLOBAL_SHORTCUTS: readonly ShortcutMeta[] = [
  { keys: 'Ctrl+Shift+S', action: 'Snap full screen & solve' },
  { keys: 'Ctrl+Shift+A', action: 'Snip screen area & solve' },
  { keys: 'Ctrl+Shift+V', action: 'Hide / show OpenCluely' },
  { keys: 'Alt+A', action: 'Click through overlay toggle' },
  { keys: 'Alt+R', action: 'Start / stop voice listening' },
  { keys: 'Ctrl+Shift+C', action: 'Open Answer & Chat box' },
  { keys: 'Ctrl+,', action: 'Open / close Settings' },
  { keys: 'Ctrl+Shift+Q', action: 'Hide everything & clear the active chat' },
  { keys: 'Esc', action: 'Stop auto-typing or cancel snip' },
];

export function findSkill(skillId: string): SkillMeta {
  return BUILTIN_SKILLS.find((s) => s.id === skillId) ?? BUILTIN_SKILLS[0];
}

export function findLanguage(languageId: string): CodingLanguageMeta {
  return CODING_LANGUAGES.find((l) => l.id === languageId) ?? CODING_LANGUAGES[0];
}

/** whisper.cpp server defaults: `whisper-server` listens on 127.0.0.1:8080 at /inference. */
export const DEFAULT_LOCAL_STT_URL = 'http://127.0.0.1:8080/inference';
/** Transcription model of the Gemini Live API; it gives the text that captions need. */
export const DEFAULT_GEMINI_LIVE_MODEL = 'gemini-3.5-transcribe-live';

/** Suggestions for the speech language field. Any Whisper language code also works. */
export const SPEECH_LANGUAGES: readonly { code: string; label: string }[] = [
  { code: 'auto', label: 'Detect the language' },
  { code: 'en', label: 'English' },
  { code: 'hi', label: 'Hindi' },
  { code: 'ta', label: 'Tamil' },
  { code: 'te', label: 'Telugu' },
  { code: 'kn', label: 'Kannada' },
  { code: 'ml', label: 'Malayalam' },
  { code: 'mr', label: 'Marathi' },
  { code: 'bn', label: 'Bengali' },
  { code: 'gu', label: 'Gujarati' },
  { code: 'pa', label: 'Punjabi' },
  { code: 'ur', label: 'Urdu' },
  { code: 'es', label: 'Spanish' },
  { code: 'fr', label: 'French' },
  { code: 'de', label: 'German' },
  { code: 'pt', label: 'Portuguese' },
  { code: 'it', label: 'Italian' },
  { code: 'ru', label: 'Russian' },
  { code: 'ja', label: 'Japanese' },
  { code: 'ko', label: 'Korean' },
  { code: 'zh', label: 'Chinese' },
  { code: 'ar', label: 'Arabic' },
];
