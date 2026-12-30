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

  it('attaches resume documents, manages up to 2 extra docs, and distills brief via AI', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onSaveProfile = vi.fn();
    const onParseDocumentFile = vi.fn(async (file: File) => ({
      fileName: file.name,
      extension: 'pdf',
      text: `Parsed content from ${file.name}`,
      pageCount: 2,
      wordCount: 4,
      truncated: false,
    }));
    const onDistillProfile = vi.fn(async () => '- Role: Staff Systems Engineer\n- Key metric: 99.99% uptime');

    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        apiKeysConfigured: {},
        whisperModels: [],
        downloadProgress: null,
        profile: { targetRole: 'Staff Engineer', resumeSummary: '', jobDescription: '' },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile,
        onParseDocumentFile,
        onDistillProfile,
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

    const fileInput = target.querySelector('input[type="file"][accept*=".pdf"]') as HTMLInputElement;
    const fakePdf = new File(['%PDF-1.4'], 'cv_v2.pdf', { type: 'application/pdf' });
    Object.defineProperty(fileInput, 'files', { value: [fakePdf], configurable: true });
    fileInput.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => {
      expect(onSaveProfile).toHaveBeenCalledTimes(1);
    });
    flushSync();

    expect(onParseDocumentFile).toHaveBeenCalledTimes(1);
    expect(onSaveProfile.mock.lastCall?.[0]).toMatchObject({
      resumeFileName: 'cv_v2.pdf',
      resumeSummary: 'Parsed content from cv_v2.pdf',
    });

    const addDocBtn = () =>
      Array.from(target.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('+ Add Document')
      );
    addDocBtn()!.click();
    flushSync();
    addDocBtn()!.click();
    flushSync();
    // Third slot cannot be added once 2 extra docs are present.
    expect(addDocBtn()).toBeUndefined();
    expect(target.querySelector('textarea[aria-label="Additional Document 1"]')).not.toBeNull();
    expect(target.querySelector('textarea[aria-label="Additional Document 2"]')).not.toBeNull();

    const distillBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Distill Context with AI')
    ) as HTMLButtonElement;
    distillBtn.click();
    await vi.waitFor(() => {
      expect(onSaveProfile).toHaveBeenCalledTimes(2);
    });
    flushSync();

    expect(onDistillProfile).toHaveBeenCalledTimes(1);
    expect(onSaveProfile.mock.lastCall?.[0].distilledBrief).toContain('99.99% uptime');

    unmount(instance);
    target.remove();
  });
});
