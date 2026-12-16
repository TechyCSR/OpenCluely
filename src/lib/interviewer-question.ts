import type { TranscriptLine } from './types';

/**
 * Collects what the interviewer says between two answers, so a question spoken in several
 * sentences reaches the AI whole. Only final interviewer lines count; live captions and the
 * user's own mic are left out.
 */
export function createInterviewerQuestion() {
  let parts: string[] = [];
  return {
    /** Adds a transcript line; true when it was a final interviewer sentence. */
    add(line: TranscriptLine): boolean {
      const text = line.text.trim();
      if (line.speaker !== 'interviewer' || !line.isFinal || !text) return false;
      parts.push(text);
      return true;
    },
    /** Returns the sentences collected since the last take ('' if none) and starts over. */
    take(): string {
      const question = parts.join(' ');
      parts = [];
      return question;
    },
  };
}
