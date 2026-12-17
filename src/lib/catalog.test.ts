import { describe, expect, it } from 'vitest';
import { BUILTIN_SKILLS, findSkill, withSkillFiles } from './catalog';

describe('skill files as modes', () => {
  it('adds a file mode after the built-in ones and skips overrides of built-in ids in any case', () => {
    const skills = withSkillFiles([
      { id: 'behavioral', name: 'My STAR' },
      { id: 'DSA', name: 'DSA' },
      { id: 'Custom', name: 'Custom' },
      { id: 'job_search', name: 'Job interview' },
    ]);
    expect(skills).toHaveLength(BUILTIN_SKILLS.length + 1);
    expect(skills.find((s) => s.id === 'behavioral')?.name).toBe('Behavioral (STAR)');
    const job = findSkill('job_search', skills);
    expect(job.name).toBe('Job interview');
    expect(job.requiresCodeLanguage).toBe(false);
  });

  it('falls back to the first built-in mode for an unknown id', () => {
    expect(findSkill('gone', withSkillFiles([])).id).toBe(BUILTIN_SKILLS[0].id);
  });
});
