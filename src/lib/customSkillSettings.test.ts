// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';

function mountSkillsCustomTab(
  initialMarkdown: string,
  saveImpl: (skillId: string, markdown: string) => Promise<string> = async () =>
    'C:/AppData/OpenCluely/skills/custom.md'
) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onLoadSkillPrompt = vi.fn(async () => initialMarkdown);
  const onSaveSkillPrompt = vi.fn(saveImpl);

  const instance = mount(SettingsDrawer, {
    target,
    props: {
      settings: structuredClone(defaultSettings),
      stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
      apiKeysConfigured: {},
      whisperModels: [],
      downloadProgress: null,
      profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
      onSave: vi.fn(),
      onSaveKey: vi.fn(),
      onDownloadWhisper: vi.fn(),
      onSaveProfile: vi.fn(),
      onLoadSkillPrompt,
      onSaveSkillPrompt,
      onClose: vi.fn(),
      onQuit: vi.fn(),
    },
  });
  flushSync();

  const skillsTab = Array.from(target.querySelectorAll('button')).find((b) =>
    b.textContent?.includes('Skills & Profile')
  ) as HTMLButtonElement;
  skillsTab.click();
  flushSync();

  return {
    target,
    onLoadSkillPrompt,
    onSaveSkillPrompt,
    done() {
      unmount(instance);
      target.remove();
    },
  };
}

describe('Custom Skill Prompt editor in SettingsDrawer', () => {
  it('loads custom prompt, saves edits, and clears back to default', async () => {
    const ui = mountSkillsCustomTab('Lead with time complexity first.');

    const textarea = ui.target.querySelector(
      'textarea[aria-label="Custom Skill Prompt"]'
    ) as HTMLTextAreaElement;

    await vi.waitFor(() => {
      expect(ui.onLoadSkillPrompt).toHaveBeenCalledWith('custom');
      expect(textarea.value).toBe('Lead with time complexity first.');
    });

    textarea.value = 'Use Go idioms and benchmark every hotspot.';
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    const saveBtn = Array.from(ui.target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Save Custom Prompt')
    ) as HTMLButtonElement;
    saveBtn.click();

    await vi.waitFor(() => {
      expect(ui.onSaveSkillPrompt).toHaveBeenCalledWith(
        'custom',
        'Use Go idioms and benchmark every hotspot.'
      );
      expect(
        ui.target.querySelector('[data-testid="custom-skill-status"]')?.textContent?.trim()
      ).toBe('Saved to skills/custom.md');
    });

    const clearBtn = Array.from(ui.target.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Clear'
    ) as HTMLButtonElement;
    clearBtn.click();

    await vi.waitFor(() => {
      expect(textarea.value).toBe('');
      expect(ui.onSaveSkillPrompt).toHaveBeenLastCalledWith('custom', '');
      expect(
        ui.target.querySelector('[data-testid="custom-skill-status"]')?.textContent?.trim()
      ).toContain('Cleared custom prompt');
    });

    ui.done();
  });
});
