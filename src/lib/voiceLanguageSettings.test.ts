// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';

function mountVoiceTab() {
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

  const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
    b.textContent?.includes('Audio & Whisper')
  ) as HTMLButtonElement;
  voiceTab.click();
  flushSync();

  return {
    target,
    onSave,
    done() {
      unmount(instance);
      target.remove();
    },
  };
}

describe('Speech Language setting in Audio & Whisper', () => {
  it('lists supported languages and saves selected whisperLanguage', () => {
    const ui = mountVoiceTab();

    expect(ui.target.textContent).toContain('Speech Language');

    const langTrigger = Array.from(ui.target.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'English'
    ) as HTMLButtonElement;
    expect(langTrigger).toBeTruthy();

    langTrigger.click();
    flushSync();

    const options = Array.from(ui.target.querySelectorAll('[role="option"]')).map((el) =>
      el.textContent?.trim()
    );
    expect(options).toEqual(['English', 'Auto-Detect', 'Hindi', 'Spanish', 'French', 'German']);

    const autoOpt = Array.from(ui.target.querySelectorAll('[role="option"]')).find((el) =>
      el.textContent?.includes('Auto-Detect')
    ) as HTMLButtonElement;
    autoOpt.click();
    flushSync();

    expect(ui.onSave).toHaveBeenCalledTimes(1);
    expect(ui.onSave.mock.calls[0][0].whisperLanguage).toBe('auto');

    const updatedTrigger = Array.from(ui.target.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Auto-Detect'
    ) as HTMLButtonElement;
    updatedTrigger.click();
    flushSync();

    const hindiOpt = Array.from(ui.target.querySelectorAll('[role="option"]')).find((el) =>
      el.textContent?.includes('Hindi')
    ) as HTMLButtonElement;
    hindiOpt.click();
    flushSync();

    expect(ui.onSave).toHaveBeenCalledTimes(2);
    expect(ui.onSave.mock.calls[1][0].whisperLanguage).toBe('hi');

    const infoButtons = Array.from(
      ui.target.querySelectorAll('button[title="What does this do?"]')
    ) as HTMLButtonElement[];
    infoButtons[2]?.click();
    flushSync();
    expect(ui.target.textContent).toContain('base.en.q5_1');

    ui.done();
  });
});
