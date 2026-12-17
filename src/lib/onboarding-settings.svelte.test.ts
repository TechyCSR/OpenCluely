import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import Onboarding from '../windows/Onboarding.svelte';
import type { AppSettings } from './types';

function click(target: HTMLElement, label: string) {
  const button = Array.from(target.querySelectorAll('button')).find((b) =>
    b.textContent?.includes(label)
  );
  if (!button) throw new Error(`no button "${label}"`);
  button.click();
  flushSync();
}

/** Saved settings that differ from the defaults: a Custom route and auto-detected language. */
function savedSettings(): AppSettings {
  const saved = structuredClone(defaultSettings) as AppSettings;
  saved.whisperLanguage = 'auto';
  saved.routes = saved.routes.map((r) => ({
    ...r,
    enabled: r.provider === 'custom',
    baseUrl: r.provider === 'custom' ? 'http://127.0.0.1:8080/v1' : r.baseUrl,
  }));
  return saved;
}

function mountOnboarding(onFinish: (next: AppSettings) => void) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  // The onboarding window mounts with the defaults; the saved settings arrive later.
  const props = $state({
    settings: structuredClone(defaultSettings) as AppSettings,
    stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
    skipLoader: true,
    onFinish,
  });
  const instance = mount(Onboarding, { target, props });
  flushSync();
  return { target, props, instance };
}

describe('Onboarding keeps the saved settings', () => {
  it('finishes with the settings loaded after it mounted, not the defaults', () => {
    const onFinish = vi.fn();
    const { target, props, instance } = mountOnboarding(onFinish);

    props.settings = savedSettings();
    flushSync();
    click(target, 'Continue');
    click(target, 'Continue');
    click(target, 'Launch OpenCluely');

    const finished = onFinish.mock.calls[0][0] as AppSettings;
    expect(finished.onboardingCompleted).toBe(true);
    expect(finished.whisperLanguage).toBe('auto');
    expect(finished.routes.find((r) => r.enabled)?.baseUrl).toBe('http://127.0.0.1:8080/v1');

    unmount(instance);
    target.remove();
  });

  it('keeps a provider picked in the onboarding when settings load afterwards', () => {
    const onFinish = vi.fn();
    const { target, props, instance } = mountOnboarding(onFinish);

    click(target, 'Continue');
    click(target, 'Local Ollama');
    props.settings = savedSettings();
    flushSync();
    click(target, 'Continue');
    click(target, 'Launch OpenCluely');

    const finished = onFinish.mock.calls[0][0] as AppSettings;
    expect(finished.routes.filter((r) => r.enabled).map((r) => r.provider)).toEqual(['ollama']);

    unmount(instance);
    target.remove();
  });

  it('keeps an endpoint typed in the onboarding when settings load afterwards', () => {
    const onFinish = vi.fn();
    const { target, props, instance } = mountOnboarding(onFinish);

    // The saved settings already enable Custom, so no provider card is clicked.
    props.settings = savedSettings();
    flushSync();
    click(target, 'Continue');
    const model = target.querySelector('input[aria-label="Model"]') as HTMLInputElement;
    model.value = 'local-model';
    model.dispatchEvent(new Event('change', { bubbles: true }));
    flushSync();
    props.settings = savedSettings();
    flushSync();
    click(target, 'Continue');
    click(target, 'Launch OpenCluely');

    const finished = onFinish.mock.calls[0][0] as AppSettings;
    expect(finished.routes.find((r) => r.enabled)?.model).toBe('local-model');

    unmount(instance);
    target.remove();
  });
});
