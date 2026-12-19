// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
import type { TranscriptLine } from './types';

const LONG_TEXT =
  'Given an array of integers and a target, return the indices of the two numbers that add up to the target';

function captionFor(line: TranscriptLine): { caption: HTMLElement; cleanup: () => void } {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const instance = mount(AnswerDeck, {
    target,
    props: {
      settings: structuredClone(defaultSettings),
      entries: [],
      activeIndex: 0,
      liveTranscript: line,
      listening: true,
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
  const text = target.querySelector('bdi');
  expect(text?.textContent).toBe(line.text);
  return {
    caption: text?.parentElement as HTMLElement,
    cleanup: () => {
      unmount(instance);
      target.remove();
    },
  };
}

describe('AnswerDeck live caption', () => {
  it('keeps the newest words of a live caption in view', () => {
    const { caption, cleanup } = captionFor({
      id: 'live-1',
      speaker: 'interviewer',
      text: LONG_TEXT,
      timestamp: 1,
      isFinal: false,
    });
    expect(caption.style.direction).toBe('rtl');
    expect(caption.title).toBe(LONG_TEXT);
    cleanup();
  });

  it('shows a final line from its start', () => {
    const { caption, cleanup } = captionFor({
      id: 'turn-1',
      speaker: 'interviewer',
      text: LONG_TEXT,
      timestamp: 1,
      isFinal: true,
    });
    expect(caption.style.direction).toBe('');
    expect(caption.title).toBe(LONG_TEXT);
    cleanup();
  });
});
