import { describe, expect, it } from 'vitest';
import { getGlobalShortcutsForOs, getOsLabels } from './platform';

describe('OS-aware labels & shortcuts', () => {
  it('keeps Windows defaults unchanged', () => {
    const win = getOsLabels('windows');
    expect(win.isMac).toBe(false);
    expect(win.osBadge).toBe('Windows x64');
    expect(win.credStore).toBe('Windows Credential Manager');
    expect(win.micKey).toBe('Alt+R');
    expect(win.clickThroughKey).toBe('Alt+A');
  });

  it('maps macOS labels, Keychain, Vision OCR, and conflict-free shortcuts', () => {
    const mac = getOsLabels('macos');
    expect(mac.isMac).toBe(true);
    expect(mac.osBadge).toBe('macOS');
    expect(mac.credStore).toBe('macOS Keychain');
    expect(mac.ocrEngineName).toBe('Apple Vision OCR');
    expect(mac.pasteShortcut).toBe('Cmd+V');
    expect(mac.micKey).toBe('Ctrl+Option+R');
    expect(mac.clickThroughKey).toBe('Ctrl+Option+A');

    const shortcuts = getGlobalShortcutsForOs('macos');
    const keys = shortcuts.map((s) => s.keys);
    expect(keys).not.toContain('Alt+A');
    expect(keys).not.toContain('Alt+R');
    expect(keys).toContain('Ctrl+Option+R');
  });
});
