import { describe, expect, it } from 'vitest';
import { renderAssistantMarkdown } from './markdown';

describe('renderAssistantMarkdown', () => {
  it('renders fenced code blocks and preserves index metadata without executing dollar math inside code', () => {
    const md = [
      'Complexity is $O(n \\log n)$.',
      '',
      '```bash',
      'echo "$HOME"',
      '```',
    ].join('\n');

    const res = renderAssistantMarkdown(md);
    expect(res.codeBlocks).toHaveLength(1);
    expect(res.codeBlocks[0]).toEqual({ language: 'bash', code: 'echo "$HOME"' });
    expect(res.html).toContain('katex');
    expect(res.html).toContain('$HOME');
    expect(res.html).toContain('data-action="type-code"');
  });

  it('escapes raw HTML tags and refuses to emit unsafe javascript anchors', () => {
    const md = '<script>alert(1)</script>\n\n[click](javascript:alert(1)) [safe](https://opencluely.dev)';
    const res = renderAssistantMarkdown(md);
    expect(res.html).not.toContain('<script>');
    expect(res.html).toContain('&lt;script&gt;');
    expect(res.html).not.toContain('href="javascript:');
    expect(res.html).toContain('href="https://opencluely.dev"');
  });

  it('strips fenced code blocks from prose html when moved to the Code Sidebar', () => {
    const md = [
      'Here is the explanation.',
      '',
      '```python',
      'def solve(x):',
      '    return x * 2',
      '```',
    ].join('\n');
    const res = renderAssistantMarkdown(md, { stripCodeBlocksToSidebar: true });
    expect(res.codeBlocks).toEqual([{ language: 'python', code: 'def solve(x):\n    return x * 2' }]);
    expect(res.html).toContain('Here is the explanation.');
    expect(res.html).not.toContain('def solve');
    expect(res.html).not.toContain('<pre');
  });

  it('does not corrupt surrounding HTML when LaTeX contains replacement pattern tokens like $& or $1', () => {
    const md = 'Before $\\text{val} = \\$& + \\$1$ After';
    const res = renderAssistantMarkdown(md);
    expect(res.html).toContain('Before');
    expect(res.html).toContain('After');
    expect(res.html).not.toContain('OPENCLUELY_MATH_TOKEN_');
    expect(res.html.match(/Before/g)?.length).toBe(1);
  });
});
