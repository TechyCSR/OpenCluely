import { describe, expect, it, vi } from 'vitest';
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
    expect(question.add(line('you', 'Sure', false))).toBe(false);
    expect(question.add(line('interviewer', '  How did you find it?  '))).toBe(true);
    expect(question.add(line('interviewer', '   '))).toBe(false);

    expect(question.take()).toBe('Tell me about a hard bug. How did you find it?');
    expect(question.take()).toBe('');
  });

  it('drops the question when the user answers it or it is cleared', () => {
    const question = createInterviewerQuestion();
    question.add(line('interviewer', 'Tell me about a hard bug.'));
    expect(question.add(line('you', 'Sure, last year we had one.'))).toBe(false);
    expect(question.take()).toBe('');

    question.add(line('interviewer', 'What is a mutex?'));
    question.clear();
    expect(question.take()).toBe('');
  });

  it('never runs two auto-answers at once, and sends what came meanwhile afterwards', async () => {
    const question = createInterviewerQuestion();
    const sent: string[] = [];
    const finishers: (() => void)[] = [];
    const send = (q: string) => {
      sent.push(q);
      return new Promise<void>((resolve) => finishers.push(resolve));
    };

    question.add(line('interviewer', 'Tell me about'));
    const first = question.autoAnswer(send, () => true);
    // The interviewer goes on after a pause while the first answer streams.
    question.add(line('interviewer', 'a hard bug.'));
    await question.autoAnswer(send, () => true);
    expect(sent).toEqual(['Tell me about']);

    finishers[0]();
    await vi.waitFor(() => expect(sent).toEqual(['Tell me about', 'a hard bug.']));
    finishers[1]();
    await first;
    expect(sent).toHaveLength(2);
  });

  it('leaves what came meanwhile to the Answer button when auto-answer is turned off', async () => {
    const question = createInterviewerQuestion();
    let enabled = true;
    let finish = () => {};
    const send = vi.fn(() => new Promise<void>((resolve) => (finish = resolve)));

    question.add(line('interviewer', 'Tell me about'));
    const run = question.autoAnswer(send, () => enabled);
    question.add(line('interviewer', 'a hard bug.'));
    enabled = false;
    finish();
    await run;

    expect(send).toHaveBeenCalledTimes(1);
    expect(question.take()).toBe('a hard bug.');
  });
});
