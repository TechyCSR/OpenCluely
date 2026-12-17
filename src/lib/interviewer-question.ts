import type { TranscriptLine } from './types';

/**
 * Collects what the interviewer says between two answers, so a question spoken in several
 * sentences reaches the AI whole. Only final interviewer lines count; live captions are left
 * out, and a final line of the user's own mic ends the question (the user is answering it).
 */
export function createInterviewerQuestion() {
  let parts: string[] = [];
  let answering = false;

  /** Returns the sentences collected since the last take ('' if none) and starts over. */
  function take(): string {
    const question = parts.join(' ');
    parts = [];
    return question;
  }

  return {
    /** Adds a transcript line; true when it was a final interviewer sentence. */
    add(line: TranscriptLine): boolean {
      const text = line.text.trim();
      if (!line.isFinal || !text) return false;
      if (line.speaker === 'you') {
        parts = [];
        return false;
      }
      parts.push(text);
      return true;
    },
    take,
    /** Drops what was collected: a new or cleared chat, or listening started or stopped. */
    clear() {
      parts = [];
    },
    /**
     * Sends the collected question with `send`, one stream at a time. A call while an answer
     * streams returns at once; the sentences that arrived meanwhile are sent after that answer,
     * as one prompt, if `enabled()` still holds.
     */
    async autoAnswer(send: (question: string) => Promise<void>, enabled: () => boolean) {
      if (answering) return;
      answering = true;
      try {
        for (let question = take(); question; question = enabled() ? take() : '') {
          await send(question);
        }
      } finally {
        answering = false;
      }
    },
  };
}
