import { describe, expect, it } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import {
  checkAiReadiness,
  checkVoiceReadiness,
  errorNeedsSettingsAction,
  isHttpLink,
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
      custom: false,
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

  it('checks an added whisper.cpp model by its custom id', () => {
    const s = structuredClone(defaultSettings);
    s.whisperModel = 'custom:ggml-medium.en.bin';
    const added: WhisperModelSpec = {
      id: 'custom:ggml-medium.en.bin',
      filename: 'ggml-medium.en.bin',
      url: '',
      approxMb: 1534,
      installed: true,
      custom: true,
    };
    expect(checkVoiceReadiness(s, {}, [...makeModels(false), added]).ready).toBe(true);
    const missing = checkVoiceReadiness(s, {}, makeModels(true));
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toBe('Added voice model missing');
    expect(missing.message).toContain('ggml-medium.en.bin');
  });

  it('needs a full http link for the local STT server, and no key', () => {
    const s = structuredClone(defaultSettings);
    s.sttEngine = 'local_server';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(true);
    s.localSttUrl = '127.0.0.1:8080/inference';
    const missing = checkVoiceReadiness(s, {}, []);
    expect(missing.ready).toBe(false);
    expect(missing.needsSettings).toBe(true);
    s.localSttUrl = ' http://192.168.1.20:8000/v1/audio/transcriptions ';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(true);
    expect(isHttpLink('ftp://127.0.0.1/x')).toBe(false);
    expect(isHttpLink('')).toBe(false);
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
