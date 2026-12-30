// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
import CommandPill from '../windows/CommandPill.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import { checkVoiceReadiness } from './readiness';
import type { AppSettings } from './types';

function clickButton(root: HTMLElement, text: string) {
  const btn = Array.from(root.querySelectorAll('button')).find(
    (b) =>
      b.textContent?.includes(text) ||
      b.getAttribute('aria-label')?.includes(text)
  );
  expect(btn, `button matching "${text}"`).toBeDefined();
  btn!.click();
  flushSync();
}

describe('Universal Auto-Answer & Live Dialogue UI', () => {
  it('defaults to Balanced, 1200ms pause wait, Auto ON, and Tap-to-Type OFF, and toggles AUTO cleanly', () => {
    expect(defaultSettings.responseSpeed).toBe('balanced');
    expect(defaultSettings.vadSilenceMs).toBe(1200);
    expect(defaultSettings.liveAutoAnswer).toBe(true);
    expect(defaultSettings.typerTapEnabled).toBe(false);

    const target = document.createElement('div');
    document.body.appendChild(target);
    const onToggleAutoAnswer = vi.fn();
    const instance = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        listening: false,
        answerOpen: false,
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onToggleAutoAnswer,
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

    clickButton(target, 'AUTO');
    expect(onToggleAutoAnswer).toHaveBeenCalledWith(false);

    unmount(instance);
    target.remove();
  });

  it('shows expandable two-speaker dialogue transcript without Practice controls in AnswerDeck', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onSolveTranscript = vi.fn();

    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [],
        activeIndex: 0,
        liveTranscript: null,
        listening: true,
        dialogue: [
          { id: 't1', speaker: 'interviewer', text: 'How do you shard PostgreSQL?', timestampMs: 1000 },
          { id: 't2', speaker: 'you', text: 'By tenant hash key.', timestampMs: 2000 },
        ],
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript,
        onToggleAutoAnswer: vi.fn(),
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).not.toContain('Practice');
    clickButton(target, 'Transcript (2)');
    expect(target.textContent).toContain('How do you shard PostgreSQL?');
    clickButton(target, 'Ask AI');
    expect(onSolveTranscript).toHaveBeenCalledWith('How do you shard PostgreSQL?');

    unmount(instance);
    target.remove();
  });

  it('persists auto-answer settings and loads Gemini Live Transcribe model picker', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onSave = vi.fn();
    const onListLiveModels = vi.fn(async () => ['gemini-3.5-transcribe-live']);
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        apiKeysConfigured: { gemini: true },
        whisperModels: [],
        downloadProgress: null,
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        onSave,
        onSaveKey: vi.fn(),
        onDownloadWhisper: vi.fn(),
        onListLiveModels,
        onSaveProfile: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();
    const lastSaved = () => onSave.mock.lastCall?.[0] as AppSettings;

    clickButton(target, 'Audio & Whisper');
    clickButton(target, 'Offline Voice (No API Key)');
    clickButton(target, 'Gemini Live (Real-Time)');
    clickButton(target, 'Models that Gemini Live Transcribe lists');
    await Promise.resolve();
    flushSync();
    expect(onListLiveModels).toHaveBeenCalledWith(undefined);

    expect(target.textContent).not.toContain('Gemini Live Direct Copilot');
    expect(target.textContent).not.toContain('Direct Copilot Model');
    expect(target.textContent).not.toContain('Mock Interviewer Voice');

    const autoBox = target.querySelector('input[aria-label="Auto-Answer Spoken Questions"]') as HTMLInputElement;
    expect(autoBox.checked).toBe(true);
    autoBox.checked = false;
    autoBox.dispatchEvent(new Event('change', { bubbles: true }));
    expect(lastSaved().liveAutoAnswer).toBe(false);
    autoBox.checked = true;
    autoBox.dispatchEvent(new Event('change', { bubbles: true }));
    expect(lastSaved().liveAutoAnswer).toBe(true);

    const teleBox = target.querySelector('input[aria-label="Speakable Teleprompter Style"]') as HTMLInputElement;
    teleBox.checked = false;
    teleBox.dispatchEvent(new Event('change', { bubbles: true }));
    expect(lastSaved().liveTeleprompterStyle).toBe(false);

    const geminiCheck = checkVoiceReadiness(
      { ...defaultSettings, sttEngine: 'gemini_live' },
      { gemini: false },
      [{ id: 'small.q5_0', filename: 'ggml-small-q5_0.bin', approxMb: 190, url: '', installed: false }]
    );
    expect(geminiCheck.ready).toBe(false);
    expect(geminiCheck.shortReason).toContain('Gemini');

    unmount(instance);
    target.remove();
  });

  it('keeps user speech out of the followUp chatbox and clears recorded caption + dialogue via Clear button', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onClearTranscript = vi.fn();
    const onClearDialogue = vi.fn();

    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: { ...structuredClone(defaultSettings), liveAutoAnswer: true },
        entries: [],
        activeIndex: 0,
        liveTranscript: {
          id: 'turn-10',
          speaker: 'you',
          text: 'I sharded the service across eight nodes.',
          timestamp: 5000,
          isFinal: true,
        },
        dialogue: [
          { id: 'turn-10', speaker: 'you', text: 'I sharded the service across eight nodes.', timestampMs: 5000 },
        ],
        listening: true,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onClearTranscript,
        onClearDialogue,
        onCopyText: vi.fn(),
        onAutoTypeText: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    const followUpInput = target.querySelector('input[type="text"]') as HTMLInputElement;
    expect(followUpInput.value).toBe('');

    const clearBtn = target.querySelector('button[aria-label="Clear recorded text"]') as HTMLButtonElement;
    expect(clearBtn).not.toBeNull();
    clearBtn.click();
    flushSync();
    expect(onClearTranscript).toHaveBeenCalledTimes(1);
    expect(onClearDialogue).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();
  });

  it('switches Response Speed Mode across Instant, Balanced, and Deep in AI Models tab', () => {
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
    const lastSaved = () => onSave.mock.lastCall?.[0] as AppSettings;

    clickButton(target, 'Instant');
    expect(lastSaved().responseSpeed).toBe('instant');
    clickButton(target, 'Deep');
    expect(lastSaved().responseSpeed).toBe('deep');
    clickButton(target, 'Balanced');
    expect(lastSaved().responseSpeed).toBe('balanced');

    unmount(instance);
    target.remove();
  });
});
