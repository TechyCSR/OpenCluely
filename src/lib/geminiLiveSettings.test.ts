// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import type { AppSettings } from './types';

describe('Gemini Live in Settings -> Audio & Whisper', () => {
  it('picks the engine, shows the Gemini key state, and saves the model', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onSave = vi.fn();
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        apiKeysConfigured: {},
        whisperModels: [],
        downloadProgress: null,
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        onSave,
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();
    const click = (label: string) => {
      const button = Array.from(target.querySelectorAll('button')).find((b) =>
        b.textContent?.includes(label)
      );
      expect(button, label).toBeDefined();
      button!.click();
      flushSync();
    };
    const lastSaved = () => onSave.mock.lastCall?.[0] as AppSettings;

    click('Audio & Whisper');
    click('Offline Voice (No API Key)');
    click('Gemini Live (Real-Time)');
    expect(lastSaved().sttEngine).toBe('gemini_live');
    expect(target.textContent).toContain('Gemini Key Needed (AI Models tab)');

    const model = target.querySelector('input[aria-label="Gemini Live Model"]') as HTMLInputElement;
    model.value = ' gemini-live-next ';
    model.dispatchEvent(new Event('change', { bubbles: true }));
    expect(lastSaved().geminiLiveModel).toBe('gemini-live-next');

    unmount(instance);
    target.remove();
  });
});
