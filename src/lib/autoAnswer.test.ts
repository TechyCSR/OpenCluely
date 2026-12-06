import { describe, expect, it } from 'vitest';
import { looksLikeQuestion, shouldAutoAnswer, type AutoAnswerContext } from './autoAnswer';
import type { TranscriptLine } from './types';

function line(text: string, overrides: Partial<TranscriptLine> = {}): TranscriptLine {
  return { id: 'turn-7', speaker: 'interviewer', text, timestamp: 1, isFinal: true, ...overrides };
}

const ON: AutoAnswerContext = { enabled: true, aiReady: true, lastAnsweredId: null };

describe('voice auto-answer', () => {
  it('sends a finished Speaker question', () => {
    expect(shouldAutoAnswer(line('How would you design a rate limiter?'), ON)).toBe(true);
    expect(
      shouldAutoAnswer(line('Given an array of integers, return the indices of two numbers.'), ON)
    ).toBe(true);
  });

  it('never sends mic speech, captions, short replies, or the same turn twice', () => {
    expect(shouldAutoAnswer(line('How would you design a cache?', { speaker: 'you' }), ON)).toBe(false);
    expect(shouldAutoAnswer(line('How would you design a cache?', { isFinal: false }), ON)).toBe(false);
    expect(shouldAutoAnswer(line('Why is that?'), ON)).toBe(false);
    expect(
      shouldAutoAnswer(line('How would you design a cache?'), { ...ON, lastAnsweredId: 'turn-7' })
    ).toBe(false);
    expect(shouldAutoAnswer(null, ON)).toBe(false);
  });

  it('stays off when the setting is off or no AI route is ready', () => {
    const question = line('What is the time complexity of binary search?');
    expect(shouldAutoAnswer(question, { ...ON, enabled: false })).toBe(false);
    expect(shouldAutoAnswer(question, { ...ON, aiReady: false })).toBe(false);
  });

  it('tells questions and tasks from remarks', () => {
    expect(looksLikeQuestion('So, how would you scale this service')).toBe(true);
    expect(looksLikeQuestion('Okay so tell me about a project you led.')).toBe(true);
    expect(looksLikeQuestion('I want you to reverse a linked list in place.')).toBe(true);
    expect(looksLikeQuestion('Great. Now implement an LRU cache.')).toBe(true);
    expect(looksLikeQuestion('Thanks, that was a really good answer.')).toBe(false);
    expect(looksLikeQuestion("Let's move on to the next part.")).toBe(false);
  });
});
