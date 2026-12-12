import type { TranscriptLine } from './types';

/** Short replies ("okay", "makes sense") are never sent automatically. */
export const AUTO_ANSWER_MIN_WORDS = 4;

/** Filler words removed from the start of a sentence before the question check. */
const LEADING_FILLER =
  /^((so|and|okay|ok|now|alright|all right|right|well|great|cool|then|next|um|uh|hmm)\b[,\s]*)+/i;

/** Words that start a question or an interview task. */
const QUESTION_START =
  /^(what|why|how|when|where|which|who|whom|whose|can|could|would|will|should|shall|do|does|did|is|are|was|were|have|has|had|may|tell|explain|describe|design|write|implement|walk|give|solve|find|compare|define|list|show|suppose|imagine|given)\b/i;

/** Request phrases that make a sentence a task, wherever they appear. */
const REQUEST_PHRASE =
  /\b(can you|could you|would you|will you|i want you to|i'd like you to|i would like you to|tell me|walk me through)\b/i;

/** True when the text holds a question mark, a request phrase, or a sentence that starts like a question or a task. */
export function looksLikeQuestion(text: string): boolean {
  if (text.includes('?') || REQUEST_PHRASE.test(text)) return true;
  return text
    .split(/[.!;:\n]+/)
    .map((sentence) => sentence.trim().replace(LEADING_FILLER, ''))
    .some((sentence) => QUESTION_START.test(sentence));
}

export interface AutoAnswerContext {
  /** The "Auto-Answer Speaker Questions" setting. */
  enabled: boolean;
  /** An AI route is ready to answer. */
  aiReady: boolean;
  /** Id of the last line that was sent, so that one turn is never sent twice. */
  lastAnsweredId: string | null;
}

/** Decides whether a finished Speaker turn goes to the AI without a click. */
export function shouldAutoAnswer(line: TranscriptLine | null, ctx: AutoAnswerContext): boolean {
  if (!line || !ctx.enabled || !ctx.aiReady) return false;
  if (!line.isFinal || line.speaker !== 'interviewer') return false;
  if (line.id === ctx.lastAnsweredId) return false;
  const text = line.text.trim();
  if (text.split(/\s+/).filter(Boolean).length < AUTO_ANSWER_MIN_WORDS) return false;
  return looksLikeQuestion(text);
}
