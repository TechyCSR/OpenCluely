// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import type { CandidateProfile } from './types';

function mountSkillsProfileTab(initialProfile: CandidateProfile) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onSaveProfile = vi.fn();

  const instance = mount(SettingsDrawer, {
    target,
    props: {
      settings: structuredClone(defaultSettings),
      stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
      apiKeysConfigured: {},
      whisperModels: [],
      downloadProgress: null,
      profile: structuredClone(initialProfile),
      onSave: vi.fn(),
      onSaveKey: vi.fn(),
      onDownloadWhisper: vi.fn(),
      onSaveProfile,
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
    onSaveProfile,
    done() {
      unmount(instance);
      target.remove();
    },
  };
}

describe('Candidate profile Job Description in Settings', () => {
  it('renders and saves jobDescription alongside targetRole and resumeSummary', () => {
    const ui = mountSkillsProfileTab({
      targetRole: 'Backend Engineer',
      resumeSummary: 'Built distributed Rust queues',
      jobDescription: 'Design low-latency streaming pipelines',
    });

    const roleInput = ui.target.querySelector('input[aria-label="Target Role"]') as HTMLInputElement;
    const resumeInput = ui.target.querySelector(
      'textarea[aria-label="Resume Summary"]'
    ) as HTMLTextAreaElement;
    const jdInput = ui.target.querySelector(
      'textarea[aria-label="Job Description"]'
    ) as HTMLTextAreaElement;

    expect(roleInput.value).toBe('Backend Engineer');
    expect(resumeInput.value).toBe('Built distributed Rust queues');
    expect(jdInput.value).toBe('Design low-latency streaming pipelines');

    jdInput.value = 'Own Rust + Tauri desktop capture and low-latency audio routing';
    jdInput.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    const saveBtn = Array.from(ui.target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Save Local Profile')
    ) as HTMLButtonElement;
    saveBtn.click();
    flushSync();

    expect(ui.onSaveProfile).toHaveBeenCalledTimes(1);
    expect(ui.onSaveProfile).toHaveBeenCalledWith({
      targetRole: 'Backend Engineer',
      resumeSummary: 'Built distributed Rust queues',
      jobDescription: 'Own Rust + Tauri desktop capture and low-latency audio routing',
    });
    expect(ui.target.textContent).toContain('Saved profile locally');

    ui.done();
  });
});
