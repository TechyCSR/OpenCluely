import { DEFAULT_GEMINI_LIVE_MODEL } from './catalog';
import type { GeminiLiveModelInfo } from './types';

/** Transcription models give the text that captions need. */
export function givesCaptions(modelId: string): boolean {
  return /transcribe/i.test(modelId);
}

/** A saved model name without `models/` and spaces. */
export function cleanLiveModelId(modelId: string): string {
  return modelId.trim().replace(/^models\//, '').trim();
}

/**
 * Choices for the Gemini Live model list: Google's list (null while it loads), plus the
 * default model and the saved model when Google's list does not have them.
 * Models that give captions come first.
 */
export function liveModelChoices(
  fromGoogle: GeminiLiveModelInfo[] | null,
  saved: string
): GeminiLiveModelInfo[] {
  const choices: GeminiLiveModelInfo[] = [...(fromGoogle ?? [])];
  for (const raw of [DEFAULT_GEMINI_LIVE_MODEL, saved]) {
    const id = cleanLiveModelId(raw);
    if (id && !choices.some((m) => m.id === id)) {
      choices.push({ id, displayName: id, captions: givesCaptions(id) });
    }
  }
  return choices.sort(
    (a, b) => Number(b.captions) - Number(a.captions) || a.id.localeCompare(b.id)
  );
}
