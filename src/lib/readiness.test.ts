import { describe, expect, it } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import {
  checkAiReadiness,
  checkVoiceReadiness,
  errorNeedsSettingsAction,
} from './readiness';
import type { WhisperModelSpec } from './types';

function makeModels(installed: boolean): WhisperModelSpec[] {
  return [
    {
      id: 'small.q5_0',
      filename: 'ggml-small-q5_0.bin',
      url: 'https://example.com/small.bin',
      approxMb: 190,
      installed,
    },
  ];
}

describe('feature readiness checks', () => {
  it('flags missing local whisper model and clears once installed', () => {
    const s = structuredClone(defaultSettings);
    const missing = checkVoiceReadiness(s, {}, makeModels(false));
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toContain('not downloaded');
    expect(missing.message).toContain('small.q5_0');

    const ready = checkVoiceReadiness(s, {}, makeModels(true));
    expect(ready.ready).toBe(true);
  });

  it('flags missing cloud voice STT API keys', () => {
    const s = structuredClone(defaultSettings);
    s.sttEngine = 'groq_whisper';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { groq: true }, []).ready).toBe(true);

    s.sttEngine = 'deepgram';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { deepgram: true }, []).ready).toBe(true);

    s.sttEngine = 'azure_rest';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { azure_speech: true }, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { azure_speech: true, azure_region: true }, []).ready).toBe(true);

    s.sttEngine = 'gemini_live';
    const missing = checkVoiceReadiness(s, {}, []);
    expect(missing.ready).toBe(false);
    expect(missing.message).toContain('Settings -> AI Models');
    expect(checkVoiceReadiness(s, { gemini: true }, []).ready).toBe(true);
  });

  it('requires API key for default Gemini unless Ollama or custom route is configured', () => {
    const s = structuredClone(defaultSettings);
    const missing = checkAiReadiness(s, {});
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toBe('Gemini API key not set');

    expect(checkAiReadiness(s, { gemini: true }).ready).toBe(true);

    const ollamaSettings = structuredClone(defaultSettings);
    ollamaSettings.routes = ollamaSettings.routes.map((r) => ({
      ...r,
      enabled: r.provider === 'ollama',
    }));
    expect(checkAiReadiness(ollamaSettings, {}).ready).toBe(true);

    const claudeCliSettings = structuredClone(defaultSettings);
    claudeCliSettings.routes = claudeCliSettings.routes.map((r) => ({
      ...r,
      enabled: r.provider === 'claude_cli',
    }));
    expect(checkAiReadiness(claudeCliSettings, {}).ready).toBe(true);

    // Setting ANY LLM key (e.g. Gemini) never blocks AI features even if another route was toggled active.
    const groqSelected = structuredClone(defaultSettings);
    groqSelected.routes = groqSelected.routes.map((r) => ({
      ...r,
      enabled: r.provider === 'groq',
    }));
    expect(checkAiReadiness(groqSelected, { gemini: true }).ready).toBe(true);

    // Voice-only Deepgram STT key alone must not count as an LLM key.
    expect(checkAiReadiness(s, { deepgram: true }).ready).toBe(false);

    // Custom key with disabled Custom or placeholder baseUrl must not mark AI ready.
    expect(checkAiReadiness(s, { custom: true }).ready).toBe(false);
  });

  it('identifies errors that should offer Set in Settings action', () => {
    expect(errorNeedsSettingsAction('Voice model (small.q5_0) not downloaded.')).toBe(true);
    expect(errorNeedsSettingsAction('Groq API key not set')).toBe(true);
    expect(errorNeedsSettingsAction('Copied snippet instead')).toBe(false);
  });
});
