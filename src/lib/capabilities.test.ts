import { describe, expect, it } from 'vitest';
import capability from '../../src-tauri/capabilities/default.json';

type Permission = string | { identifier: string };

const permissions = (capability.permissions as Permission[]).map((p) =>
  typeof p === 'string' ? p : p.identifier,
);

describe('window capability', () => {
  it('lets the windows copy text but not read the clipboard', () => {
    // The UI only copies answers and code (writeText). Nothing reads the clipboard, so no
    // window gets that permission.
    expect(permissions).toContain('clipboard-manager:allow-write-text');
    expect(permissions).not.toContain('clipboard-manager:allow-read-text');
  });
});
