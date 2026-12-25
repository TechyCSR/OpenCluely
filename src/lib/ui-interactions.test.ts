// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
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

  it('includes Pseudo Code in the language dropdown and selects pseudocode', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSelectLanguage = vi.fn();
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
        collapsePopoversTick: 0,
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onSelectSkill: vi.fn(),
        onSelectLanguage,
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onHideAll: vi.fn(),
        onPopoverStateChange: vi.fn(),
      },
    });
    flushSync();

    const langTrigger = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('C++')
    ) as HTMLButtonElement;
    langTrigger.click();
    flushSync();

    const pseudoOpt = Array.from(target.querySelectorAll('[role="option"]')).find((b) =>
      b.textContent?.includes('Pseudo Code')
    ) as HTMLButtonElement;
    expect(pseudoOpt).toBeTruthy();
    pseudoOpt.click();
    flushSync();

    expect(onSelectLanguage).toHaveBeenCalledWith('pseudocode');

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
    expect(target.textContent).toContain('Voice Recognition Engine');

    findTab('Skills & Profile').click();
    flushSync();
    expect(target.textContent).toContain('Your Resume & Role Context');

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
    const onOpenUrl = vi.fn();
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
        githubStats: {
          stars: 1229,
          downloads: 10626,
          forks: 289,
          repoUrl: 'https://github.com/TechyCSR/OpenCluely',
        },
        onSaveKey,
        onOpenUrl,
        onFinish: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('@OpenCluely V2');
    expect(target.querySelector('.opaque-mode')).not.toBeNull();
    expect(target.textContent).toContain('Initializing Invisible Copilot');
    expect(target.textContent).toContain('1,229 stars');
    expect(target.textContent).toContain('10,626 downloads');
    const skipBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Skip')
    ) as HTMLButtonElement;
    skipBtn.click();
    flushSync();
    expect(target.textContent).toContain('Invisible on Screen Share');
    expect(target.textContent).toContain('Invisible Audio Input');
    expect(target.textContent).toContain('Stealth Screen & Focus');
    expect(target.textContent).toContain('Snip & Code Auto-Type');

    const repoBadge = target.querySelector('button[title="Open TechyCSR/OpenCluely on GitHub"]') as HTMLButtonElement;
    expect(repoBadge.textContent).toContain('1,229');
    expect(repoBadge.textContent).toContain('10,626');
    repoBadge.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://github.com/TechyCSR/OpenCluely');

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

describe('AnswerDeck auto-type Play/Pause/End & Pill settings click', () => {
  it('renders Pause/Play/End buttons during auto-type and dispatches callbacks', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onPauseAutoType = vi.fn();
    const onStopAutoType = vi.fn();
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [
          {
            id: '1',
            prompt: 'solve',
            source: 'screen',
            skillId: 'dsa',
            content: '```cpp\nint x = 1;\n```',
            streaming: false,
            createdAt: Date.now(),
          },
        ],
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'typing', typedChars: 4, totalChars: 10 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onPauseAutoType,
        onResumeAutoType: vi.fn(),
        onStopAutoType,
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('4/10');
    const pauseBtn = target.querySelector('button[title="Pause auto-typing"]') as HTMLButtonElement;
    const stopBtn = target.querySelector('button[title="End auto-typing (Esc)"]') as HTMLButtonElement;
    expect(pauseBtn).not.toBeNull();
    expect(stopBtn).not.toBeNull();
    pauseBtn.click();
    stopBtn.click();
    expect(onPauseAutoType).toHaveBeenCalledTimes(1);
    expect(onStopAutoType).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();

    // Verify Play (Resume) button when paused
    const pausedTarget = document.createElement('div');
    document.body.appendChild(pausedTarget);
    const onResumeAutoType = vi.fn();
    const pausedInstance = mount(AnswerDeck, {
      target: pausedTarget,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [],
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'paused', typedChars: 4, totalChars: 10 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onPauseAutoType: vi.fn(),
        onResumeAutoType,
        onStopAutoType: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(pausedTarget.textContent).toContain('Paused');
    const playBtn = pausedTarget.querySelector('button[title="Resume auto-typing (Play)"]') as HTMLButtonElement;
    expect(playBtn).not.toBeNull();
    playBtn.click();
    expect(onResumeAutoType).toHaveBeenCalledTimes(1);

    unmount(pausedInstance);
    pausedTarget.remove();
  });

  it('triggers Settings and Snip buttons cleanly and collapses open menus', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onOpenSettings = vi.fn();
    const onSnip = vi.fn();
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
        collapsePopoversTick: 0,
        onSnap: vi.fn(),
        onSnip,
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onSelectSkill: vi.fn(),
        onSelectLanguage: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings,
        onHideAll: vi.fn(),
        onPopoverStateChange,
      },
    });
    flushSync();

    const skillBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('DSA')
    ) as HTMLButtonElement;
    skillBtn.click();
    flushSync();
    expect(target.querySelector('[role="listbox"]')).not.toBeNull();

    const settingsBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.title.includes('Settings & API Keys')
    ) as HTMLButtonElement;
    settingsBtn.click();
    flushSync();
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
    expect(target.querySelector('[role="listbox"]')).toBeNull();

    const snipBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.title.includes('Select region snip')
    ) as HTMLButtonElement;
    snipBtn.click();
    flushSync();
    expect(onSnip).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();
  });
});

describe('Single-session AnswerDeck, Voice Input, Guide & Logs, and Whisper controls', () => {
  it('renders single-session multi-source turns, loading state, voice button, New Session, and @TechyCSR link', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onToggleMic = vi.fn();
    const onClearHistory = vi.fn();
    const onOpenUrl = vi.fn();
    const onCopyText = vi.fn();
    const onAutoTypeText = vi.fn();
    const onSelectSession = vi.fn();
    const onCreateSession = vi.fn();
    const onDeleteSession = vi.fn();
    const sessionEntries = [
      {
        id: 't1',
        prompt: 'Screen problem',
        source: 'screen' as const,
        skillId: 'dsa',
        content: 'Use two pointers.\n\n```python\ndef two_sum(nums, target):\n    return [0, 1]\n```',
        streaming: false,
        createdAt: Date.now() - 1000,
      },
      {
        id: 't2',
        prompt: 'Capturing selected region and analyzing...',
        source: 'snip' as const,
        skillId: 'dsa',
        content: '',
        streaming: true,
        createdAt: Date.now(),
      },
    ];
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        sessions: [
          { id: 'c1', title: 'Chat 1', createdAt: 1, updatedAt: 1, entries: [] },
          { id: 'c2', title: 'Chat 2', createdAt: 2, updatedAt: 2, entries: sessionEntries },
        ],
        activeSessionId: 'c2',
        entries: sessionEntries,
        activeIndex: 1,
        liveTranscript: null,
        listening: false,
        onSelectSession,
        onCreateSession,
        onDeleteSession,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onToggleMic,
        onOpenUrl,
        onCopyText,
        onAutoTypeText,
        onClearHistory,
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Use two pointers.');
    expect(target.textContent).toContain('Snip');
    expect(target.textContent).toContain('Analyzing context & generating answer...');
    expect(target.textContent).toContain('Code Sidebar');
    expect(target.textContent).toContain('def two_sum');
    expect(target.querySelector('.prose-hud')?.textContent).not.toContain('def two_sum');
    expect(target.textContent).toContain('2/2 · Chat 2');
    expect(target.textContent).toContain('@TechyCSR');
    expect(target.textContent).toContain('@OpenCluely');

    const prevChatBtn = target.querySelector('button[title="Previous saved chat"]') as HTMLButtonElement;
    prevChatBtn.click();
    expect(onSelectSession).toHaveBeenCalledWith('c1');

    const micBtn = target.querySelector('button[title*="Voice input"]') as HTMLButtonElement;
    micBtn.click();
    expect(onToggleMic).toHaveBeenCalledTimes(1);

    const sidebarCopyBtn = Array.from(target.querySelectorAll('aside button')).find((b) =>
      b.textContent?.trim() === 'Copy'
    ) as HTMLButtonElement;
    sidebarCopyBtn.click();
    expect(onCopyText).toHaveBeenCalledWith('def two_sum(nums, target):\n    return [0, 1]');

    const sidebarTypeBtn = Array.from(target.querySelectorAll('aside button')).find((b) =>
      b.textContent?.trim() === 'Type'
    ) as HTMLButtonElement;
    sidebarTypeBtn.click();
    expect(onAutoTypeText).toHaveBeenCalledWith('def two_sum(nums, target):\n    return [0, 1]');

    const toggleCodeBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Code (1)')
    ) as HTMLButtonElement;
    toggleCodeBtn.click();
    flushSync();
    expect(target.querySelector('aside')).toBeNull();
    expect(target.querySelector('.prose-hud')?.textContent).toContain('def two_sum');
    toggleCodeBtn.click();
    flushSync();
    expect(target.querySelector('aside')).not.toBeNull();
    expect(target.querySelector('.prose-hud')?.textContent).not.toContain('def two_sum');

    const newChatBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('New Chat')
    ) as HTMLButtonElement;
    newChatBtn.click();
    expect(onCreateSession).toHaveBeenCalledTimes(1);

    const deleteChatBtn = target.querySelector('button[title="Delete active chat"]') as HTMLButtonElement;
    deleteChatBtn.click();
    expect(onDeleteSession).toHaveBeenCalledWith('c2');

    const authorBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@TechyCSR')
    ) as HTMLButtonElement;
    authorBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://techycsr.dev');

    const xBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@OpenCluely')
    ) as HTMLButtonElement;
    xBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://x.com/OpenCluely');

    unmount(instance);
    target.remove();
  });

  it('opens Guide & Logs tab and exposes Pause/Cancel on Whisper download', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onPauseDownload = vi.fn();
    const onCancelDownload = vi.fn();
    const onRefreshLogs = vi.fn();
    const onOpenUrl = vi.fn();
    const onResetDefaults = vi.fn();
    const onRestartOnboarding = vi.fn();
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
        downloadProgress: {
          modelId: 'small.q5_0',
          downloadedBytes: 5_242_880,
          totalBytes: 10_485_760,
          percent: 50,
          done: false,
          status: 'downloading',
          error: null,
        },
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        githubStats: {
          stars: 1229,
          downloads: 10626,
          forks: 289,
          repoUrl: 'https://github.com/TechyCSR/OpenCluely',
        },
        logs: [
          { id: 1, timestampMs: 1700000000000, level: 'ERROR', source: 'ai::router', message: 'test err' },
        ],
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onPauseDownload,
        onResumeDownload: vi.fn(),
        onCancelDownload,
        onRefreshLogs,
        onClearLogs: vi.fn(),
        onCopyText: vi.fn(),
        onOpenUrl,
        onSaveProfile: vi.fn(),
        onResetDefaults,
        onRestartOnboarding,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    expect(target.querySelector('button[title="Start from the Onboarding setup screen"]')).toBeNull();
    const starsBtn = target.querySelector('button[title="Star TechyCSR/OpenCluely on GitHub"]') as HTMLButtonElement;
    expect(starsBtn.textContent).toContain('1,229');
    starsBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://github.com/TechyCSR/OpenCluely');

    const resetBtn = target.querySelector('button[title="Reset all settings to default values"]') as HTMLButtonElement;
    resetBtn.click();
    flushSync();
    expect(onResetDefaults).toHaveBeenCalledTimes(1);
    expect(target.textContent).toContain('All settings restored to factory defaults');

    const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Audio & Whisper')
    ) as HTMLButtonElement;
    voiceTab.click();
    flushSync();

    const infoBtn = target.querySelector('button[title="What does this do?"]') as HTMLButtonElement;
    expect(infoBtn).not.toBeNull();
    infoBtn.click();
    flushSync();
    expect(target.textContent).toContain('convert speech to text privately on your PC with zero API cost');

    const pauseBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Pause')
    ) as HTMLButtonElement;
    const cancelBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Cancel')
    ) as HTMLButtonElement;
    pauseBtn.click();
    cancelBtn.click();
    expect(onPauseDownload).toHaveBeenCalledTimes(1);
    expect(onCancelDownload).toHaveBeenCalledTimes(1);

    const logsTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Guide & Logs')
    ) as HTMLButtonElement;
    logsTab.click();
    flushSync();
    expect(onRefreshLogs).toHaveBeenCalledTimes(1);
    expect(target.textContent).toContain('Quick Start (0 to 10 Workflow)');
    expect(target.textContent).toContain('test err');
    expect(target.textContent).toContain('@TechyCSR');
    expect(target.textContent).toContain('@OpenCluely');

    const onboardingBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Start from Onboarding')
    ) as HTMLButtonElement;
    onboardingBtn.click();
    expect(onRestartOnboarding).toHaveBeenCalledTimes(1);

    const aboutTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.trim() === 'About'
    ) as HTMLButtonElement;
    aboutTab.click();
    flushSync();
    expect(target.textContent).toContain('@OpenCluely V2');
    expect(target.textContent).toContain('Author & Maintainer');
    expect(target.textContent).toContain('Website · techycsr.dev');
    const websiteBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Website · techycsr.dev')
    ) as HTMLButtonElement;
    websiteBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://techycsr.dev');

    const xBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@OpenCluely')
    ) as HTMLButtonElement;
    xBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://x.com/OpenCluely');

    unmount(instance);
    target.remove();
  });

  it('closes first DropdownMenu when clicking sibling menu and prevents Escape from closing Settings', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onClose = vi.fn();
    const pillInstance = mount(CommandPill, {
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
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onSelectSkill: vi.fn(),
        onSelectLanguage: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onHideAll: vi.fn(),
        onPopoverStateChange: vi.fn(),
      },
    });
    flushSync();

    const skillBtn = Array.from(target.querySelectorAll('button')).find((b) => b.textContent?.includes('DSA')) as HTMLButtonElement;
    const langBtn = Array.from(target.querySelectorAll('button')).find((b) => b.textContent?.includes('C++')) as HTMLButtonElement;
    skillBtn.click();
    flushSync();
    expect(target.querySelectorAll('[role="listbox"]')).toHaveLength(1);

    // Clicking sibling Language button must dismiss Skill dropdown first (pointerdown reaches document).
    langBtn.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    langBtn.click();
    flushSync();
    expect(target.querySelectorAll('[role="listbox"]')).toHaveLength(1);

    unmount(pillInstance);
    target.innerHTML = '';

    const settingsInstance = mount(SettingsDrawer, {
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
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onClose,
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Audio & Whisper')
    ) as HTMLButtonElement;
    voiceTab.click();
    flushSync();

    const engineBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Offline Voice')
    ) as HTMLButtonElement;
    engineBtn.click();
    flushSync();
    expect(target.querySelector('[role="listbox"]')).not.toBeNull();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();
    expect(target.querySelector('[role="listbox"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    unmount(settingsInstance);
    target.remove();
  });

  it('marks blocked mic/snap/snip controls aria-disabled and renders Set in Settings alert banner', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onToggleMic = vi.fn();
    const onOpenSettings = vi.fn();
    const onDismissFeedback = vi.fn();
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
        voiceBlockedReason: 'Voice model (small.q5_0) not downloaded. Open Settings -> Audio & Whisper.',
        aiBlockedReason: 'AI API key not set (Gemini). Open Settings -> AI Models.',
        dropFeedback: 'Voice model (small.q5_0) not downloaded. Open Settings -> Audio & Whisper.',
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic,
        onCycleAudioMode: vi.fn(),
        onSelectSkill: vi.fn(),
        onSelectLanguage: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings,
        onHideAll: vi.fn(),
        onPopoverStateChange: vi.fn(),
        onDismissFeedback,
      },
    });
    flushSync();

    const snapBtn = target.querySelector('button[title*="AI API key not set"]') as HTMLButtonElement;
    const micBtn = target.querySelector('button[title*="Voice model (small.q5_0) not downloaded"]') as HTMLButtonElement;
    expect(snapBtn.getAttribute('aria-disabled')).toBe('true');
    expect(micBtn.getAttribute('aria-disabled')).toBe('true');

    micBtn.click();
    expect(onToggleMic).toHaveBeenCalledTimes(1);

    const alert = target.querySelector('[role="alert"]') as HTMLElement;
    expect(alert.textContent).toContain('Voice model (small.q5_0) not downloaded');

    const settingsBtn = Array.from(alert.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Set in Settings')
    ) as HTMLButtonElement;
    settingsBtn.click();
    expect(onDismissFeedback).toHaveBeenCalledTimes(1);
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();
  });

  it('shows live auto-type countdown in AnswerDeck and customizable delay slider in SettingsDrawer', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onResumeAutoType = vi.fn();
    const onStopAutoType = vi.fn();
    const deck = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [],
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'countdown', typedChars: 0, totalChars: 42, remainingSecs: 5 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onResumeAutoType,
        onStopAutoType,
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Starting in 5s');
    const skipBtn = target.querySelector('button[title="Start typing immediately"]') as HTMLButtonElement;
    skipBtn.click();
    expect(onResumeAutoType).toHaveBeenCalledTimes(1);

    const stopBtn = target.querySelector('button[title="End auto-typing (Esc)"]') as HTMLButtonElement;
    stopBtn.click();
    expect(onStopAutoType).toHaveBeenCalledTimes(1);

    unmount(deck);
    target.innerHTML = '';

    const onSave = vi.fn();
    const settingsUi = mount(SettingsDrawer, {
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
        onSave,
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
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

    expect(target.textContent).toContain('Auto-Type Countdown (5s)');

    unmount(settingsUi);
    target.remove();
  });

  it('shows Experimental badges in Skills & Profile and toggles Tap-to-Type snippet checkbox', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const settingsUi = mount(SettingsDrawer, {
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
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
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

    expect(target.textContent).toContain('Auto-Watch Screen Changes');
    expect(target.textContent).toContain('Tap-to-Type Mode');
    const expBadges = Array.from(target.querySelectorAll('span')).filter(
      (el) => el.textContent?.trim() === 'Experimental'
    );
    expect(expBadges.length).toBeGreaterThanOrEqual(2);

    unmount(settingsUi);
    target.innerHTML = '';

    const snippetCode = 'def solve():\n    return 42';
    const entries = [
      {
        id: '1',
        prompt: 'solve',
        source: 'screen' as const,
        skillId: 'dsa' as const,
        content: `\`\`\`python\n${snippetCode}\n\`\`\``,
        streaming: false,
        createdAt: Date.now(),
      },
    ];

    const hiddenDeck = mount(AnswerDeck, {
      target,
      props: {
        settings: { ...structuredClone(defaultSettings), typerTapEnabled: false },
        entries,
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'idle', typedChars: 0, totalChars: 0 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onStartTapType: vi.fn(),
        onStopAutoType: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();
    expect(target.querySelector('label[title*="Tap-to-Type"]')).toBeNull();
    unmount(hiddenDeck);
    target.innerHTML = '';

    const onStartTapType = vi.fn();
    const onStopAutoType = vi.fn();
    const enabledDeck = mount(AnswerDeck, {
      target,
      props: {
        settings: { ...structuredClone(defaultSettings), typerTapEnabled: true },
        entries,
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'idle', typedChars: 0, totalChars: 0 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onStartTapType,
        onStopAutoType,
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    const tapCheckbox = target.querySelector(
      'label[title*="Tap-to-Type"] input[type="checkbox"]'
    ) as HTMLInputElement;
    expect(tapCheckbox).not.toBeNull();
    expect(tapCheckbox.checked).toBe(false);
    tapCheckbox.click();
    flushSync();
    expect(onStartTapType).toHaveBeenCalledWith(snippetCode);

    unmount(enabledDeck);
    target.innerHTML = '';

    const activeTapDeck = mount(AnswerDeck, {
      target,
      props: {
        settings: { ...structuredClone(defaultSettings), typerTapEnabled: true },
        entries,
        activeIndex: 0,
        liveTranscript: null,
        typerStatus: { state: 'tap', typedChars: 3, totalChars: 20 },
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onStartTapType,
        onStopAutoType,
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Tap 3/20');
    const activeCheckbox = target.querySelector(
      'label[title*="Tap-to-Type"] input[type="checkbox"]'
    ) as HTMLInputElement;
    expect(activeCheckbox.checked).toBe(true);
    activeCheckbox.click();
    flushSync();
    expect(onStopAutoType).toHaveBeenCalledTimes(1);

    unmount(activeTapDeck);
    target.remove();
  });

  it('surfaces update indicator in CommandPill, Settings header, and About section', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onOpenUpdateSettings = vi.fn();
    const pill = mount(CommandPill, {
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
        updateState: {
          currentVersion: '2.0.3',
          status: 'available',
          availableVersion: '2.0.4',
          releaseNotes: 'Auto-updater improvements',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onSelectSkill: vi.fn(),
        onSelectLanguage: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onOpenUpdateSettings,
        onHideAll: vi.fn(),
        onPopoverStateChange: vi.fn(),
      },
    });
    flushSync();

    const pillUpdateBtn = target.querySelector(
      'button[title*="New version v2.0.4 available"]'
    ) as HTMLButtonElement | null;
    expect(pillUpdateBtn).not.toBeNull();
    pillUpdateBtn!.click();
    expect(onOpenUpdateSettings).toHaveBeenCalledTimes(1);

    unmount(pill);
    target.innerHTML = '';

    const onCheckForUpdate = vi.fn();
    const onInstallUpdate = vi.fn();
    const onCancelUpdate = vi.fn();
    const settingsInstance = mount(SettingsDrawer, {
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
        updateState: {
          currentVersion: '2.0.3',
          status: 'available',
          availableVersion: '2.0.4',
          releaseNotes: 'Auto-updater improvements',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        requestedTab: { tab: 'about', tick: 1 },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const headerInstall = target.querySelector(
      'button[title*="New version available"]'
    ) as HTMLButtonElement | null;
    expect(headerInstall).not.toBeNull();
    expect(headerInstall!.textContent).toContain('Install v2.0.4');
    headerInstall!.click();
    expect(onInstallUpdate).toHaveBeenCalledTimes(1);

    expect(target.textContent).toContain('App Updates');
    expect(target.textContent).toContain('Auto-updater improvements');
    const checkBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Check for Updates')
    ) as HTMLButtonElement | undefined;
    expect(checkBtn).toBeDefined();
    checkBtn!.click();
    expect(onCheckForUpdate).toHaveBeenCalledTimes(1);

    unmount(settingsInstance);
    target.innerHTML = '';

    const downloadingSettings = mount(SettingsDrawer, {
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
        updateState: {
          currentVersion: '2.0.3',
          status: 'downloading',
          availableVersion: '2.0.4',
          downloadedBytes: 5 * 1024 * 1024,
          totalBytes: 10 * 1024 * 1024,
          percent: 50,
          canCancel: true,
        },
        requestedTab: { tab: 'about', tick: 2 },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Updating 50%');
    const cancelBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Cancel Download')
    ) as HTMLButtonElement | undefined;
    expect(cancelBtn).toBeDefined();
    cancelBtn!.click();
    expect(onCancelUpdate).toHaveBeenCalledTimes(1);

    unmount(downloadingSettings);
    target.innerHTML = '';

    const idleSettings = mount(SettingsDrawer, {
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
        updateState: {
          currentVersion: '2.0.3',
          status: 'idle',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const headerCheckBtn = target.querySelector(
      'button[title="Check for the latest OpenCluely version"]'
    ) as HTMLButtonElement | null;
    expect(headerCheckBtn).not.toBeNull();
    expect(headerCheckBtn!.textContent).toContain('Check Updates');
    headerCheckBtn!.click();
    expect(onCheckForUpdate).toHaveBeenCalledTimes(2);

    unmount(idleSettings);
    target.remove();
  });
});

describe('AnswerDeck cut answers', () => {
  it('keeps the streamed text visible above the error', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [
          {
            id: 'cut-1',
            prompt: 'Design a rate limiter',
            source: 'chat',
            skillId: 'general',
            content: 'Use a token bucket per client key.',
            streaming: false,
            error: 'SSE stream error: connection reset',
            createdAt: Date.now(),
          },
          {
            id: 'failed-2',
            prompt: 'Explain sharding',
            source: 'chat',
            skillId: 'general',
            content: '',
            streaming: false,
            error: 'All AI routes failed: gemini: HTTP 429',
            createdAt: Date.now(),
          },
        ],
        activeIndex: 0,
        liveTranscript: null,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    const text = target.textContent ?? '';
    expect(text).toContain('Use a token bucket per client key.');
    expect(text).toContain('SSE stream error: connection reset');
    expect(text.indexOf('Use a token bucket')).toBeLessThan(text.indexOf('SSE stream error'));
    expect(text).toContain('All AI routes failed: gemini: HTTP 429');
    expect(text).not.toContain('Analyzing context');

    unmount(instance);
    target.remove();
  });
});

describe('AnswerDeck resizable code sidebar', () => {
  const STORAGE_KEY = 'opencluely:code-sidebar-width';

  function firePointer(target: EventTarget, type: string, clientX: number, button = 0) {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, button, clientX });
    target.dispatchEvent(event);
  }

  function mountWithCode(containerWidth = 746) {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const rectSpy = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(() => ({
      x: 0,
      y: 0,
      top: 0,
      left: 0,
      right: containerWidth,
      bottom: 400,
      width: containerWidth,
      height: 400,
      toJSON: () => ({}),
    }));
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [
          {
            id: 'code-1',
            prompt: 'Implement LRU cache',
            source: 'chat',
            skillId: 'dsa',
            content: 'Use a doubly linked list.\n\n```ts\nclass LRUCache {\n  private map = new Map<number, number>();\n}\n```',
            streaming: false,
            createdAt: Date.now(),
          },
        ],
        activeIndex: 0,
        liveTranscript: null,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    const separator = target.querySelector('[role="separator"]') as HTMLElement;
    const aside = target.querySelector('aside') as HTMLElement;
    const dispose = () => {
      unmount(instance);
      target.remove();
      rectSpy.mockRestore();
      localStorage.removeItem(STORAGE_KEY);
    };
    return { target, separator, aside, dispose };
  }

  it('drags to widen past half, clamps min/max, persists, and resets on double-click', () => {
    localStorage.removeItem(STORAGE_KEY);
    const { separator, aside, dispose } = mountWithCode(746);
    try {
      expect(aside.style.width).toBe('265px');
      expect(separator.getAttribute('aria-valuemin')).toBe('200');
      expect(separator.getAttribute('aria-valuemax')).toBe('564');
      expect(separator.getAttribute('aria-valuenow')).toBe('265');

      // Drag left by 150px -> widens sidebar to 415px (>50% of 746px).
      firePointer(separator, 'pointerdown', 480);
      firePointer(window, 'pointermove', 330);
      flushSync();
      expect(aside.style.width).toBe('415px');
      expect(separator.getAttribute('aria-valuenow')).toBe('415');
      firePointer(window, 'pointerup', 330);
      flushSync();
      expect(localStorage.getItem(STORAGE_KEY)).toBe('415');

      // Drag far left -> clamps to max (746 - 180 - 2 = 564).
      firePointer(separator, 'pointerdown', 330);
      firePointer(window, 'pointermove', 0);
      firePointer(window, 'pointerup', 0);
      flushSync();
      expect(aside.style.width).toBe('564px');
      expect(localStorage.getItem(STORAGE_KEY)).toBe('564');

      // Drag far right -> clamps to min (200px).
      firePointer(separator, 'pointerdown', 180);
      firePointer(window, 'pointermove', 900);
      firePointer(window, 'pointerup', 900);
      flushSync();
      expect(aside.style.width).toBe('200px');
      expect(localStorage.getItem(STORAGE_KEY)).toBe('200');

      // Double-click resets to default and clears stored preference.
      separator.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
      flushSync();
      expect(aside.style.width).toBe('265px');
      expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
    } finally {
      dispose();
    }
  });

  it('supports keyboard resizing and ignores invalid stored widths', () => {
    localStorage.setItem(STORAGE_KEY, 'not-a-number');
    const first = mountWithCode(746);
    try {
      expect(first.aside.style.width).toBe('265px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('289px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', shiftKey: true, bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('349px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('325px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('564px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('200px');

      first.separator.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      flushSync();
      expect(first.aside.style.width).toBe('265px');
      expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
    } finally {
      first.dispose();
    }
  });

  it('restores saved width and clamps it when rendered inside a narrower window', () => {
    localStorage.setItem(STORAGE_KEY, '500');
    const narrow = mountWithCode(504);
    try {
      // 504 - 180 - 2 = 322px max so the main AI output pane keeps 180px.
      expect(narrow.aside.style.width).toBe('322px');
      expect(narrow.separator.getAttribute('aria-valuemax')).toBe('322');
      // Stored preference remains intact until the user drags/resets.
      expect(localStorage.getItem(STORAGE_KEY)).toBe('500');
    } finally {
      narrow.dispose();
    }
  });

  it('ignores non-primary button drags and cleans up window listeners on unmount', () => {
    localStorage.removeItem(STORAGE_KEY);
    const { separator, aside, dispose } = mountWithCode(746);
    try {
      // Right-click drag must not resize.
      firePointer(separator, 'pointerdown', 480, 2);
      firePointer(window, 'pointermove', 300, 2);
      firePointer(window, 'pointerup', 300, 2);
      flushSync();
      expect(aside.style.width).toBe('265px');

      // Start primary drag, unmount mid-drag without pointerup, ensure no lingering writes.
      firePointer(separator, 'pointerdown', 480, 0);
      dispose();
      firePointer(window, 'pointermove', 300, 0);
      firePointer(window, 'pointerup', 300, 0);
      expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
    } catch (err) {
      dispose();
      throw err;
    }
  });
});
