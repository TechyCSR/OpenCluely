import { describe, expect, it } from 'vitest';
import { cleanLiveModelId, givesCaptions, liveModelChoices } from './liveModels';

describe('Gemini Live model choices', () => {
  it('shows the default and the saved model before Google sends its list', () => {
    expect(liveModelChoices(null, 'gemini-3.8-live')).toEqual([
      { id: 'gemini-3.5-transcribe-live', displayName: 'gemini-3.5-transcribe-live', captions: true },
      { id: 'gemini-3.8-live', displayName: 'gemini-3.8-live', captions: false },
    ]);
  });

  it('puts caption models first and does not show a model two times', () => {
    const fromGoogle = [
      { id: 'gemini-3.8-live', displayName: 'Gemini 3.8 Live', captions: false },
      { id: 'gemini-3.5-transcribe-live', displayName: 'Gemini 3.5 Transcribe Live', captions: true },
    ];
    const choices = liveModelChoices(fromGoogle, ' models/gemini-3.5-transcribe-live ');
    expect(choices.map((m) => m.id)).toEqual(['gemini-3.5-transcribe-live', 'gemini-3.8-live']);
    expect(choices[0].displayName).toBe('Gemini 3.5 Transcribe Live');
  });

  it('marks only transcription models as caption models', () => {
    expect(givesCaptions('gemini-3.5-transcribe-live')).toBe(true);
    expect(givesCaptions('gemini-3.8-live')).toBe(false);
    expect(cleanLiveModelId(' models/gemini-3.8-live ')).toBe('gemini-3.8-live');
  });
});
