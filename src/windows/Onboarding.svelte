<script lang="ts">
  import { untrack } from 'svelte';
  import { ArrowRight, Check, CheckCircle2, Cpu, GripHorizontal, KeyRound, Mic, Shield } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { clonePlain } from '../lib/clone';
  import type { AppSettings, LlmProviderId, StealthStatus } from '../lib/types';

  interface Props {
    settings: AppSettings;
    stealth: StealthStatus;
    apiKeysConfigured?: Record<string, boolean>;
    onSaveKey?: (provider: string, key: string) => void;
    onVerifyKey?: (provider: LlmProviderId, key?: string) => Promise<string>;
    onOpenUrl?: (url: string) => void;
    onFinish: (next: AppSettings) => void;
  }

  let {
    settings,
    stealth,
    apiKeysConfigured = {},
    onSaveKey,
    onVerifyKey,
    onOpenUrl,
    onFinish,
  }: Props = $props();

  let step = $state(1);
  let draft = $state<AppSettings>(untrack(() => clonePlain(settings)));
  let apiKeyDraft = $state('');
  let keySavedNotice = $state<string | null>(null);
  let verifyState = $state<{ ok: boolean; msg: string } | null>(null);
  let verifying = $state(false);

  const activeProvider = $derived(
    (draft.routes.find((r) => r.enabled)?.provider ?? 'gemini') as LlmProviderId
  );

  function saveInlineKey() {
    const trimmed = apiKeyDraft.trim();
    if (!trimmed || !onSaveKey) return;
    onSaveKey(activeProvider, trimmed);
    apiKeyDraft = '';
    verifyState = null;
    keySavedNotice = `Saved ${activeProvider.toUpperCase()} key to Windows Credential Manager`;
    setTimeout(() => {
      keySavedNotice = null;
    }, 3000);
  }

  async function testInlineKey() {
    if (!onVerifyKey) return;
    verifying = true;
    verifyState = null;
    try {
      const msg = await onVerifyKey(activeProvider, apiKeyDraft.trim() || undefined);
      verifyState = { ok: true, msg };
    } catch (err) {
      verifyState = { ok: false, msg: err instanceof Error ? err.message : String(err) };
    } finally {
      verifying = false;
    }
  }

  function finish() {
    draft.onboardingCompleted = true;
    onFinish(clonePlain(draft));
  }
</script>

<div class="w-full h-full p-2">
  <div class="hud-surface w-full h-full rounded-2xl p-6 flex flex-col justify-between text-slate-100">
    <div>
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        onmousedown={handleDragRegionMouseDown}
        class="flex items-center justify-between mb-6 pb-2 border-b border-white/10 select-none cursor-grab active:cursor-grabbing"
      >
        <div class="flex items-center gap-2 pointer-events-none">
          <GripHorizontal class="w-3.5 h-3.5 text-slate-500" />
          <span class="h-2.5 w-2.5 rounded-full bg-emerald-400 led-pulse"></span>
          <span class="text-xs font-semibold tracking-wide">OpenCluely v2</span>
        </div>
        <span class="text-[11px] font-mono text-slate-400 pointer-events-none">Step {step} / 3</span>
      </div>

      {#if step === 1}
        <div class="space-y-4">
          <div class="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-emerald-500/15 border border-emerald-400/30">
            <Shield class="w-5 h-5 text-emerald-300" />
          </div>
          <h1 class="text-lg font-semibold">Invisible on Screen Share</h1>
          <p class="text-xs text-slate-400 leading-relaxed">
            100% private with zero accounts or tracking. OpenCluely stays invisible on Zoom, Teams, Meet, Discord & OBS, and never steals keyboard focus from your editor or browser.
          </p>
          <div class="rounded-xl border border-white/10 bg-white/[0.04] p-3 text-xs flex items-center justify-between">
            <span class="text-slate-300">{stealth.summary}</span>
            <CheckCircle2 class="w-4 h-4 text-emerald-400 shrink-0" />
          </div>
        </div>
      {:else if step === 2}
        <div class="space-y-4">
          <div class="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-emerald-500/15 border border-emerald-400/30">
            <Cpu class="w-5 h-5 text-emerald-300" />
          </div>
          <h1 class="text-lg font-semibold">Connect Primary AI Route</h1>
          <p class="text-xs text-slate-400">
            Choose Google Gemini, Groq, OpenRouter, or local Ollama, then paste your API key below or manage all 7 providers any time in Settings (<kbd class="font-mono text-slate-200">Ctrl+,</kbd>).
          </p>
          <div class="grid grid-cols-2 gap-2">
            {#each ['gemini', 'groq', 'openrouter', 'ollama'] as p (p)}
              <button
                type="button"
                onclick={() => {
                  draft.routes = draft.routes.map((r) => ({
                    ...r,
                    enabled: r.provider === p,
                  }));
                  keySavedNotice = null;
                }}
                class="rounded-xl border p-3 text-left text-xs transition-colors cursor-pointer {draft.routes.find((r) => r.provider === p)?.enabled
                  ? 'border-emerald-400/50 bg-emerald-500/15 text-emerald-100'
                  : 'border-white/10 bg-white/[0.03] text-slate-300 hover:bg-white/[0.07]'}"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="font-medium capitalize">{p}</span>
                  {#if apiKeysConfigured[p]}
                    <span class="inline-flex items-center gap-0.5 text-[10px] font-mono text-emerald-300">
                      <Check class="w-3 h-3" /> Key
                    </span>
                  {/if}
                </div>
                <div class="text-[10px] text-slate-400 mt-0.5">
                  {p === 'ollama' ? 'Local offline model' : 'BYOK via Windows Credential Manager'}
                </div>
              </button>
            {/each}
          </div>

          {#if activeProvider === 'ollama'}
            <div class="rounded-xl border border-white/10 bg-black/25 px-3 py-2 text-[11px] text-slate-300">
              No API key required — uses local Ollama endpoint <span class="font-mono text-emerald-300">http://127.0.0.1:11434</span>.
            </div>
          {:else}
            <div class="rounded-xl border border-white/10 bg-black/25 p-3 space-y-2">
              <div class="flex items-center justify-between text-[11px]">
                <span class="inline-flex items-center gap-1.5 font-medium text-slate-200 capitalize">
                  <KeyRound class="w-3.5 h-3.5 text-emerald-300" />
                  {activeProvider} API Key
                </span>
                {#if apiKeysConfigured[activeProvider]}
                  <span class="text-[10px] font-mono text-emerald-300">Key Stored</span>
                {/if}
              </div>
              <div class="flex items-center gap-1.5">
                <input
                  type="password"
                  bind:value={apiKeyDraft}
                  onkeydown={(e) => {
                    if (e.key === 'Enter') saveInlineKey();
                  }}
                  placeholder={apiKeysConfigured[activeProvider] ? '•••••••••••• (enter new to replace)' : `Paste ${activeProvider} API key...`}
                  class="flex-1 rounded-lg border border-white/10 bg-black/45 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
                />
                <button
                  type="button"
                  disabled={!apiKeyDraft.trim()}
                  onclick={saveInlineKey}
                  class="rounded-lg bg-emerald-500/25 hover:bg-emerald-500/35 disabled:opacity-40 px-3 py-1.5 text-[11px] font-medium text-emerald-100 cursor-pointer"
                >
                  Save Key
                </button>
                {#if onVerifyKey}
                  <button
                    type="button"
                    disabled={verifying || (!apiKeyDraft.trim() && !apiKeysConfigured[activeProvider])}
                    onclick={() => void testInlineKey()}
                    class="rounded-lg bg-white/10 hover:bg-white/15 disabled:opacity-40 px-2.5 py-1.5 text-[11px] text-slate-200 cursor-pointer"
                  >
                    {verifying ? '...' : 'Test'}
                  </button>
                {/if}
              </div>
              <p class="text-[10px] text-slate-400">
                {#if activeProvider === 'gemini'}
                  Use a Google AI Studio key starting with <span class="font-mono text-slate-300">AIza...</span>
                {:else if activeProvider === 'groq'}
                  Use a Groq Console API key starting with <span class="font-mono text-slate-300">gsk_...</span>
                {:else}
                  Use an OpenRouter key starting with <span class="font-mono text-slate-300">sk-or-...</span>
                {/if}
              </p>
              {#if keySavedNotice}
                <div class="text-[10px] text-emerald-300">{keySavedNotice}</div>
              {/if}
              {#if verifyState}
                <div class="text-[10px] {verifyState.ok ? 'text-emerald-300' : 'text-rose-300'}">
                  {verifyState.msg}
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {:else}
        <div class="space-y-4">
          <div class="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-cyan-500/15 border border-cyan-400/30">
            <Mic class="w-5 h-5 text-cyan-300" />
          </div>
          <h1 class="text-lg font-semibold">Offline Voice & Speaker Transcription</h1>
          <p class="text-xs text-slate-400">
            Captures both your microphone and computer speaker audio privately on your PC — no cloud key needed.
          </p>
          <div class="space-y-2">
            {#each [
              { id: 'base.en.q5_1', title: 'base.en (~60 MB)', desc: 'Instant response on CPU laptops.' },
              { id: 'small.q5_0', title: 'small (~180 MB)', desc: 'Recommended balance of speed and technical accuracy.' },
            ] as model (model.id)}
              <button
                type="button"
                onclick={() => {
                  draft.whisperModel = model.id as AppSettings['whisperModel'];
                }}
                class="w-full rounded-xl border p-3 text-left text-xs transition-colors cursor-pointer {draft.whisperModel === model.id
                  ? 'border-cyan-400/50 bg-cyan-500/15 text-cyan-100'
                  : 'border-white/10 bg-white/[0.03] text-slate-300 hover:bg-white/[0.07]'}"
              >
                <div class="font-medium">{model.title}</div>
                <div class="text-[10px] text-slate-400">{model.desc}</div>
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </div>

    <div class="flex items-center justify-between pt-4 border-t border-white/10">
      <div class="flex items-center gap-3">
        <button
          type="button"
          disabled={step === 1}
          onclick={() => (step = Math.max(1, step - 1))}
          class="rounded-lg px-3 py-1.5 text-xs text-slate-400 hover:text-white disabled:opacity-0 cursor-pointer"
        >
          Back
        </button>
        <button
          type="button"
          onclick={() => onOpenUrl?.('https://techycsr.dev')}
          class="text-[10px] text-slate-500 hover:text-emerald-300 transition-colors cursor-pointer"
        >
          @TechyCSR
        </button>
        <button
          type="button"
          onclick={() => onOpenUrl?.('https://x.com/OpenCluely')}
          class="text-[10px] text-slate-500 hover:text-emerald-300 transition-colors cursor-pointer"
        >
          X @OpenCluely
        </button>
      </div>

      {#if step < 3}
        <button
          type="button"
          onclick={() => (step += 1)}
          class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-500/25 hover:bg-emerald-500/35 border border-emerald-400/40 px-4 py-1.5 text-xs font-medium text-emerald-100 transition-colors cursor-pointer"
        >
          Continue <ArrowRight class="w-3.5 h-3.5" />
        </button>
      {:else}
        <button
          type="button"
          onclick={finish}
          class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 px-4 py-1.5 text-xs font-semibold text-slate-950 transition-colors cursor-pointer"
        >
          Launch HUD
        </button>
      {/if}
    </div>
  </div>
</div>
