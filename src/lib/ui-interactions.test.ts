// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import CommandPill from '../windows/CommandPill.svelte';
import Onboarding from '../windows/Onboarding.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';

describe('DropdownMenu & CommandPill interactive flow', () => {
  it('can reopen dropdowns and pick options after auto-collapse signal', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSelectSkill = vi.fn();
    const onPopoverStateChange = vi.fn();
    const instance = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        listening: false,
        answerOpen: false,
        collapsePopoversTick: 1,
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onSelectSkill,
        onSelectLanguage: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onHideAll: vi.fn(),
        onPopoverStateChange,
      },
    });
    flushSync();

    const getSkillTrigger = () =>
      Array.from(target.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('DSA')
      ) as HTMLButtonElement;

    // 1. Open skill dropdown and pick an option even when collapsePopoversTick > 0!
    getSkillTrigger().click();
    flushSync();
    expect(target.querySelector('[role="listbox"]')).not.toBeNull();

    const sysDesignOpt = Array.from(target.querySelectorAll('[role="option"]')).find((b) =>
      b.textContent?.includes('System Design')
    ) as HTMLButtonElement;
    sysDesignOpt.click();
    flushSync();
    expect(onSelectSkill).toHaveBeenCalledWith('system_design');
    expect(target.querySelector('[role="listbox"]')).toBeNull();

    // 2. Reopening dropdown immediately afterwards MUST keep it open!
    getSkillTrigger().click();
    flushSync();
    expect(target.querySelector('[role="listbox"]')).not.toBeNull();

    unmount(instance);
    target.remove();
  });
});

describe('SettingsDrawer tabs & API key UI', () => {
  it('switches across all settings tabs and saves API keys', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSaveKey = vi.fn();
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        whisperModels: [],
        downloadProgress: null,
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        onSave: vi.fn(),
        onSaveKey,
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const findTab = (label: string) =>
      Array.from(target.querySelectorAll('button')).find((b) =>
        b.textContent?.includes(label)
      ) as HTMLButtonElement;

    findTab('Audio & Whisper').click();
    flushSync();
    expect(target.textContent).toContain('Speech Engine');

    findTab('Skills & Profile').click();
    flushSync();
    expect(target.textContent).toContain('Local Candidate Profile');

    findTab('Stealth & Keys').click();
    flushSync();
    expect(target.textContent).toContain('Global Shortcuts');

    findTab('AI Models').click();
    flushSync();
    expect(target.textContent).toContain('Google Gemini');
    expect(target.textContent).toContain('OpenAI');
    expect(target.textContent).toContain('Anthropic Claude');

    const geminiInput = target.querySelector('input[type="password"]') as HTMLInputElement;
    geminiInput.value = 'test-gemini-key';
    geminiInput.dispatchEvent(new Event('input', { bubbles: true }));
    const saveBtn = Array.from(target.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save'
    ) as HTMLButtonElement;
    saveBtn.click();
    flushSync();
    expect(onSaveKey).toHaveBeenCalledWith('gemini', 'test-gemini-key');

    unmount(instance);
    target.remove();
  });
});

describe('Onboarding Step 2 API key setup', () => {
  it('allows selecting provider and saving API key directly in onboarding', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSaveKey = vi.fn();
    const instance = mount(Onboarding, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        onSaveKey,
        onFinish: vi.fn(),
      },
    });
    flushSync();

    const continueBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Continue')
    ) as HTMLButtonElement;
    continueBtn.click();
    flushSync();

    expect(target.textContent).toContain('gemini API Key');
    const keyInput = target.querySelector('input[type="password"]') as HTMLInputElement;
    keyInput.value = 'AIza-demo-test-key';
    keyInput.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    const saveKeyBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Save Key')
    ) as HTMLButtonElement;
    saveKeyBtn.click();
    flushSync();

    expect(onSaveKey).toHaveBeenCalledWith('gemini', 'AIza-demo-test-key');

    unmount(instance);
    target.remove();
  });
});
