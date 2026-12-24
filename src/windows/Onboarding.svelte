<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import {
    ArrowRight,
    AudioLines,
    Check,
    CheckCircle2,
    Cpu,
    Download,
    ExternalLink,
    EyeOff,
    GripHorizontal,
    Keyboard,
    KeyRound,
    Mic,
    Shield,
    Sparkles,
    Star,
  } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { clonePlain } from '../lib/clone';
  import { getOsLabels, type MacosPermissionsStatus } from '../lib/platform';
  import type { AppSettings, GitHubRepoStats, LlmProviderId, StealthStatus } from '../lib/types';

  interface Props {
    platformOs?: string;
    macosPermissions?: MacosPermissionsStatus | null;
    settings: AppSettings;
    stealth: StealthStatus;
    apiKeysConfigured?: Record<string, boolean>;
    githubStats?: GitHubRepoStats | null;
    resetTick?: number;
    skipLoader?: boolean;
    onRequestMacosPermission?: (kind: 'screen' | 'accessibility' | 'microphone') => void;
    onRefreshMacosPermissions?: () => void;
    onSaveKey?: (provider: string, key: string) => void;
    onVerifyKey?: (provider: LlmProviderId, key?: string) => Promise<string>;
    onOpenUrl?: (url: string) => void;
    onFinish: (next: AppSettings) => void;
  }

  let {
    platformOs = 'windows',
    macosPermissions = null,
    settings,
    stealth,
    apiKeysConfigured = {},
    githubStats = null,
    resetTick = 0,
    skipLoader = false,
    onRequestMacosPermission,
    onRefreshMacosPermissions,
    onSaveKey,
    onVerifyKey,
    onOpenUrl,
    onFinish,
  }: Props = $props();
  const osLabels = $derived(getOsLabels(platformOs));

  let showLoader = $state(untrack(() => !skipLoader));
  let loadProgress = $state(0);
  let step = $state(1);
  let draft = $state<AppSettings>(untrack(() => clonePlain(settings)));
  // The onboarding can mount before the saved settings load. Until the user picks a provider
  // or a model here, the draft follows them, or Finish would save the defaults over them.
  let draftEdited = false;
  let apiKeyDraft = $state('');
  let keySavedNotice = $state<string | null>(null);
  let verifyState = $state<{ ok: boolean; msg: string } | null>(null);
  let verifying = $state(false);
  let loaderInterval: ReturnType<typeof setInterval> | null = null;
  let loaderDoneTimer: ReturnType<typeof setTimeout> | null = null;
  let handledResetTick = 0;

  const activeProvider = $derived(
    (draft.routes.find((r) => r.enabled)?.provider ?? 'gemini') as LlmProviderId
  );

  const stepsMeta = [
    { id: 1, label: 'Privacy' },
    { id: 2, label: 'AI Engine' },
    { id: 3, label: 'Voice & Ready' },
  ];

  function clearLoaderTimers() {
    if (loaderInterval) {
      clearInterval(loaderInterval);
      loaderInterval = null;
    }
    if (loaderDoneTimer) {
      clearTimeout(loaderDoneTimer);
      loaderDoneTimer = null;
    }
  }

  function startLoaderSequence() {
    clearLoaderTimers();
    if (skipLoader) {
      showLoader = false;
      loadProgress = 100;
      return;
    }
    showLoader = true;
    loadProgress = 12;
    loaderInterval = setInterval(() => {
      loadProgress = Math.min(96, loadProgress + 14);
    }, 150);
    loaderDoneTimer = setTimeout(() => {
      loadProgress = 100;
      clearLoaderTimers();
      showLoader = false;
    }, 1150);
  }

  onMount(() => {
    startLoaderSequence();
  });

  onDestroy(() => {
    clearLoaderTimers();
  });

  $effect(() => {
    const latest = clonePlain(settings);
    if (!draftEdited) draft = latest;
  });

  $effect(() => {
    if (resetTick > handledResetTick) {
      handledResetTick = resetTick;
      step = 1;
      draft = clonePlain(settings);
      draftEdited = false;
      apiKeyDraft = '';
      keySavedNotice = null;
      verifyState = null;
      startLoaderSequence();
    }
  });

  function skipIntroLoader() {
    clearLoaderTimers();
    loadProgress = 100;
    showLoader = false;
  }

  function saveInlineKey() {
    const trimmed = apiKeyDraft.trim();
    if (!trimmed || !onSaveKey) return;
    onSaveKey(activeProvider, trimmed);
    apiKeyDraft = '';
    verifyState = null;
    keySavedNotice = `Saved ${activeProvider.toUpperCase()} key to ${osLabels.credStore}`;
    setTimeout(() => {
      keySavedNotice = null;
    }, 3000);
  }

  async function testInlineKey() {
    if (!onVerifyKey) return;
    const targetProvider = activeProvider;
    const typed = apiKeyDraft.trim() || undefined;
    verifying = true;
    verifyState = null;
    try {
      const msg = await onVerifyKey(targetProvider, typed);
      if (typed && onSaveKey) {
        onSaveKey(targetProvider, typed);
        if (activeProvider === targetProvider) {
          apiKeyDraft = '';
        }
      }
      if (activeProvider === targetProvider) {
        verifyState = { ok: true, msg };
      }
    } catch (err) {
      if (activeProvider === targetProvider) {
        verifyState = { ok: false, msg: err instanceof Error ? err.message : String(err) };
      }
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
  <div
    class="hud-surface opaque-mode relative w-full h-full rounded-2xl overflow-hidden flex flex-col justify-between text-slate-100 border border-white/15 shadow-2xl"
    style="background: #0d1118;"
  >
    <!-- Subtle designer ambient aura -->
    <div
      class="pointer-events-none absolute -top-24 -left-20 h-60 w-60 rounded-full bg-emerald-500/15 blur-3xl"
    ></div>
    <div
      class="pointer-events-none absolute -bottom-24 -right-16 h-56 w-56 rounded-full bg-cyan-500/12 blur-3xl"
    ></div>

    {#if showLoader}
      <!-- @OpenCluely Brand Splash Loader -->
      <div class="relative z-10 flex-1 flex flex-col justify-between p-6">
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          onmousedown={handleDragRegionMouseDown}
          class="flex items-center justify-between select-none cursor-grab active:cursor-grabbing"
        >
          <div class="inline-flex items-center gap-1.5 text-[11px] font-mono text-slate-400 pointer-events-none">
            <GripHorizontal class="w-3.5 h-3.5 text-slate-500" />
            <span>@OpenCluely V2</span>
          </div>
          <button
            type="button"
            onclick={skipIntroLoader}
            class="text-[11px] font-medium text-slate-400 hover:text-emerald-300 transition-colors cursor-pointer"
          >
            Skip →
          </button>
        </div>

        <div class="flex flex-col items-center justify-center text-center space-y-5 my-auto">
          <div class="relative flex items-center justify-center">
            <div class="absolute h-24 w-24 rounded-3xl bg-emerald-500/20 blur-xl animate-pulse"></div>
            <div class="relative h-20 w-20 rounded-2xl border border-emerald-400/40 bg-gradient-to-br from-emerald-500/25 via-slate-900/90 to-cyan-500/20 flex items-center justify-center shadow-lg shadow-emerald-950/50">
              <Sparkles class="w-9 h-9 text-emerald-300 led-pulse" />
            </div>
          </div>

          <div class="space-y-1.5">
            <div class="inline-flex items-center gap-1.5 rounded-full border border-emerald-400/30 bg-emerald-500/10 px-3 py-0.5 text-[11px] font-mono text-emerald-200">
              <span class="h-1.5 w-1.5 rounded-full bg-emerald-400 led-pulse"></span>
              <span>@OpenCluely V2</span>
            </div>
            <h1 class="text-xl font-semibold tracking-tight text-white">
              Initializing Invisible Copilot
            </h1>
            <p class="text-xs text-slate-400 max-w-xs mx-auto">
              {loadProgress < 50
                ? 'Enabling screen-share invisibility & non-focus lock...'
                : loadProgress < 90
                  ? 'Preparing local OCR, voice engine & Code Sidebar...'
                  : 'Workspace ready'}
            </p>
          </div>

          <div class="w-64 space-y-1.5">
            <div class="h-1.5 w-full rounded-full bg-white/10 overflow-hidden">
              <div
                class="h-full rounded-full bg-gradient-to-r from-emerald-400 via-teal-300 to-cyan-400 transition-all duration-150"
                style={`width: ${loadProgress}%`}
              ></div>
            </div>
            <div class="text-[10px] font-mono text-slate-500">
              Loading @OpenCluely · {loadProgress}%
            </div>
          </div>

          {#if githubStats}
            <button
              type="button"
              onclick={() => onOpenUrl?.(githubStats.repoUrl)}
              class="inline-flex items-center gap-3 rounded-full border border-white/10 bg-white/[0.04] hover:bg-white/[0.08] px-3 py-1 text-[10px] font-mono text-slate-300 transition-colors cursor-pointer"
            >
              <span class="inline-flex items-center gap-1 text-amber-300">
                <Star class="w-3 h-3 fill-amber-300" />
                {githubStats.stars.toLocaleString()} stars
              </span>
              <span class="text-slate-600">·</span>
              <span class="inline-flex items-center gap-1 text-emerald-300">
                <Download class="w-3 h-3" />
                {githubStats.downloads.toLocaleString()} downloads
              </span>
            </button>
          {/if}
        </div>

        <div class="flex items-center justify-center gap-4 text-[10px] text-slate-500">
          <button
            type="button"
            onclick={() => onOpenUrl?.('https://techycsr.dev')}
            class="hover:text-emerald-300 transition-colors cursor-pointer"
          >
            @TechyCSR
          </button>
          <span>·</span>
          <button
            type="button"
            onclick={() => onOpenUrl?.('https://x.com/OpenCluely')}
            class="hover:text-emerald-300 transition-colors cursor-pointer"
          >
            X @OpenCluely
          </button>
        </div>
      </div>
    {:else}
      <!-- Designer Onboarding Steps -->
      <div class="relative z-10 flex-1 flex flex-col justify-between p-6 min-h-0">
        <div class="space-y-4">
          <!-- Top Bar & Interactive Stepper -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            onmousedown={handleDragRegionMouseDown}
            class="flex items-center justify-between pb-3 border-b border-white/10 select-none cursor-grab active:cursor-grabbing gap-3"
          >
            <div class="flex items-center gap-2 pointer-events-none shrink-0">
              <GripHorizontal class="w-3.5 h-3.5 text-slate-500" />
              <div class="h-6 w-6 rounded-lg bg-emerald-500/20 border border-emerald-400/35 flex items-center justify-center">
                <Sparkles class="w-3.5 h-3.5 text-emerald-300" />
              </div>
              <div>
                <div class="text-xs font-semibold tracking-wide text-white leading-tight">@OpenCluely V2</div>
                <div class="text-[9px] font-mono text-slate-400 leading-tight">First-Time Setup</div>
              </div>
            </div>

            <div class="flex items-center gap-1.5">
              {#each stepsMeta as item (item.id)}
                <button
                  type="button"
                  onclick={() => {
                    if (item.id <= step) step = item.id;
                  }}
                  class="inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[10px] font-medium transition-colors cursor-pointer {step === item.id
                    ? 'bg-emerald-500/20 text-emerald-200 border border-emerald-400/40'
                    : step > item.id
                      ? 'bg-white/10 text-emerald-300 hover:bg-white/15'
                      : 'bg-white/[0.03] text-slate-500'}"
                >
                  {#if step > item.id}
                    <Check class="w-2.5 h-2.5" />
                  {:else}
                    <span class="font-mono">{item.id}</span>
                  {/if}
                  <span>{item.label}</span>
                </button>
              {/each}
            </div>
          </div>

          {#if step === 1}
            <div class="space-y-3.5">
              <div class="rounded-2xl border border-emerald-400/20 bg-gradient-to-br from-emerald-500/12 via-white/[0.02] to-cyan-500/10 p-4 space-y-2.5">
                <div class="flex items-center justify-between gap-2 flex-wrap">
                  <div class="inline-flex items-center gap-1.5 rounded-full bg-emerald-500/20 px-2.5 py-0.5 text-[10px] font-medium text-emerald-200">
                    <Shield class="w-3 h-3" />
                    <span>Invisible on Screen Share</span>
                  </div>

                  <button
                    type="button"
                    onclick={() => onOpenUrl?.(githubStats?.repoUrl ?? 'https://github.com/TechyCSR/OpenCluely')}
                    class="inline-flex items-center gap-2 rounded-full border border-white/15 bg-black/35 hover:bg-black/55 px-2.5 py-0.5 text-[10px] font-mono transition-colors cursor-pointer"
                    title="Open TechyCSR/OpenCluely on GitHub"
                  >
                    <span class="inline-flex items-center gap-1 text-amber-300">
                      <Star class="w-3 h-3 fill-amber-300" />
                      {githubStats ? githubStats.stars.toLocaleString() : 'GitHub'}
                    </span>
                    {#if githubStats}
                      <span class="text-slate-600">·</span>
                      <span class="inline-flex items-center gap-1 text-emerald-300">
                        <Download class="w-3 h-3" />
                        {githubStats.downloads.toLocaleString()}
                      </span>
                    {/if}
                    <ExternalLink class="w-2.5 h-2.5 text-slate-400" />
                  </button>
                </div>

                <h1 class="text-lg font-semibold text-white">Undetectable AI Copilot Built for Live Screens</h1>
                <p class="text-xs text-slate-300 leading-relaxed">
                  Zero accounts, zero telemetry. OpenCluely hides from Zoom, Teams, Meet, Discord & OBS, hears audio invisibly offline, and types clean code without touching your clipboard.
                </p>
              </div>

              <div class="grid grid-cols-3 gap-2.5">
                <div class="rounded-xl border border-cyan-400/20 bg-cyan-500/[0.05] p-3 space-y-1.5">
                  <AudioLines class="w-4 h-4 text-cyan-300" />
                  <div class="text-[11px] font-semibold text-slate-100">Invisible Audio Input</div>
                  <div class="text-[10px] text-slate-400 leading-snug">Silent mic + speaker loopback capture offline via Whisper with zero cloud keys.</div>
                </div>
                <div class="rounded-xl border border-emerald-400/20 bg-emerald-500/[0.05] p-3 space-y-1.5">
                  <EyeOff class="w-4 h-4 text-emerald-300" />
                  <div class="text-[11px] font-semibold text-slate-100">Stealth Screen & Focus</div>
                  <div class="text-[10px] text-slate-400 leading-snug">Hidden on recordings; clicking controls never triggers browser tab-switch alerts.</div>
                </div>
                <div class="rounded-xl border border-violet-400/20 bg-violet-500/[0.05] p-3 space-y-1.5">
                  <Keyboard class="w-4 h-4 text-violet-300" />
                  <div class="text-[11px] font-semibold text-slate-100">Snip & Code Auto-Type</div>
                  <div class="text-[10px] text-slate-400 leading-snug">Instant screen/area OCR, clean Code Sidebar & Play/Pause humanized typing.</div>
                </div>
              </div>

              <div class="rounded-xl border border-emerald-400/25 bg-black/30 px-3.5 py-2.5 text-xs flex items-center justify-between">
                <span class="text-slate-200">{stealth.summary}</span>
                <span class="inline-flex items-center gap-1 text-[10px] font-mono text-emerald-300 shrink-0">
                  <CheckCircle2 class="w-3.5 h-3.5" /> Protected
                </span>
              </div>
            </div>
          {:else if step === 2}
            <div class="space-y-3.5">
              <div class="flex items-start justify-between gap-3">
                <div>
                  <h1 class="text-lg font-semibold text-white">Connect Your AI Engine</h1>
                  <p class="text-xs text-slate-400 mt-0.5">
                    Pick a default provider & paste your key, or switch anytime among 8 providers in Settings (<kbd class="font-mono text-slate-200">{osLabels.settingsKey}</kbd>).
                  </p>
                </div>
                <div class="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-emerald-500/15 border border-emerald-400/30">
                  <Cpu class="w-4 h-4 text-emerald-300" />
                </div>
              </div>

              <div class="grid grid-cols-2 gap-2">
                {#each [
                  { id: 'gemini', title: 'Google Gemini', sub: 'Fastest multimodal · Free tier' },
                  { id: 'groq', title: 'Groq', sub: 'Ultra-low latency Llama / Whisper' },
                  { id: 'openrouter', title: 'OpenRouter', sub: 'All models via single key' },
                  { id: 'claude_cli', title: 'Claude Code', sub: 'Your local claude login · No API key' },
                  { id: 'ollama', title: 'Local Ollama', sub: '100% offline · No API key' },
                ] as item (item.id)}
                  <button
                    type="button"
                    onclick={() => {
                      draftEdited = true;
                      draft.routes = draft.routes.map((r) => ({
                        ...r,
                        enabled: r.provider === item.id,
                      }));
                      apiKeyDraft = '';
                      keySavedNotice = null;
                      verifyState = null;
                    }}
                    class="rounded-xl border p-3 text-left text-xs transition-all cursor-pointer {draft.routes.find((r) => r.provider === item.id)?.enabled
                      ? 'border-emerald-400/55 bg-emerald-500/15 text-emerald-100 shadow-sm shadow-emerald-950/40'
                      : 'border-white/10 bg-white/[0.03] text-slate-300 hover:bg-white/[0.07]'}"
                  >
                    <div class="flex items-center justify-between gap-2">
                      <span class="font-semibold">{item.title}</span>
                      {#if apiKeysConfigured[item.id]}
                        <span class="inline-flex items-center gap-0.5 rounded-full bg-emerald-500/20 px-1.5 py-0.5 text-[9px] font-mono text-emerald-200">
                          <Check class="w-2.5 h-2.5" /> Saved
                        </span>
                      {/if}
                    </div>
                    <div class="text-[10px] text-slate-400 mt-1">{item.sub}</div>
                  </button>
                {/each}
              </div>

              {#if activeProvider === 'ollama'}
                <div class="rounded-xl border border-white/10 bg-black/30 px-3.5 py-3 text-[11px] text-slate-300">
                  No API key needed. Connects directly to local Ollama at <span class="font-mono text-emerald-300">http://127.0.0.1:11434</span>.
                </div>
              {:else if activeProvider === 'claude_cli'}
                <div class="rounded-xl border border-white/10 bg-black/30 px-3.5 py-3 text-[11px] text-slate-300">
                  No API key needed. Runs <span class="font-mono text-emerald-300">claude -p</span> on this computer with your Claude Code login.
                </div>
              {:else}
                <div class="rounded-xl border border-white/10 bg-black/30 p-3.5 space-y-2">
                  <div class="flex items-center justify-between text-[11px]">
                    <span class="inline-flex items-center gap-1.5 font-medium text-slate-200 capitalize">
                      <KeyRound class="w-3.5 h-3.5 text-emerald-300" />
                      {activeProvider} API Key
                    </span>
                    {#if apiKeysConfigured[activeProvider]}
                      <span class="text-[10px] font-mono text-emerald-300">Key Stored Securely</span>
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
                      class="flex-1 rounded-lg border border-white/10 bg-black/50 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50 select-text"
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
                      Stored locally in {osLabels.credStore} · Starts with <span class="font-mono text-slate-300">AIza...</span>
                    {:else if activeProvider === 'groq'}
                      Stored locally in {osLabels.credStore} · Starts with <span class="font-mono text-slate-300">gsk_...</span>
                    {:else if activeProvider === 'openrouter'}
                      Stored locally in {osLabels.credStore} · Starts with <span class="font-mono text-slate-300">sk-or-...</span>
                    {:else}
                      Stored locally in {osLabels.credStore} · Optional URL & extra options in Settings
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
            <div class="space-y-3.5">
              <div class="flex items-start justify-between gap-3">
                <div>
                  <h1 class="text-lg font-semibold text-white">Offline Voice & Quick Shortcuts</h1>
                  <p class="text-xs text-slate-400 mt-0.5">
                    Pick your private offline speech model (no cloud key needed). Download or switch models anytime in Settings.
                  </p>
                </div>
                <div class="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-cyan-500/15 border border-cyan-400/30">
                  <Mic class="w-4 h-4 text-cyan-300" />
                </div>
              </div>

              <div class="space-y-2">
                {#each [
                  { id: 'base.en.q5_1', title: 'Base English · Instant (~60 MB)', desc: 'Fastest startup and low memory usage on laptops.' },
                  { id: 'small.q5_0', title: 'Small Multilingual · Recommended (~190 MB)', desc: 'Great accuracy for technical terms & interviews.' },
                ] as model (model.id)}
                  <button
                    type="button"
                    onclick={() => {
                      draftEdited = true;
                      draft.whisperModel = model.id as AppSettings['whisperModel'];
                    }}
                    class="w-full rounded-xl border p-3 text-left text-xs transition-all cursor-pointer flex items-center justify-between gap-3 {draft.whisperModel === model.id
                      ? 'border-cyan-400/55 bg-cyan-500/15 text-cyan-100'
                      : 'border-white/10 bg-white/[0.03] text-slate-300 hover:bg-white/[0.07]'}"
                  >
                    <div>
                      <div class="font-semibold">{model.title}</div>
                      <div class="text-[10px] text-slate-400 mt-0.5">{model.desc}</div>
                    </div>
                    {#if draft.whisperModel === model.id}
                      <CheckCircle2 class="w-4 h-4 text-cyan-300 shrink-0" />
                    {/if}
                  </button>
                {/each}
              </div>

              <div class="rounded-xl border border-white/10 bg-black/30 p-3 grid grid-cols-2 gap-x-4 gap-y-1.5 text-[10px]">
                <div class="flex items-center justify-between">
                  <span class="text-slate-400">Whole Screen</span>
                  <kbd class="font-mono px-1.5 py-0.5 rounded bg-white/10 text-emerald-200">{osLabels.snapKey}</kbd>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-slate-400">Select Area</span>
                  <kbd class="font-mono px-1.5 py-0.5 rounded bg-white/10 text-emerald-200">{osLabels.snipKey}</kbd>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-slate-400">Listen Audio</span>
                  <kbd class="font-mono px-1.5 py-0.5 rounded bg-white/10 text-cyan-200">{osLabels.micKey}</kbd>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-slate-400">Settings</span>
                  <kbd class="font-mono px-1.5 py-0.5 rounded bg-white/10 text-slate-200">{osLabels.settingsKey}</kbd>
                </div>
              </div>

              {#if osLabels.isMac && macosPermissions}
                <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3 space-y-2 text-[10px]">
                  <div class="flex items-center justify-between">
                    <span class="font-semibold text-slate-200">macOS Permissions Required for Full Features</span>
                    {#if onRefreshMacosPermissions}
                      <button
                        type="button"
                        onclick={() => onRefreshMacosPermissions?.()}
                        class="text-cyan-300 hover:underline cursor-pointer"
                      >
                        Refresh
                      </button>
                    {/if}
                  </div>
                  <div class="grid grid-cols-3 gap-2">
                    <div class="rounded-lg border border-white/10 bg-black/30 p-2 flex flex-col gap-1">
                      <span class="text-slate-300 font-medium">Screen & Audio</span>
                      <span class="{macosPermissions.screenRecording ? 'text-emerald-300' : 'text-amber-300'}">
                        {macosPermissions.screenRecording ? 'Granted' : 'Needs Access'}
                      </span>
                      {#if !macosPermissions.screenRecording && onRequestMacosPermission}
                        <button type="button" onclick={() => onRequestMacosPermission?.('screen')} class="text-left text-cyan-300 hover:underline cursor-pointer">Open Settings</button>
                      {/if}
                    </div>
                    <div class="rounded-lg border border-white/10 bg-black/30 p-2 flex flex-col gap-1">
                      <span class="text-slate-300 font-medium">Microphone</span>
                      <span class="{macosPermissions.microphone === 'granted' ? 'text-emerald-300' : 'text-amber-300'}">
                        {macosPermissions.microphone === 'granted' ? 'Granted' : 'Prompt on Use'}
                      </span>
                      {#if macosPermissions.microphone !== 'granted' && onRequestMacosPermission}
                        <button type="button" onclick={() => onRequestMacosPermission?.('microphone')} class="text-left text-cyan-300 hover:underline cursor-pointer">Open Settings</button>
                      {/if}
                    </div>
                    <div class="rounded-lg border border-white/10 bg-black/30 p-2 flex flex-col gap-1">
                      <span class="text-slate-300 font-medium">Accessibility</span>
                      <span class="{macosPermissions.accessibility ? 'text-emerald-300' : 'text-slate-400'}">
                        {macosPermissions.accessibility ? 'Granted' : 'Optional (Auto-Type)'}
                      </span>
                      {#if !macosPermissions.accessibility && onRequestMacosPermission}
                        <button type="button" onclick={() => onRequestMacosPermission?.('accessibility')} class="text-left text-cyan-300 hover:underline cursor-pointer">Open Settings</button>
                      {/if}
                    </div>
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        </div>

        <!-- Bottom Nav & Links -->
        <div class="flex items-center justify-between pt-3.5 border-t border-white/10 shrink-0">
          <div class="flex items-center gap-3">
            <button
              type="button"
              disabled={step === 1}
              onclick={() => (step = Math.max(1, step - 1))}
              class="rounded-lg px-2.5 py-1.5 text-xs text-slate-400 hover:text-white disabled:opacity-0 cursor-pointer"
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
              class="inline-flex items-center gap-1.5 rounded-xl bg-emerald-500/25 hover:bg-emerald-500/35 border border-emerald-400/40 px-4 py-1.5 text-xs font-medium text-emerald-100 transition-colors cursor-pointer"
            >
              Continue <ArrowRight class="w-3.5 h-3.5" />
            </button>
          {:else}
            <button
              type="button"
              onclick={finish}
              class="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-emerald-500 to-teal-400 hover:from-emerald-400 hover:to-teal-300 px-4 py-1.5 text-xs font-semibold text-slate-950 transition-all cursor-pointer shadow-sm shadow-emerald-950/50"
            >
              Launch OpenCluely <ArrowRight class="w-3.5 h-3.5" />
            </button>
          {/if}
        </div>
      </div>
    {/if}
  </div>
</div>
