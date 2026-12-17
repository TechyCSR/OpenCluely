import type { AppSettings, LlmProviderId, WhisperModelSpec } from './types';

/** The default Custom route URL (`CUSTOM_PLACEHOLDER_BASE_URL` in providers.rs): not a real endpoint. */
export const CUSTOM_PLACEHOLDER_BASE_URL = 'https://api.example.com/v1';

export interface FeatureReadiness {
  ready: boolean;
  shortReason: string;
  message: string;
  needsSettings: boolean;
}

const PROVIDER_LABELS: Record<LlmProviderId, string> = {
  gemini: 'Gemini',
  groq: 'Groq',
  openrouter: 'OpenRouter',
  openai: 'OpenAI',
  anthropic: 'Anthropic',
  ollama: 'Ollama',
  custom: 'Custom',
};

const READY_STATUS: FeatureReadiness = {
  ready: true,
  shortReason: '',
  message: '',
  needsSettings: false,
};

/** Checks whether the active speech-to-text engine has its local model or API key ready. */
export function checkVoiceReadiness(
  settings: AppSettings,
  apiKeysConfigured: Record<string, boolean>,
  whisperModels: WhisperModelSpec[]
): FeatureReadiness {
  switch (settings.sttEngine) {
    case 'local_whisper': {
      if (whisperModels.length > 0) {
        const spec = whisperModels.find((m) => m.id === settings.whisperModel);
        if (!spec?.installed) {
          return {
            ready: false,
            shortReason: 'Voice model not downloaded',
            message: `Voice model (${settings.whisperModel}) not downloaded. Open Settings -> Audio & Whisper to download it.`,
            needsSettings: true,
          };
        }
      }
      return READY_STATUS;
    }
    case 'groq_whisper':
      if (!apiKeysConfigured.groq) {
        return {
          ready: false,
          shortReason: 'Groq API key not set',
          message: 'Groq API key not set for Voice. Add it in Settings -> AI Models or switch to Offline Voice.',
          needsSettings: true,
        };
      }
      return READY_STATUS;
    case 'deepgram':
      if (!apiKeysConfigured.deepgram) {
        return {
          ready: false,
          shortReason: 'Deepgram API key not set',
          message: 'Deepgram API key not set. Add it in Settings -> Audio & Whisper.',
          needsSettings: true,
        };
      }
      return READY_STATUS;
    case 'azure_rest':
      if (!apiKeysConfigured.azure_speech) {
        return {
          ready: false,
          shortReason: 'Azure Speech key not set',
          message: 'Azure Speech key not set. Add it in Settings -> Audio & Whisper.',
          needsSettings: true,
        };
      }
      if (!apiKeysConfigured.azure_region) {
        return {
          ready: false,
          shortReason: 'Azure Region not set',
          message: 'Azure Speech region not set (e.g. eastus). Add it in Settings -> Audio & Whisper.',
          needsSettings: true,
        };
      }
      return READY_STATUS;
    case 'gemini_live':
      if (!apiKeysConfigured.gemini) {
        return {
          ready: false,
          shortReason: 'Gemini API key not set',
          message:
            'Gemini Live uses your Gemini API key. Add it in Settings -> AI Models or switch to Offline Voice.',
          needsSettings: true,
        };
      }
      return READY_STATUS;
  }
}

const AI_KEY_PROVIDERS: LlmProviderId[] = [
  'gemini',
  'groq',
  'openrouter',
  'openai',
  'anthropic',
];

/** Checks whether ANY AI provider key is configured or Ollama/custom endpoint is active. */
export function checkAiReadiness(
  settings: AppSettings,
  apiKeysConfigured: Record<string, boolean>
): FeatureReadiness {
  if (AI_KEY_PROVIDERS.some((p) => Boolean(apiKeysConfigured[p]))) {
    return READY_STATUS;
  }

  const enabled = settings.routes.filter((r) => r.enabled);
  const candidates = enabled.length > 0 ? enabled : settings.routes;
  if (candidates.length === 0) {
    return {
      ready: false,
      shortReason: 'No AI provider enabled',
      message: 'No AI provider enabled. Set one in Settings -> AI Models.',
      needsSettings: true,
    };
  }

  const hasLocalRoute = enabled.some((route) => {
    if (route.provider === 'ollama') return true;
    if (route.provider === 'custom') {
      const base = route.baseUrl?.trim() ?? '';
      return base.length > 0 && base !== CUSTOM_PLACEHOLDER_BASE_URL;
    }
    return false;
  });

  if (hasLocalRoute) return READY_STATUS;

  const primary = PROVIDER_LABELS[candidates[0].provider] ?? candidates[0].provider;
  return {
    ready: false,
    shortReason: `${primary} API key not set`,
    message: `AI API key not set (${primary}). Open Settings -> AI Models to add a key or enable Ollama.`,
    needsSettings: true,
  };
}

/** Returns true when an error message refers to missing Settings credentials or models. */
export function errorNeedsSettingsAction(err: string): boolean {
  const lower = err.toLowerCase();
  return (
    lower.includes('settings') ||
    lower.includes('api key') ||
    lower.includes('not downloaded') ||
    lower.includes('not set') ||
    lower.includes('all ai routes failed') ||
    lower.includes('401') ||
    lower.includes('403')
  );
}
