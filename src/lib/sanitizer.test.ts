import { describe, expect, it } from 'vitest';
import { StreamingTagFilter, stripReasoningTags } from './sanitizer';

describe('stripReasoningTags', () => {
  it('removes complete think and reasoning blocks cleanly', () => {
    const raw = '<think>\nAnalyze constraints O(n)\n</think>\n\nUse a hash map in `O(n)`.';
    expect(stripReasoningTags(raw)).toBe('Use a hash map in `O(n)`.');
  });

  it('hides unclosed trailing reasoning block during streaming', () => {
    const raw = 'First step.<reasoning>internal scratchpad still streaming';
    expect(stripReasoningTags(raw)).toBe('First step.');
  });

  it('preserves regular HTML comparisons inside code explanations', () => {
    const raw = 'If `a < b && c > d`, return true.';
    expect(stripReasoningTags(raw)).toBe('If `a < b && c > d`, return true.');
  });
});

describe('StreamingTagFilter', () => {
  it('handles 1-character split reasoning tags across SSE boundaries', () => {
    const filter = new StreamingTagFilter();
    const input = '<thought>secret chain</thought>Final answer: **42**';
    let out = '';
    for (const ch of input) {
      out += filter.push(ch);
    }
    out += filter.flush();
    expect(out).toBe('Final answer: **42**');
  });

  it('does not swallow unrelated `<` tokens when streamed character by character', () => {
    const filter = new StreamingTagFilter();
    const input = 'Check 1 < 2 and <b>bold</b>.';
    let out = '';
    for (const ch of input) {
      out += filter.push(ch);
    }
    out += filter.flush();
    expect(out).toBe('Check 1 < 2 and <b>bold</b>.');
  });
});
