// @vitest-environment jsdom
import { flushSync, mount, tick, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import type { AppSettings, GeminiLiveModelInfo } from './types';

const LIVE_MODELS: GeminiLiveModelInfo[] = [
  { id: 'gemini-3.5-transcribe-live', displayName: 'Gemini 3.5 Transcribe Live', captions: true },
  { id: 'gemini-3.8-live', displayName: 'Gemini 3.8 Live', captions: false },
  { id: 'gemini-3.1-flash-live-preview', displayName: 'Gemini 3.1 Flash Live Preview', captions: false },
];

function geminiLiveSettings(model = 'gemini-3.8-live'): AppSettings {
  return { ...structuredClone(defaultSettings), sttEngine: 'gemini_live', geminiLiveModel: model };
}

function mountDrawer(
  settings: AppSettings,
  apiKeysConfigured: Record<string, boolean>,
  list: () => Promise<GeminiLiveModelInfo[]>
) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onSave = vi.fn();
  const onListGeminiLiveModels = vi.fn(list);
  const instance = mount(SettingsDrawer, {
    target,
    props: {
      settings,
      stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
      apiKeysConfigured,
      whisperModels: [],
      downloadProgress: null,
      profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
      onSave,
      onSaveKey: vi.fn(),
      onDownloadWhisper: vi.fn(),
      onListGeminiLiveModels,
      onSaveProfile: vi.fn(),
      onClose: vi.fn(),
      onQuit: vi.fn(),
    },
  });
  flushSync();
  const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
    b.textContent?.includes('Audio & Whisper')
  ) as HTMLButtonElement;
  voiceTab.click();
  flushSync();
  const text = (testId: string) =>
    target.querySelector(`[data-testid="${testId}"]`)?.textContent?.trim() ?? '';
  const trigger = () => {
    const label = Array.from(target.querySelectorAll('span')).find(
      (s) => s.textContent?.trim() === 'Gemini Live Model'
    ) as HTMLElement;
    return label.parentElement?.querySelector('button') as HTMLButtonElement;
  };
  const done = () => {
    unmount(instance);
    target.remove();
  };
  return { target, onSave, onListGeminiLiveModels, text, trigger, done };
}

describe('Gemini Live model dropdown', () => {
  it('loads the list by itself, warns about a voice-chat model, and saves only a caption model', async () => {
    const ui = mountDrawer(geminiLiveSettings(), { gemini: true }, async () => LIVE_MODELS);
    await vi.waitFor(() => expect(ui.text('live-models-status')).toContain('Google lists 3 Live models'));
    expect(ui.onListGeminiLiveModels).toHaveBeenCalledTimes(1);
    expect(ui.text('live-models-status')).toContain('Models that give captions: 1');
    expect(ui.trigger().textContent?.trim()).toBe('Gemini 3.8 Live');
    expect(ui.text('live-model-warning')).toContain('gives no captions');

    ui.trigger().click();
    flushSync();
    const options = Array.from(ui.target.querySelectorAll<HTMLButtonElement>('[role="option"]'));
    expect(options.map((o) => o.textContent?.includes('live'))).toEqual([true, true, true]);
    expect(options.map((o) => o.disabled)).toEqual([false, true, true]);
    expect(options[0].textContent).toContain('gives captions');
    expect(options[1].textContent).toContain('no captions');

    options[2].click();
    flushSync();
    expect(ui.onSave).not.toHaveBeenCalled();

    options[0].click();
    flushSync();
    expect(ui.onSave).toHaveBeenCalledTimes(1);
    expect(ui.onSave.mock.calls[0][0].geminiLiveModel).toBe('gemini-3.5-transcribe-live');
    expect(ui.trigger().textContent?.trim()).toBe('Gemini 3.5 Transcribe Live');
    expect(ui.text('live-model-warning')).toBe('');
    ui.done();
  });

  it('does not ask Google without a Gemini key', async () => {
    const ui = mountDrawer(geminiLiveSettings(), {}, async () => LIVE_MODELS);
    await tick();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(ui.onListGeminiLiveModels).not.toHaveBeenCalled();
    // Without the list, the default and the saved model are still choices.
    ui.trigger().click();
    flushSync();
    const options = Array.from(ui.target.querySelectorAll<HTMLButtonElement>('[role="option"]'));
    expect(options.map((o) => o.textContent?.includes('gemini-3.5-transcribe-live'))).toContain(true);
    ui.done();
  });

  it('shows why the list failed and does not ask again by itself', async () => {
    const ui = mountDrawer(geminiLiveSettings('gemini-3.5-transcribe-live'), { gemini: true }, async () => {
      throw 'Google refused the model list (HTTP 400): API key not valid.';
    });
    await vi.waitFor(() => expect(ui.text('live-models-status')).toContain('API key not valid'));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(ui.onListGeminiLiveModels).toHaveBeenCalledTimes(1);
    expect(ui.text('live-model-warning')).toBe('');
    ui.done();
  });
});
