// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import type { LlmProviderId, ProviderRoute, RouteTestReport } from './types';

function mountDrawer(
  verify: (provider: LlmProviderId, key?: string) => Promise<string>,
  testRoute: (route: ProviderRoute, key?: string) => Promise<RouteTestReport>
) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onSaveKey = vi.fn();
  const onVerifyKey = vi.fn(verify);
  const onTestRoute = vi.fn(testRoute);
  const instance = mount(SettingsDrawer, {
    target,
    props: {
      settings: structuredClone(defaultSettings),
      stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
      apiKeysConfigured: { gemini: true },
      whisperModels: [],
      downloadProgress: null,
      profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
      onSave: vi.fn(),
      onSaveKey,
      onVerifyKey,
      onTestRoute,
      onDownloadWhisper: vi.fn(),
      onSaveProfile: vi.fn(),
      onClose: vi.fn(),
      onQuit: vi.fn(),
    },
  });
  flushSync();
  // The first route card is Gemini: its key field and its Test button.
  const geminiKeyInput = target.querySelector('input[type="password"]') as HTMLInputElement;
  const geminiTestButton = Array.from(target.querySelectorAll('button')).find(
    (b) => b.textContent?.trim() === 'Test'
  ) as HTMLButtonElement;
  const line = () =>
    target.querySelector('[data-testid="route-test-gemini"]')?.textContent?.trim() ?? '';
  const done = () => {
    unmount(instance);
    target.remove();
  };
  const claudeCodeTestButton = target.querySelector(
    'button[title^="Finds the claude command"]'
  ) as HTMLButtonElement;
  return { claudeCodeTestButton, onSaveKey, onVerifyKey, onTestRoute, geminiKeyInput, geminiTestButton, line, done };
}

describe('Test button in AI Models', () => {
  it('checks the key, then sends one prompt with the route model and shows the reply', async () => {
    const ui = mountDrawer(
      async () => 'Gemini key verified (HTTP 200 OK)',
      async () => ({ reply: 'OK', elapsedMs: 1234 })
    );
    ui.geminiTestButton.click();
    await vi.waitFor(() => expect(ui.line()).toContain('Chat OK'));

    expect(ui.onVerifyKey).toHaveBeenCalledTimes(1);
    expect(ui.onTestRoute).toHaveBeenCalledTimes(1);
    const [route, key] = ui.onTestRoute.mock.calls[0];
    expect(route).toMatchObject({ provider: 'gemini', model: 'gemini-2.5-flash' });
    expect(key).toBeUndefined();
    expect(ui.line()).toBe('Chat OK: gemini-2.5-flash replied "OK" in 1.2 s');
    ui.done();
  });

  it('tests the Claude Code route without a key', async () => {
    const ui = mountDrawer(
      async () => 'Found Claude Code',
      async () => ({ reply: 'OK', elapsedMs: 2000 })
    );
    ui.claudeCodeTestButton.click();
    await vi.waitFor(() => expect(ui.onTestRoute).toHaveBeenCalledTimes(1));

    expect(ui.onVerifyKey).toHaveBeenCalledWith('claude_cli', undefined, undefined);
    expect(ui.onTestRoute.mock.calls[0][0]).toMatchObject({
      provider: 'claude_cli',
      model: 'sonnet',
    });
    expect(ui.onSaveKey).not.toHaveBeenCalled();
    ui.done();
  });

  it('still tests the chat with the typed key when the key check fails, and shows the error', async () => {
    const ui = mountDrawer(
      async () => {
        throw new Error('HTTP 401 Unauthorized');
      },
      async () => {
        throw new Error(
          'Request failed (HTTP 402 Payment Required from Gemini): credits are depleted (address: https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse)'
        );
      }
    );
    ui.geminiKeyInput.value = 'typed-key-123';
    ui.geminiKeyInput.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    ui.geminiTestButton.click();
    await vi.waitFor(() => expect(ui.line()).toContain('Chat failed'));

    expect(ui.onTestRoute.mock.calls[0][1]).toBe('typed-key-123');
    expect(ui.onSaveKey).not.toHaveBeenCalled();
    expect(ui.line()).toContain('HTTP 402');
    expect(ui.line()).toContain('address: https://generativelanguage.googleapis.com/');
    ui.done();
  });
});
