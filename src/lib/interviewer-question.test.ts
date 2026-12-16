import { describe, expect, it } from 'vitest';
import { createInterviewerQuestion } from './interviewer-question';
import type { TranscriptLine } from './types';

const line = (speaker: TranscriptLine['speaker'], text: string, isFinal = true): TranscriptLine => ({
  id: `${speaker}-${text}`,
  speaker,
  text,
  timestamp: 0,
  isFinal,
});

describe('createInterviewerQuestion', () => {
  it('joins the final interviewer sentences since the last take', () => {
    const question = createInterviewerQuestion();
    expect(question.add(line('interviewer', 'Tell me about a hard bug.'))).toBe(true);
    expect(question.add(line('interviewer', 'How did you find', false))).toBe(false);
    expect(question.add(line('you', 'Sure.'))).toBe(false);
    expect(question.add(line('interviewer', '  How did you find it?  '))).toBe(true);
    expect(question.add(line('interviewer', '   '))).toBe(false);

    expect(question.take()).toBe('Tell me about a hard bug. How did you find it?');
    expect(question.take()).toBe('');
  });
});
