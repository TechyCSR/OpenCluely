// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import ModelPicker from '../components/ModelPicker.svelte';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';
import type { AppSettings } from './types';

const GROQ_MODELS = ['llama-3.1-8b-instant', 'moonshotai/kimi-k2-instruct', 'openai/gpt-oss-120b'];

function mountPicker(value: string, load: () => Promise<string[]>) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onChange = vi.fn();
  const loadModels = vi.fn(load);
  const instance = mount(ModelPicker, {
    target,
    props: { value, providerName: 'Groq', loadModels, onChange },
  });
  flushSync();
  const input = target.querySelector('input') as HTMLInputElement;
  const openButton = target.querySelector('button') as HTMLButtonElement;
  const options = () =>
    Array.from(target.querySelectorAll<HTMLButtonElement>('[role="option"]')).map((o) =>
      o.textContent?.trim()
    );
  const listText = () => target.querySelector('[role="listbox"]')?.textContent?.trim() ?? '';
  const warning = () =>
    target.querySelector('[data-testid="model-not-listed"]')?.textContent?.trim() ?? '';
  const done = () => {
    unmount(instance);
    target.remove();
  };
  return { target, input, openButton, onChange, loadModels, options, listText, warning, done };
}

describe('Model picker of an AI route', () => {
  it('loads the list once, filters by the typed text, and saves the picked model', async () => {
    const ui = mountPicker('openai/gpt-oss-120b', async () => GROQ_MODELS);
    ui.openButton.click();
    await vi.waitFor(() => expect(ui.options()).toEqual(GROQ_MODELS));
    expect(ui.warning()).toBe('');

    ui.input.value = 'kimi';
    ui.input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    expect(ui.options()).toEqual(['moonshotai/kimi-k2-instruct']);

    const kimi = ui.target.querySelector<HTMLButtonElement>('[role="option"]') as HTMLButtonElement;
    kimi.click();
    flushSync();
    expect(ui.onChange).toHaveBeenCalledWith('moonshotai/kimi-k2-instruct');
    expect(ui.target.querySelector('[role="listbox"]')).toBeNull();

    ui.openButton.click();
    flushSync();
    expect(ui.loadModels).toHaveBeenCalledTimes(1);
    ui.done();
  });

  it('warns when the saved model is not in the list, and keeps it', async () => {
    const ui = mountPicker('llama-3.3-70b-versatile', async () => GROQ_MODELS);
    ui.openButton.click();
    await vi.waitFor(() => expect(ui.options()).toHaveLength(3));
    expect(ui.warning()).toContain('llama-3.3-70b-versatile is not in the model list of Groq');
    expect(ui.onChange).not.toHaveBeenCalled();
    ui.done();
  });

  it('shows why the list did not load, tries again on the next open, and still takes a typed id', async () => {
    let calls = 0;
    const ui = mountPicker('openai/gpt-oss-120b', async () => {
      calls += 1;
      if (calls === 1) throw new Error('HTTP 401 Unauthorized: invalid key');
      return GROQ_MODELS;
    });
    ui.openButton.click();
    await vi.waitFor(() => expect(ui.listText()).toContain('HTTP 401 Unauthorized'));
    ui.openButton.click();
    flushSync();
    ui.openButton.click();
    await vi.waitFor(() => expect(ui.options()).toHaveLength(3));
    expect(ui.loadModels).toHaveBeenCalledTimes(2);

    ui.input.value = '  my-own-model  ';
    ui.input.dispatchEvent(new Event('change', { bubbles: true }));
    expect(ui.onChange).toHaveBeenCalledWith('my-own-model');
    ui.input.value = '   ';
    ui.input.dispatchEvent(new Event('change', { bubbles: true }));
    expect(ui.onChange).toHaveBeenCalledTimes(1);
    expect(ui.input.value).toBe('openai/gpt-oss-120b');
    ui.done();
  });

  it('Settings loads the list for the route provider and saves the picked model in that route', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onSave = vi.fn();
    const onListModels = vi.fn(async () => ['gemini-2.5-flash', 'gemini-2.5-pro']);
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings) as AppSettings,
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        apiKeysConfigured: { gemini: true },
        whisperModels: [],
        downloadProgress: null,
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        onSave,
        onSaveKey: vi.fn(),
        onListModels,
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();
    const geminiOpen = target.querySelector(
      'button[aria-label="Models that Google Gemini lists"]'
    ) as HTMLButtonElement;
    geminiOpen.click();
    await vi.waitFor(() => expect(target.querySelectorAll('[role="option"]')).toHaveLength(2));
    expect(onListModels).toHaveBeenCalledWith('gemini', undefined, undefined);

    const pro = Array.from(target.querySelectorAll<HTMLButtonElement>('[role="option"]')).find(
      (o) => o.textContent?.trim() === 'gemini-2.5-pro'
    ) as HTMLButtonElement;
    pro.click();
    flushSync();
    const saved = onSave.mock.calls.at(-1)?.[0] as AppSettings;
    expect(saved.routes.find((r) => r.provider === 'gemini')?.model).toBe('gemini-2.5-pro');
    unmount(instance);
    target.remove();
  });

  it('prevents mousedown focus loss on options, restores input on Escape, and ignores stale fetches', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const onChange = vi.fn();
    const loadModels = vi.fn(() => Promise.resolve(GROQ_MODELS));
    const instance = mount(ModelPicker, {
      target,
      props: { value: 'openai/gpt-oss-120b', providerName: 'Groq', loadModels, onChange },
    });
    flushSync();

    const input = target.querySelector('input') as HTMLInputElement;
    const openButton = target.querySelector('button') as HTMLButtonElement;

    // Escape after typing filter text restores value and closes menu
    openButton.click();
    flushSync();
    input.value = 'kimi';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();
    expect(input.value).toBe('openai/gpt-oss-120b');
    expect(target.querySelector('[role="listbox"]')).toBeNull();
    expect(onChange).not.toHaveBeenCalled();

    // Cleanup direct ModelPicker test
    unmount(instance);
    target.remove();

    // Changing route Base URL in Settings mid-fetch discards stale model list results
    let staleResolve!: (models: string[]) => void;
    let ollamaCalls = 0;
    const settingsTarget = document.createElement('div');
    document.body.appendChild(settingsTarget);
    const settingsCopy = structuredClone(defaultSettings) as AppSettings;
    const customListModels = vi.fn((provider: string) => {
      if (provider !== 'ollama') return Promise.resolve([]);
      ollamaCalls += 1;
      if (ollamaCalls === 1) {
        return new Promise<string[]>((resolve) => {
          staleResolve = resolve;
        });
      }
      return Promise.resolve(['fresh-model']);
    });
    const drawer = mount(SettingsDrawer, {
      target: settingsTarget,
      props: {
        settings: settingsCopy,
        stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
        apiKeysConfigured: {},
        whisperModels: [],
        downloadProgress: null,
        profile: { resumeSummary: '', targetRole: '', jobDescription: '' },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onListModels: customListModels,
        onDownloadWhisper: vi.fn(),
        onSaveProfile: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const ollamaOpen = settingsTarget.querySelector(
      'button[aria-label="Models that Ollama (Local) lists"]'
    ) as HTMLButtonElement;
    ollamaOpen.click();
    flushSync();

    // Update Ollama Base URL input while first fetch is still pending -> invalidates stale fetch
    const ollamaUrlInput = Array.from(
      settingsTarget.querySelectorAll<HTMLInputElement>('input[placeholder="Base URL"]')
    )[0] as HTMLInputElement;
    ollamaUrlInput.value = 'http://127.0.0.1:11435';
    ollamaUrlInput.dispatchEvent(new Event('change', { bubbles: true }));
    flushSync();

    // Re-open with new Base URL -> second fetch resolves to fresh-model
    ollamaOpen.click();
    await vi.waitFor(() =>
      expect(
        Array.from(settingsTarget.querySelectorAll('[role="option"]')).map((o) =>
          o.textContent?.trim()
        )
      ).toEqual(['fresh-model'])
    );

    // Late resolution of first request must not overwrite fresh-model
    staleResolve(['stale-model']);
    await Promise.resolve();
    flushSync();
    expect(
      Array.from(settingsTarget.querySelectorAll('[role="option"]')).map((o) =>
        o.textContent?.trim()
      )
    ).toEqual(['fresh-model']);

    const option = settingsTarget.querySelector('[role="option"]') as HTMLButtonElement;
    const mousedown = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    option.dispatchEvent(mousedown);
    expect(mousedown.defaultPrevented).toBe(true);

    unmount(drawer);
    settingsTarget.remove();
  });
});
