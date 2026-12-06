<script lang="ts">
  import { untrack } from 'svelte';
  import {
    BookOpen,
    Check,
    Cpu,
    Download,
    Eye,
    FolderOpen,
    Info,
    Keyboard,
    Mic,
    Pause,
    Play,
    Plus,
    Power,
    RefreshCw,
    RotateCcw,
    ShieldCheck,
    Sparkles,
    Star,
    Trash2,
    X,
  } from 'lucide-svelte';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import { clonePlain } from '../lib/clone';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import {
    BUILTIN_SKILLS,
    CODING_LANGUAGES,
    DEFAULT_GEMINI_LIVE_MODEL,
    DEFAULT_LOCAL_STT_URL,
    GLOBAL_SHORTCUTS,
    PROVIDER_PRESETS,
    SPEECH_LANGUAGES,
  } from '../lib/catalog';
  import { cleanLiveModelId, givesCaptions, liveModelChoices } from '../lib/liveModels';
  import { isHttpLink } from '../lib/readiness';
  import type {
    AppSettings,
    AppUpdateState,
    CandidateProfile,
    GeminiLiveModelInfo,
    GitHubRepoStats,
    LlmProviderId,
    LogEntry,
    ModelDownloadProgress,
    StealthStatus,
    WhisperModelId,
    WhisperModelSpec,
  } from '../lib/types';

  interface Props {
    settings: AppSettings;
    stealth: StealthStatus;
    apiKeysConfigured: Record<string, boolean>;
    whisperModels: WhisperModelSpec[];
    downloadProgress: ModelDownloadProgress | null;
    profile: CandidateProfile;
    githubStats?: GitHubRepoStats | null;
    updateState?: AppUpdateState | null;
    requestedTab?: { tab: 'about'; tick: number } | null;
    logs?: LogEntry[];
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    onSave: (next: AppSettings) => void;
    onSaveKey: (provider: string, key: string) => void;
    onVerifyKey?: (provider: LlmProviderId, key?: string, baseUrl?: string) => Promise<string>;
    onDownloadWhisper: (modelId: WhisperModelId) => void;
    /** Folder that holds the offline voice models. */
    modelsFolder?: string;
    onDownloadCustomWhisper?: (url: string) => void;
    /** Adds a model file and returns its file name; throws with the reason on failure. */
    onAddWhisperFile?: (path: string) => Promise<string>;
    onOpenModelsFolder?: () => void;
    onRefreshWhisperModels?: () => void;
    /** Live API models of the stored Gemini key; throws with the reason on failure. */
    onListGeminiLiveModels?: () => Promise<GeminiLiveModelInfo[]>;
    onPauseDownload?: () => void;
    onResumeDownload?: () => void;
    onCancelDownload?: () => void;
    onCheckForUpdate?: () => void;
    onInstallUpdate?: () => void;
    onCancelUpdate?: () => void;
    onRefreshLogs?: () => void;
    onClearLogs?: () => void;
    onCopyText?: (text: string) => void;
    onOpenUrl?: (url: string) => void;
    onSaveProfile: (profile: CandidateProfile) => void;
    onResetDefaults?: () => void;
    onRestartOnboarding?: () => void;
    onClose: () => void;
    onQuit: () => void;
  }

  let {
    settings,
    stealth,
    apiKeysConfigured,
    whisperModels,
    downloadProgress,
    profile,
    githubStats = null,
    updateState = null,
    requestedTab = null,
    logs = [],
    fileDragActive = false,
    dropFeedback = null,
    onSave,
    onSaveKey,
    onVerifyKey,
    onDownloadWhisper,
    modelsFolder = '',
    onDownloadCustomWhisper,
    onAddWhisperFile,
    onOpenModelsFolder,
    onRefreshWhisperModels,
    onListGeminiLiveModels,
    onPauseDownload,
    onResumeDownload,
    onCancelDownload,
    onCheckForUpdate,
    onInstallUpdate,
    onCancelUpdate,
    onRefreshLogs,
    onClearLogs,
    onCopyText,
    onOpenUrl,
    onSaveProfile,
    onResetDefaults,
    onRestartOnboarding,
    onClose,
    onQuit,
  }: Props = $props();

  let activeTab = $state<'models' | 'voice' | 'skills' | 'stealth' | 'logs' | 'about'>('models');
  let logFilter = $state<'ALL' | 'ERROR' | 'WARN' | 'INFO'>('ALL');
  let openInfoKey = $state<string | null>(null);
  let resetBanner = $state<string | null>(null);
  let draft = $state<AppSettings>(untrack(() => clonePlain(settings)));

  // Gemini Live model list from Google. It loads when Gemini Live is the engine and a key is stored.
  let liveModels = $state<GeminiLiveModelInfo[] | null>(null);
  let liveModelsStatus = $state('');
  let liveModelsFailed = $state(false);
  let liveModelsLoading = $state(false);
  let liveModelsAsked = $state(false);
  const liveModelChoicesList = $derived(liveModelChoices(liveModels, draft.geminiLiveModel));
  const liveModelValue = $derived(
    cleanLiveModelId(draft.geminiLiveModel) || DEFAULT_GEMINI_LIVE_MODEL
  );

  async function loadLiveModels() {
    if (!onListGeminiLiveModels || liveModelsLoading) return;
    liveModelsAsked = true;
    liveModelsLoading = true;
    liveModelsFailed = false;
    liveModelsStatus = 'Getting the Live models from Google...';
    try {
      const list = await onListGeminiLiveModels();
      liveModels = list;
      const withCaptions = list.filter((m) => m.captions).length;
      liveModelsStatus = `Google lists ${list.length} Live models for your key. Models that give captions: ${withCaptions}.`;
    } catch (err) {
      liveModelsFailed = true;
      liveModelsStatus = `Could not get the model list: ${err instanceof Error ? err.message : String(err)}`;
    } finally {
      liveModelsLoading = false;
    }
  }

  $effect(() => {
    if (draft.sttEngine === 'gemini_live' && apiKeysConfigured.gemini && !liveModelsAsked) {
      untrack(() => void loadLiveModels());
    }
  });

  function handleResetDefaults() {
    onResetDefaults?.();
    resetBanner = 'All settings restored to factory defaults (API keys kept safe).';
    setTimeout(() => {
      resetBanner = null;
    }, 3500);
  }

  function toggleInfo(key: string) {
    openInfoKey = openInfoKey === key ? null : key;
  }
  let profileDraft = $state<CandidateProfile>(untrack(() => clonePlain(profile)));
  let keyInputs = $state<Record<string, string>>({});
  let keyStatus = $state<string | null>(null);
  let keyStatusError = $state(false);
  let verifyingProvider = $state<string | null>(null);
  let lastSettingsJson = '';
  let lastProfileJson = '';
  let lastTabTick = 0;

  $effect(() => {
    if (requestedTab && requestedTab.tick !== lastTabTick) {
      lastTabTick = requestedTab.tick;
      activeTab = requestedTab.tab;
    }
  });

  function normalizeRoutes(routes: AppSettings['routes']): AppSettings['routes'] {
    const out = clonePlain(routes);
    for (const preset of PROVIDER_PRESETS) {
      if (!out.some((r) => r.provider === preset.id)) {
        out.push({
          provider: preset.id,
          model: preset.defaultModel,
          baseUrl: preset.defaultBaseUrl,
          enabled: false,
        });
      }
    }
    return out;
  }

  $effect(() => {
    const incoming = JSON.stringify(settings);
    if (incoming !== lastSettingsJson) {
      lastSettingsJson = incoming;
      const cloned = clonePlain(settings);
      cloned.routes = normalizeRoutes(cloned.routes);
      draft = cloned;
    }
  });

  $effect(() => {
    const incomingProfile = JSON.stringify(profile);
    if (incomingProfile !== lastProfileJson) {
      lastProfileJson = incomingProfile;
      profileDraft = clonePlain(profile);
    }
  });

  function saveKeyInput(provider: string, label: string) {
    const raw = (keyInputs[provider] ?? '').trim();
    if (!raw) {
      keyStatusError = true;
      keyStatus = `Enter a valid ${label} key before clicking Save`;
      return;
    }
    onSaveKey(provider, raw);
    keyInputs[provider] = '';
    keyStatusError = false;
    keyStatus = `Saved ${label} key in Windows Credential Manager`;
    setTimeout(() => {
      keyStatus = null;
    }, 3200);
  }

  async function testKeyInput(provider: LlmProviderId, label: string, baseUrl?: string) {
    if (!onVerifyKey) return;
    verifyingProvider = provider;
    keyStatusError = false;
    keyStatus = `Testing ${label}...`;
    try {
      const typed = (keyInputs[provider] ?? '').trim() || undefined;
      const okMsg = await onVerifyKey(provider, typed, baseUrl);
      if (typed) {
        onSaveKey(provider, typed);
        keyInputs[provider] = '';
      }
      keyStatusError = false;
      keyStatus = okMsg;
    } catch (err) {
      keyStatusError = true;
      keyStatus = `${label}: ${err instanceof Error ? err.message : String(err)}`;
    } finally {
      verifyingProvider = null;
    }
  }

  const filteredLogs = $derived(
    logFilter === 'ALL' ? logs : logs.filter((entry) => entry.level === logFilter)
  );

  let customModelPath = $state('');
  let customModelUrl = $state('');
  let customModelStatus = $state<string | null>(null);
  let customModelError = $state(false);
  const localServerLinkOk = $derived(isHttpLink(draft.localSttUrl));
  const downloadRunning = $derived(
    Boolean(downloadProgress && !downloadProgress.done && downloadProgress.status === 'downloading')
  );

  function showCustomModelStatus(message: string, isError: boolean) {
    customModelStatus = message;
    customModelError = isError;
  }

  async function addCustomModelFile() {
    const path = customModelPath.trim();
    if (!path || !onAddWhisperFile) {
      showCustomModelStatus('Enter the full path of a .bin model file.', true);
      return;
    }
    showCustomModelStatus('Adding the model...', false);
    try {
      const name = await onAddWhisperFile(path);
      customModelPath = '';
      showCustomModelStatus(`Added ${name}. Click Select on it in the list.`, false);
    } catch (err) {
      showCustomModelStatus(err instanceof Error ? err.message : String(err), true);
    }
  }

  function downloadCustomModel() {
    const url = customModelUrl.trim();
    if (!url) {
      showCustomModelStatus('Enter a download link that ends in a .bin file name.', true);
      return;
    }
    onDownloadCustomWhisper?.(url);
    customModelUrl = '';
    customModelStatus = null;
  }

  function commit(next: AppSettings) {
    draft = next;
    lastSettingsJson = JSON.stringify(next);
    onSave(clonePlain(next));
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === 'Escape') onClose();
  }}
/>

<div class="w-full h-full p-2">
  <div
    class="hud-surface w-full h-full rounded-2xl flex flex-col overflow-hidden text-slate-100 {draft.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-emerald-400/75' : ''}"
  >
    <!-- Header -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onmousedown={handleDragRegionMouseDown}
      class="px-4 py-3 border-b border-white/10 bg-white/[0.03] flex items-center justify-between select-none cursor-grab active:cursor-grabbing shrink-0"
    >
      <div class="flex items-center gap-2 min-w-0">
        <span class="h-2.5 w-2.5 rounded-full bg-emerald-400 shrink-0 pointer-events-none"></span>
        <h1 class="text-xs font-semibold tracking-wide uppercase text-slate-200 pointer-events-none shrink-0">
          Preferences
        </h1>
        <span class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-white/10 text-slate-300 pointer-events-none shrink-0">
          {stealth.captureExcluded ? 'Invisible on Share' : 'Visible on Share'}
        </span>
        <button
          type="button"
          onclick={() => onOpenUrl?.(githubStats?.repoUrl ?? 'https://github.com/TechyCSR/OpenCluely')}
          class="inline-flex items-center gap-1 rounded-full border border-amber-400/30 bg-amber-500/10 hover:bg-amber-500/20 px-2 py-0.5 text-[10px] font-mono text-amber-200 transition-colors cursor-pointer shrink-0"
          title="Star TechyCSR/OpenCluely on GitHub"
        >
          <Star class="w-3 h-3 text-amber-300 fill-amber-300" />
          <span>{githubStats ? githubStats.stars.toLocaleString() : 'GitHub'}</span>
        </button>
      </div>

      <div class="flex items-center gap-1.5">
        {#if updateState?.status === 'available' && onInstallUpdate}
          <button
            type="button"
            onclick={() => onInstallUpdate?.()}
            class="inline-flex items-center gap-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/35 px-2 py-1 text-[10px] font-medium text-emerald-100 transition-colors cursor-pointer"
            title="New version available — click to download, install, and restart"
          >
            <Download class="w-3 h-3 text-emerald-300" />
            <span>Install v{updateState.availableVersion}</span>
          </button>
        {:else if updateState?.status === 'downloading'}
          <div class="inline-flex items-center gap-1 rounded-lg bg-emerald-500/15 border border-emerald-400/30 px-2 py-1 text-[10px] font-mono text-emerald-200">
            <span>Updating {updateState.percent}%</span>
            {#if updateState.canCancel && onCancelUpdate}
              <button
                type="button"
                onclick={() => onCancelUpdate?.()}
                class="rounded p-0.5 hover:bg-white/15 text-slate-300 hover:text-white cursor-pointer"
                title="Cancel update download"
              >
                <X class="w-3 h-3" />
              </button>
            {/if}
          </div>
        {:else if updateState?.status === 'installing'}
          <span class="inline-flex items-center rounded-lg bg-emerald-500/15 border border-emerald-400/30 px-2 py-1 text-[10px] font-mono text-emerald-200 shrink-0">
            Installing...
          </span>
        {:else if onCheckForUpdate}
          <button
            type="button"
            disabled={updateState?.status === 'checking'}
            onclick={() => onCheckForUpdate?.()}
            class="inline-flex items-center gap-1 rounded-lg bg-white/10 hover:bg-white/20 disabled:opacity-50 px-2 py-1 text-[10px] font-medium text-slate-200 transition-colors cursor-pointer disabled:cursor-not-allowed shrink-0"
            title={updateState?.status === 'error'
              ? (updateState.error ?? 'Update check failed — click to retry')
              : updateState?.status === 'up_to_date'
                ? `On latest version (v${updateState.currentVersion}) — click to check again`
                : 'Check for the latest OpenCluely version'}
          >
            <RefreshCw class="w-3 h-3 {updateState?.status === 'checking' ? 'animate-spin' : ''}" />
            <span>
              {#if updateState?.status === 'checking'}
                Checking...
              {:else if updateState?.status === 'up_to_date'}
                Up to date
              {:else}
                Check Updates
              {/if}
            </span>
          </button>
        {/if}
        {#if onResetDefaults}
          <button
            type="button"
            onclick={handleResetDefaults}
            class="inline-flex items-center gap-1 rounded-lg bg-white/10 hover:bg-white/20 px-2 py-1 text-[10px] font-medium text-slate-200 transition-colors cursor-pointer"
            title="Reset all settings to default values"
          >
            <RotateCcw class="w-3 h-3" />
            <span>Reset Defaults</span>
          </button>
        {/if}
        <button
          type="button"
          onclick={onQuit}
          class="inline-flex items-center gap-1 rounded-lg bg-rose-500/20 hover:bg-rose-500/35 px-2.5 py-1 text-[11px] font-medium text-rose-200 transition-colors cursor-pointer"
        >
          <Power class="w-3 h-3" />
          Quit
        </button>
        <button
          type="button"
          onclick={onClose}
          class="rounded-lg p-1 text-slate-400 hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
    </div>

    {#if resetBanner}
      <div class="px-4 py-1.5 bg-emerald-500/15 border-b border-emerald-400/30 text-[11px] text-emerald-200 flex items-center justify-between shrink-0">
        <span>{resetBanner}</span>
      </div>
    {:else if updateState?.status === 'error' && updateState.error && activeTab !== 'about'}
      <div class="px-4 py-1.5 bg-amber-500/10 border-b border-amber-400/25 text-[11px] text-amber-200 flex items-center justify-between gap-2 shrink-0">
        <span class="truncate" title={updateState.error}>{updateState.error}</span>
        <button
          type="button"
          onclick={() => (activeTab = 'about')}
          class="shrink-0 rounded bg-white/10 hover:bg-white/20 px-2 py-0.5 text-[10px] font-medium text-white cursor-pointer"
        >
          About
        </button>
      </div>
    {/if}

    {#if fileDragActive}
      <div class="px-4 py-1.5 bg-emerald-500/15 border-b border-emerald-400/30 text-[11px] font-medium text-emerald-200 shrink-0">
        Drop .txt / .md resume file to import into Candidate Profile
      </div>
    {:else if dropFeedback}
      <div class="px-4 py-1.5 bg-emerald-500/10 border-b border-emerald-400/20 text-[11px] text-emerald-200 shrink-0">
        {dropFeedback}
      </div>
    {/if}

    <!-- Navigation Pills -->
    <div class="px-4 py-2 border-b border-white/10 flex items-center gap-1 overflow-x-auto shrink-0">
      {#each [
        { id: 'models', label: 'AI Models', icon: Cpu },
        { id: 'voice', label: 'Audio & Whisper', icon: Mic },
        { id: 'skills', label: 'Skills & Profile', icon: Keyboard },
        { id: 'stealth', label: 'Stealth & Keys', icon: ShieldCheck },
        { id: 'logs', label: 'Guide & Logs', icon: BookOpen },
        { id: 'about', label: 'About', icon: Sparkles },
      ] as tab (tab.id)}
        {@const Icon = tab.icon}
        <button
          type="button"
          onclick={() => {
            activeTab = tab.id as typeof activeTab;
            if (tab.id === 'logs') onRefreshLogs?.();
          }}
          class="inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] font-medium transition-colors cursor-pointer shrink-0 {activeTab === tab.id
            ? 'bg-emerald-500/20 text-emerald-200 border border-emerald-400/30'
            : 'text-slate-400 hover:text-slate-100 hover:bg-white/5'}"
        >
          <Icon class="w-3.5 h-3.5" />
          {tab.label}
        </button>
      {/each}
    </div>

    <!-- Body -->
    <div class="flex-1 overflow-y-auto hud-scroll p-4 space-y-4 text-xs">
      {#if activeTab === 'models'}
        <div class="space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <p class="text-[11px] text-slate-400">
              Enable ordered fallback providers. Keys save directly into Windows Credential Manager.
            </p>
            {#if keyStatus}
              <span class="text-[10px] font-medium truncate max-w-[320px] {keyStatusError ? 'text-rose-300' : 'text-emerald-300'}">{keyStatus}</span>
            {/if}
          </div>
          {#each draft.routes as route, idx (route.provider)}
            {@const preset = PROVIDER_PRESETS.find((p) => p.id === route.provider)}
            {@const hasStoredKey = apiKeysConfigured[route.provider] ?? false}
            <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3 flex flex-col gap-2">
              <div class="flex items-center justify-between">
                <div>
                  <div class="flex items-center gap-2">
                    <span class="font-medium text-slate-100">{preset?.name ?? route.provider}</span>
                    {#if hasStoredKey}
                      <span class="inline-flex items-center gap-1 text-[10px] font-mono px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300">
                        <Check class="w-3 h-3" /> Key Stored
                      </span>
                    {/if}
                  </div>
                  <p class="text-[10px] text-slate-400">{preset?.hint}</p>
                </div>
                <label class="inline-flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={route.enabled}
                    onchange={(e) => {
                      const next = clonePlain(draft);
                      next.routes[idx].enabled = e.currentTarget.checked;
                      commit(next);
                    }}
                    class="accent-emerald-400"
                  />
                  <span class="text-[11px] text-slate-300">Active</span>
                </label>
              </div>

              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                <input
                  type="text"
                  value={route.model}
                  onchange={(e) => {
                    const trimmed = e.currentTarget.value.trim();
                    if (!trimmed) {
                      e.currentTarget.value = route.model;
                      return;
                    }
                    const next = clonePlain(draft);
                    next.routes[idx].model = trimmed;
                    commit(next);
                  }}
                  placeholder="Model ID"
                  class="rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
                />
                {#if route.provider === 'ollama' || route.provider === 'custom'}
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={route.baseUrl ?? preset?.defaultBaseUrl ?? ''}
                      onchange={(e) => {
                        const next = clonePlain(draft);
                        next.routes[idx].baseUrl = e.currentTarget.value.trim();
                        commit(next);
                      }}
                      placeholder="Base URL"
                      class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
                    />
                    {#if route.provider === 'ollama' && onVerifyKey}
                      <button
                        type="button"
                        disabled={verifyingProvider === route.provider}
                        onclick={() => void testKeyInput(route.provider, preset?.name ?? route.provider, route.baseUrl)}
                        class="rounded-lg bg-white/10 hover:bg-cyan-500/25 disabled:opacity-40 px-2 py-1.5 text-[11px] text-slate-200 cursor-pointer"
                      >
                        {verifyingProvider === route.provider ? '...' : 'Test'}
                      </button>
                    {/if}
                  </div>
                {:else}
                  <div class="flex items-center gap-1.5">
                    <input
                      type="password"
                      value={keyInputs[route.provider] ?? ''}
                      oninput={(e) => (keyInputs[route.provider] = e.currentTarget.value)}
                      onkeydown={(e) => {
                        if (e.key === 'Enter') saveKeyInput(route.provider, preset?.name ?? route.provider);
                      }}
                      placeholder={hasStoredKey ? '•••••••••••• (enter new to replace)' : 'Paste API Key'}
                      class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                    />
                    <button
                      type="button"
                      onclick={() => saveKeyInput(route.provider, preset?.name ?? route.provider)}
                      class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                    >
                      Save
                    </button>
                    {#if onVerifyKey}
                      <button
                        type="button"
                        disabled={verifyingProvider === route.provider}
                        onclick={() => void testKeyInput(route.provider, preset?.name ?? route.provider, route.baseUrl)}
                        class="rounded-lg bg-white/10 hover:bg-cyan-500/25 disabled:opacity-40 px-2 py-1.5 text-[11px] text-slate-200 cursor-pointer"
                      >
                        {verifyingProvider === route.provider ? '...' : 'Test'}
                      </button>
                    {/if}
                  </div>
                {/if}
              </div>
              {#if route.provider === 'custom'}
                <div class="flex items-center gap-1.5">
                  <input
                    type="password"
                    value={keyInputs.custom ?? ''}
                    oninput={(e) => (keyInputs.custom = e.currentTarget.value)}
                    onkeydown={(e) => {
                      if (e.key === 'Enter') saveKeyInput('custom', 'OpenAI-Compatible');
                    }}
                    placeholder={hasStoredKey ? '•••••••••••• (enter new to replace)' : 'Optional Bearer API Key'}
                    class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                  />
                  <button
                    type="button"
                    onclick={() => saveKeyInput('custom', 'OpenAI-Compatible')}
                    class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                  >
                    Save
                  </button>
                  {#if onVerifyKey}
                    <button
                      type="button"
                      disabled={verifyingProvider === 'custom'}
                      onclick={() => void testKeyInput('custom', 'OpenAI-Compatible', route.baseUrl)}
                      class="rounded-lg bg-white/10 hover:bg-cyan-500/25 disabled:opacity-40 px-2 py-1.5 text-[11px] text-slate-200 cursor-pointer"
                    >
                      {verifyingProvider === 'custom' ? '...' : 'Test'}
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {:else if activeTab === 'voice'}
        <div class="space-y-3 rounded-xl border border-white/10 bg-white/[0.03] p-3.5">
          <div class="space-y-1.5">
            <div class="flex items-center justify-between">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Voice Recognition Engine</span>
                  <button type="button" onclick={() => toggleInfo('sttEngine')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Free offline transcription or cloud API</div>
              </div>
              <DropdownMenu
                compact={false}
                align="right"
                value={draft.sttEngine}
                options={[
                  { id: 'local_whisper', label: 'Offline Voice (No API Key)' },
                  { id: 'groq_whisper', label: 'Groq Cloud Voice' },
                  { id: 'deepgram', label: 'Deepgram Nova-3' },
                  { id: 'azure_rest', label: 'Azure Speech' },
                  { id: 'gemini_live', label: 'Gemini Live (Real-Time)' },
                  { id: 'local_server', label: 'Local STT Server (Your Model)' },
                ]}
                onSelect={(id) => {
                  const next = clonePlain(draft);
                  next.sttEngine = id as AppSettings['sttEngine'];
                  commit(next);
                }}
              />
            </div>
            {#if openInfoKey === 'sttEngine'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Choose Offline Voice to convert speech to text privately on your PC with zero API cost, or pick a cloud service if you already have a key. Gemini Live streams your audio to Google while you listen, so captions appear as people speak. It uses the Gemini key from the AI Models tab. Local STT Server sends each spoken turn to a speech-to-text server that you run, for example the whisper.cpp server on your GPU.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Speech Language</span>
                  <button type="button" onclick={() => toggleInfo('whisperLanguage')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Language code such as en, ta or hi, or auto</div>
              </div>
              <input
                type="text"
                list="speech-language-codes"
                value={draft.whisperLanguage}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.whisperLanguage = e.currentTarget.value.trim() || 'en';
                  commit(next);
                }}
                placeholder="en"
                class="w-28 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
              />
              <datalist id="speech-language-codes">
                {#each SPEECH_LANGUAGES as lang (lang.code)}
                  <option value={lang.code}>{lang.label}</option>
                {/each}
              </datalist>
            </div>
            {#if openInfoKey === 'whisperLanguage'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Offline Voice, Local STT Server, Groq and Gemini Live use this language. Type a Whisper code (en, ta, hi, es...) or a name such as tamil, or auto to detect it. Models whose name has .en understand English only. Azure needs a locale such as en-US.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Sound Input Source</span>
                  <button type="button" onclick={() => toggleInfo('audioSource')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Listen to your mic, computer audio, or both</div>
              </div>
              <DropdownMenu
                compact={false}
                align="right"
                value={draft.audioSourceMode}
                options={[
                  { id: 'dual', label: 'Both (You + Speaker Audio)' },
                  { id: 'loopback', label: 'Computer Speaker Only' },
                  { id: 'mic', label: 'Your Microphone Only' },
                ]}
                onSelect={(id) => {
                  const next = clonePlain(draft);
                  next.audioSourceMode = id as AppSettings['audioSourceMode'];
                  commit(next);
                }}
              />
            </div>
            {#if openInfoKey === 'audioSource'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Pick "Both" for live calls/interviews, "Computer Speaker Only" to capture video/meeting audio, or "Microphone Only" for voice chat.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Pause Wait Time ({draft.vadSilenceMs} ms)</span>
                  <button type="button" onclick={() => toggleInfo('vadSilence')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">How long to wait after someone stops talking</div>
              </div>
              <input
                type="range"
                min="700"
                max="3200"
                step="100"
                value={draft.vadSilenceMs}
                oninput={(e) => {
                  const next = clonePlain(draft);
                  next.vadSilenceMs = Number(e.currentTarget.value);
                  commit(next);
                }}
                class="w-36 accent-emerald-400"
              />
            </div>
            {#if openInfoKey === 'vadSilence'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Higher values wait longer during natural breathing pauses so a question isn't split into two incomplete parts. Gemini Live also uses it to join short spoken pieces into one question.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Auto-Answer Speaker Questions</span>
                  <button type="button" onclick={() => toggleInfo('voiceAutoAnswer')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Send each finished Speaker question to the AI without a click</div>
              </div>
              <input
                type="checkbox"
                checked={draft.voiceAutoAnswer}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.voiceAutoAnswer = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'voiceAutoAnswer'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Works with every voice engine. A finished Speaker (computer audio) turn goes to the AI when it has 4 or more words and reads like a question or a task. Your own microphone speech is never sent by itself. It pauses while the HUD is hidden.
              </p>
            {/if}
          </div>

          {#if draft.sttEngine === 'deepgram' || draft.sttEngine === 'azure_rest'}
            <div class="pt-2 border-t border-white/10 space-y-2">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium">Cloud Speech API Key ({draft.sttEngine === 'deepgram' ? 'Deepgram' : 'Azure Speech'})</span>
                {#if draft.sttEngine === 'deepgram'}
                  {#if apiKeysConfigured.deepgram}
                    <span class="text-[10px] font-mono text-emerald-300">Key Stored</span>
                  {/if}
                {:else}
                  <span class="text-[10px] font-mono {apiKeysConfigured.azure_speech && apiKeysConfigured.azure_region ? 'text-emerald-300' : 'text-amber-300'}">
                    {apiKeysConfigured.azure_speech && apiKeysConfigured.azure_region
                      ? 'Key & Region Stored'
                      : apiKeysConfigured.azure_speech
                        ? 'Key Stored · Region Missing'
                        : apiKeysConfigured.azure_region
                          ? 'Region Stored · Key Missing'
                          : 'Key & Region Needed'}
                  </span>
                {/if}
              </div>
              {#if draft.sttEngine === 'deepgram'}
                <div class="flex items-center gap-1.5">
                  <input
                    type="password"
                    value={keyInputs.deepgram ?? ''}
                    oninput={(e) => (keyInputs.deepgram = e.currentTarget.value)}
                    placeholder="Paste Deepgram API Key"
                    class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                  />
                  <button
                    type="button"
                    onclick={() => saveKeyInput('deepgram', 'Deepgram')}
                    class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                  >
                    Save
                  </button>
                </div>
              {:else}
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                  <div class="flex items-center gap-1.5">
                    <input
                      type="password"
                      value={keyInputs.azure_speech ?? ''}
                      oninput={(e) => (keyInputs.azure_speech = e.currentTarget.value)}
                      placeholder="Azure Speech Key"
                      class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                    />
                    <button
                      type="button"
                      onclick={() => saveKeyInput('azure_speech', 'Azure Speech')}
                      class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                    >
                      Save
                    </button>
                  </div>
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={keyInputs.azure_region ?? ''}
                      oninput={(e) => (keyInputs.azure_region = e.currentTarget.value)}
                      placeholder="Region (e.g. eastus)"
                      class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                    />
                    <button
                      type="button"
                      onclick={() => saveKeyInput('azure_region', 'Azure Region')}
                      class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                    >
                      Save
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/if}

          {#if draft.sttEngine === 'gemini_live'}
            <div class="pt-2 border-t border-white/10 space-y-2">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium">Gemini Live Model</span>
                <DropdownMenu
                  compact={false}
                  align="right"
                  maxHeightClass="max-h-[260px]"
                  value={liveModelValue}
                  options={liveModelChoicesList.map((m) => ({
                    id: m.id,
                    label: m.displayName,
                    description: m.captions
                      ? `${m.id} - gives captions`
                      : `${m.id} - voice chat: replies only with audio, no captions`,
                    disabled: !m.captions,
                  }))}
                  onSelect={(id) => {
                    const next = clonePlain(draft);
                    next.geminiLiveModel = id || DEFAULT_GEMINI_LIVE_MODEL;
                    commit(next);
                  }}
                />
              </div>
              <div class="flex items-center justify-between gap-2">
                <span class="text-[10px] font-mono {apiKeysConfigured.gemini ? 'text-emerald-300' : 'text-amber-300'}">
                  {apiKeysConfigured.gemini ? 'Gemini Key Stored' : 'Gemini Key Needed (AI Models tab)'}
                </span>
                <button
                  type="button"
                  onclick={() => void loadLiveModels()}
                  disabled={liveModelsLoading || !apiKeysConfigured.gemini || !onListGeminiLiveModels}
                  class="inline-flex items-center gap-1 rounded bg-white/10 hover:bg-white/20 px-2 py-0.5 text-[10px] text-slate-300 cursor-pointer disabled:cursor-not-allowed disabled:opacity-40"
                  title="Get the Live models from Google again"
                >
                  <RefreshCw class="w-3 h-3 {liveModelsLoading ? 'animate-spin' : ''}" /> Refresh List
                </button>
              </div>
              {#if liveModelsStatus}
                <p class="text-[10px] {liveModelsFailed ? 'text-amber-300' : 'text-slate-400'}" data-testid="live-models-status">
                  {liveModelsStatus}
                </p>
              {/if}
              {#if !givesCaptions(liveModelValue)}
                <p class="text-[10px] text-amber-300" data-testid="live-model-warning">
                  {liveModelValue} replies only with audio, so it gives no captions. Pick a model that gives captions.
                </p>
              {/if}
              <p class="text-[10px] text-slate-400">
                Models that give captions are transcription models, such as gemini-3.5-transcribe-live. Your mic and the speaker audio each get their own live session, so captions keep the right speaker. Sessions renew by themselves before Google's 10-minute limit.
              </p>
            </div>
          {/if}

          {#if draft.sttEngine === 'local_server'}
            <div class="pt-2 border-t border-white/10 space-y-2">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium">Local STT Server Address</span>
                <span class="text-[10px] font-mono {localServerLinkOk ? 'text-emerald-300' : 'text-amber-300'}">
                  {localServerLinkOk ? 'Address OK' : 'Full http:// link needed'}
                </span>
              </div>
              <input
                type="text"
                value={draft.localSttUrl}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.localSttUrl = e.currentTarget.value.trim() || DEFAULT_LOCAL_STT_URL;
                  commit(next);
                }}
                placeholder={DEFAULT_LOCAL_STT_URL}
                class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
              />
              <div class="text-[11px] font-medium">Model Name (Optional)</div>
              <input
                type="text"
                value={draft.localSttModel}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.localSttModel = e.currentTarget.value.trim();
                  commit(next);
                }}
                placeholder="Empty for whisper.cpp; Systran/faster-whisper-small for Speaches"
                class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
              />
              <div class="flex items-center gap-1.5">
                <input
                  type="password"
                  value={keyInputs.local_stt ?? ''}
                  oninput={(e) => (keyInputs.local_stt = e.currentTarget.value)}
                  placeholder={apiKeysConfigured.local_stt ? 'API key stored (type a new one to replace it)' : 'API key (optional, most local servers need none)'}
                  class="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                />
                <button
                  type="button"
                  onclick={() => saveKeyInput('local_stt', 'Local STT Server')}
                  class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-2.5 py-1.5 text-[11px] font-medium text-slate-200 cursor-pointer"
                >
                  Save
                </button>
              </div>
              <p class="text-[10px] text-slate-400">
                Works with the whisper.cpp server (/inference) and with OpenAI-style servers such as Speaches (/v1/audio/transcriptions). Your audio goes only to this address. Setup steps: docs/LOCAL_STT_MODELS.md.
              </p>
            </div>
          {/if}

          <div class="pt-2 border-t border-white/10 space-y-2">
            <div class="flex items-center gap-1.5 font-medium">
              <span>Offline Voice Models (No Key Needed)</span>
              <button type="button" onclick={() => toggleInfo('whisperModels')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                <Info class="w-3.5 h-3.5" />
              </button>
            </div>
            {#if openInfoKey === 'whisperModels'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Download once to turn speech into text locally on your PC. Small (~190 MB) works well on any laptop; Base (~60 MB) is fastest. You can also add any whisper.cpp GGML model (.bin): a larger model, a quantized one, or one tuned for your language.
              </p>
            {/if}
            {#each whisperModels as model (model.id)}
              <div class="flex items-center justify-between rounded-lg border border-white/10 bg-black/25 px-3 py-2">
                <div>
                  <div class="font-mono text-[11px] text-slate-200">
                    {model.custom ? model.filename : model.id} <span class="text-slate-400">· ~{model.approxMb} MB</span>
                  </div>
                  <div class="text-[10px] text-slate-400">{model.custom ? 'Added model' : model.filename}</div>
                </div>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    onclick={() => {
                      const next = clonePlain(draft);
                      next.whisperModel = model.id;
                      commit(next);
                    }}
                    class="rounded px-2 py-1 text-[10px] font-medium cursor-pointer {draft.whisperModel === model.id
                      ? 'bg-emerald-500/25 text-emerald-200'
                      : 'bg-white/10 text-slate-300'}"
                  >
                    {draft.whisperModel === model.id ? 'Selected' : 'Select'}
                  </button>
                  {#if model.installed}
                    <span class="text-[10px] font-mono text-emerald-300">{model.custom ? 'Added' : 'Ready'}</span>
                  {:else}
                    <button
                      type="button"
                      disabled={downloadRunning}
                      onclick={() => onDownloadWhisper(model.id)}
                      class="inline-flex items-center gap-1 rounded bg-cyan-500/20 hover:bg-cyan-500/35 disabled:opacity-45 px-2 py-1 text-[10px] font-medium text-cyan-200 cursor-pointer"
                    >
                      <Download class="w-3 h-3" />
                      Download
                    </button>
                  {/if}
                </div>
              </div>
            {/each}

            <div class="rounded-lg border border-dashed border-white/15 bg-black/20 p-2.5 space-y-2">
              <div class="flex items-center justify-between">
                <span class="font-medium text-[11px]">Add Your Own Model</span>
                <button
                  type="button"
                  onclick={() => onRefreshWhisperModels?.()}
                  class="inline-flex items-center gap-1 rounded bg-white/10 hover:bg-white/20 px-2 py-0.5 text-[10px] text-slate-300 cursor-pointer"
                  title="Read the models folder again"
                >
                  <RefreshCw class="w-3 h-3" /> Refresh List
                </button>
              </div>
              <p class="text-[10px] text-slate-400">
                Any whisper.cpp GGML model file (.bin) works. Add a file from this PC, download one from a link, or copy it into the models folder and click Refresh List. Steps and model links: docs/LOCAL_STT_MODELS.md.
              </p>
              <div class="flex items-center gap-1.5">
                <input
                  type="text"
                  bind:value={customModelPath}
                  placeholder="Full file path, e.g. D:\models\ggml-medium.en-q5_0.bin"
                  class="flex-1 min-w-0 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                />
                <button
                  type="button"
                  onclick={() => void addCustomModelFile()}
                  class="inline-flex items-center gap-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/35 px-2.5 py-1.5 text-[11px] font-medium text-emerald-200 cursor-pointer"
                >
                  <Plus class="w-3 h-3" /> Add File
                </button>
              </div>
              <div class="flex items-center gap-1.5">
                <input
                  type="text"
                  bind:value={customModelUrl}
                  placeholder="Download link, e.g. https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.en-q5_0.bin"
                  class="flex-1 min-w-0 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-200 outline-none focus:border-emerald-400/50"
                />
                <button
                  type="button"
                  disabled={downloadRunning}
                  onclick={downloadCustomModel}
                  class="inline-flex items-center gap-1 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/35 disabled:opacity-45 px-2.5 py-1.5 text-[11px] font-medium text-cyan-200 cursor-pointer"
                >
                  <Download class="w-3 h-3" /> Download
                </button>
              </div>
              <div class="flex items-center justify-between gap-2">
                <span class="min-w-0 truncate font-mono text-[10px] text-slate-500" title={modelsFolder}>{modelsFolder}</span>
                <button
                  type="button"
                  onclick={() => onOpenModelsFolder?.()}
                  class="inline-flex shrink-0 items-center gap-1 rounded bg-white/10 hover:bg-white/20 px-2 py-0.5 text-[10px] text-slate-300 cursor-pointer"
                >
                  <FolderOpen class="w-3 h-3" /> Open Models Folder
                </button>
              </div>
              {#if customModelStatus}
                <p class="text-[10px] {customModelError ? 'text-rose-300' : 'text-emerald-300'}">{customModelStatus}</p>
              {/if}
            </div>

            {#if downloadProgress && (!downloadProgress.done || downloadProgress.status === 'error' || downloadProgress.status === 'cancelled')}
              <div class="rounded-lg border border-white/10 bg-black/30 p-2.5 space-y-2">
                <div class="flex items-center justify-between gap-2 text-[10px] font-mono">
                  <span class={downloadProgress.status === 'error' ? 'text-rose-300' : downloadProgress.status === 'paused' ? 'text-amber-300' : 'text-cyan-300'}>
                    {#if downloadProgress.status === 'error'}
                      Download failed ({downloadProgress.modelId}): {downloadProgress.error ?? 'Unknown error'}
                    {:else if downloadProgress.status === 'cancelled'}
                      Cancelled {downloadProgress.modelId}
                    {:else if downloadProgress.status === 'paused'}
                      Paused {downloadProgress.modelId} · {downloadProgress.percent}%
                    {:else}
                      Downloading {downloadProgress.modelId}... {downloadProgress.percent}%
                      {#if downloadProgress.totalBytes}
                        ({(downloadProgress.downloadedBytes / 1048576).toFixed(1)} / {(downloadProgress.totalBytes / 1048576).toFixed(1)} MB)
                      {/if}
                    {/if}
                  </span>

                  {#if !downloadProgress.done}
                    <div class="flex items-center gap-1 shrink-0">
                      {#if downloadProgress.status === 'paused'}
                        <button
                          type="button"
                          onclick={() => onResumeDownload?.()}
                          class="inline-flex items-center gap-1 rounded bg-emerald-500/20 hover:bg-emerald-500/35 px-2 py-0.5 text-emerald-200 cursor-pointer"
                        >
                          <Play class="w-3 h-3" /> Resume
                        </button>
                      {:else}
                        <button
                          type="button"
                          onclick={() => onPauseDownload?.()}
                          class="inline-flex items-center gap-1 rounded bg-amber-500/20 hover:bg-amber-500/35 px-2 py-0.5 text-amber-200 cursor-pointer"
                        >
                          <Pause class="w-3 h-3" /> Pause
                        </button>
                      {/if}
                      <button
                        type="button"
                        onclick={() => onCancelDownload?.()}
                        class="inline-flex items-center gap-1 rounded bg-rose-500/20 hover:bg-rose-500/35 px-2 py-0.5 text-rose-200 cursor-pointer"
                      >
                        <X class="w-3 h-3" /> Cancel
                      </button>
                    </div>
                  {/if}
                </div>
                {#if !downloadProgress.done}
                  <div class="h-1.5 w-full rounded-full bg-white/10 overflow-hidden">
                    <div class="h-full {downloadProgress.status === 'paused' ? 'bg-amber-400' : 'bg-cyan-400'} transition-all" style="width: {downloadProgress.percent}%"></div>
                  </div>
                {/if}
              </div>
            {/if}
          </div>
        </div>
      {:else if activeTab === 'skills'}
        <div class="space-y-3 rounded-xl border border-white/10 bg-white/[0.03] p-3.5">
          <div class="flex items-center justify-between">
            <div>
              <div class="flex items-center gap-1.5 font-medium">
                <span>Default Answer Style</span>
                <button type="button" onclick={() => toggleInfo('defaultSkill')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                  <Info class="w-3.5 h-3.5" />
                </button>
              </div>
              <div class="text-[11px] text-slate-400">Tailors how OpenCluely formats solutions</div>
            </div>
            <DropdownMenu
              compact={false}
              align="right"
              value={draft.activeSkill}
              options={BUILTIN_SKILLS.map((s) => ({ id: s.id, label: s.name }))}
              onSelect={(id) => {
                const next = clonePlain(draft);
                next.activeSkill = id;
                commit(next);
              }}
            />
          </div>
          {#if openInfoKey === 'defaultSkill'}
            <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
              Sets the default answering style (Coding, System Design, Behavioral, Quiz, etc.). General questions always still work.
            </p>
          {/if}

          <div class="flex items-center justify-between">
            <div>
              <div class="flex items-center gap-1.5 font-medium">
                <span>Preferred Coding Language</span>
                <button type="button" onclick={() => toggleInfo('codingLang')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                  <Info class="w-3.5 h-3.5" />
                </button>
              </div>
              <div class="text-[11px] text-slate-400">14 languages supported</div>
            </div>
            <DropdownMenu
              compact={false}
              align="right"
              value={draft.codingLanguage}
              options={CODING_LANGUAGES.map((l) => ({ id: l.id, label: l.label }))}
              onSelect={(id) => {
                const next = clonePlain(draft);
                next.codingLanguage = id;
                commit(next);
              }}
            />
          </div>
          {#if openInfoKey === 'codingLang'}
            <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
              Used when writing code solutions unless the question specifically asks for another language.
            </p>
          {/if}

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-1.5">
                <div>
                  <div class="flex items-center gap-1.5 font-medium">
                    <span>Fast Local Screen Reader</span>
                    <button type="button" onclick={() => toggleInfo('ocrFast')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                      <Info class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div class="text-[11px] text-slate-400">Reads screen text locally (&lt;60ms) before uploading images</div>
                </div>
              </div>
              <input
                type="checkbox"
                checked={draft.ocrPreferTextFastPath}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.ocrPreferTextFastPath = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'ocrFast'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Extracts text right on your PC first so AI answers faster using less data. Turn off to always send full screenshot images instead.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Auto-Watch Screen Changes</span>
                  <span class="rounded bg-amber-500/20 border border-amber-400/30 px-1.5 py-0.5 text-[9px] font-mono uppercase tracking-wider text-amber-200">
                    Experimental
                  </span>
                  <button type="button" onclick={() => toggleInfo('liveWatch')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="How Auto-Watch actually works">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Polls screen pixel hashes and auto-solves on visible changes (use Snap/Snip for exact control)</div>
              </div>
              <input
                type="checkbox"
                checked={draft.liveWatchEnabled}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.liveWatchEnabled = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'liveWatch'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                How it works: every 2.5s it captures your full desktop, computes a fast sampled pixel hash, and triggers OCR/AI whenever pixels differ from the last frame. Can fire when switching tabs or flickering — manual Snap (Ctrl+Shift+S) or Snip (Ctrl+Shift+A) stays exact.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Auto-Type Speed ({draft.typerWpm} WPM)</span>
                  <button type="button" onclick={() => toggleInfo('typerWpm')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">How fast Play/Pause types code into your editor</div>
              </div>
              <input
                type="range"
                min="40"
                max="180"
                step="4"
                value={draft.typerWpm}
                oninput={(e) => {
                  const next = clonePlain(draft);
                  next.typerWpm = Number(e.currentTarget.value);
                  commit(next);
                }}
                class="w-36 accent-emerald-400"
              />
            </div>
            {#if openInfoKey === 'typerWpm'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Controls typing speed when you click the Keyboard/Type button. Slower speeds look more natural in live editors.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Auto-Type Countdown ({draft.typerDelaySecs === 0 ? 'Instant' : `${draft.typerDelaySecs}s`})</span>
                  <button type="button" onclick={() => toggleInfo('typerDelay')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Live countdown before typing starts so you can click your editor</div>
              </div>
              <input
                type="range"
                min="0"
                max="15"
                step="1"
                value={draft.typerDelaySecs}
                oninput={(e) => {
                  const next = clonePlain(draft);
                  next.typerDelaySecs = Number(e.currentTarget.value);
                  commit(next);
                }}
                class="w-36 accent-emerald-400"
              />
            </div>
            {#if openInfoKey === 'typerDelay'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Shows a live countdown in the Answer Deck after clicking Type (default 5 seconds). Set to 0s to begin typing immediately.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Match Code Editor Auto-Indent</span>
                  <button type="button" onclick={() => toggleInfo('trimIndent')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Prevents double spaces when auto-typing into IDEs</div>
              </div>
              <input
                type="checkbox"
                checked={draft.typerTrimIndent}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.typerTrimIndent = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'trimIndent'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                VS Code, LeetCode, and online editors auto-indent after Enter. When ON, OpenCluely clears the editor's guessed indent on each newline and types the snippet's exact spaces so Python dedents and brace languages stay aligned.
              </p>
            {/if}
          </div>

          <div class="space-y-1.5 pt-1">
            <div class="flex items-center justify-between">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Tap-to-Type Mode</span>
                  <span class="rounded bg-amber-500/20 border border-amber-400/30 px-1.5 py-0.5 text-[9px] font-mono uppercase tracking-wider text-amber-200">
                    Experimental
                  </span>
                  <button type="button" onclick={() => toggleInfo('tapType')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="How Tap-to-Type actually works">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Adds a Tap checkbox to code snippets so any key you type outputs the next snippet character</div>
              </div>
              <input
                type="checkbox"
                checked={draft.typerTapEnabled}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.typerTapEnabled = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'tapType'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                How it works: when enabled and ticked on a snippet in the Code Sidebar, Windows installs a temporary low-level keyboard hook that intercepts printable letters, numbers, and Space (ignoring Ctrl/Alt/Win shortcuts) and types one character of the selected snippet per tap — matching your exact hand pace and pausing whenever you stop. Press Esc or untick the snippet box to stop anytime.
              </p>
            {/if}
          </div>

          <div class="pt-3 border-t border-white/10 space-y-2">
            <div class="flex items-center gap-1.5 font-medium">
              <span>Your Resume & Role Context (Optional)</span>
              <button type="button" onclick={() => toggleInfo('profile')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                <Info class="w-3.5 h-3.5" />
              </button>
            </div>
            {#if openInfoKey === 'profile'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Saved only on your PC so AI can tailor interview/meeting replies to your background. You can also drop a .txt/.md resume file here.
              </p>
            {/if}
            <input
              type="text"
              bind:value={profileDraft.targetRole}
              placeholder="Target Role (e.g. Senior Systems Engineer)"
              class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50"
            />
            <textarea
              rows="3"
              bind:value={profileDraft.resumeSummary}
              placeholder="Paste key resume highlights / projects (stored strictly locally)..."
              class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50 resize-none"
            ></textarea>
            <button
              type="button"
              onclick={() => onSaveProfile(clonePlain(profileDraft))}
              class="rounded-lg bg-emerald-500/20 hover:bg-emerald-500/35 px-3 py-1 text-[11px] font-medium text-emerald-200 cursor-pointer"
            >
              Save Local Profile
            </button>
          </div>
        </div>
      {:else if activeTab === 'stealth'}
        <div class="space-y-3">
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-3">
            <div class="space-y-1.5">
              <div class="flex items-center justify-between">
                <div>
                  <div class="flex items-center gap-1.5 font-medium">
                    <span>Hide from Screen Share & Recording</span>
                    <button type="button" onclick={() => toggleInfo('hideShare')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                      <Info class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div class="text-[11px] text-slate-400">Invisible on Zoom, Teams, Meet, Discord & OBS</div>
                </div>
                <input
                  type="checkbox"
                  checked={draft.stealth.excludeFromCapture}
                  onchange={(e) => {
                    const next = clonePlain(draft);
                    next.stealth.excludeFromCapture = e.currentTarget.checked;
                    commit(next);
                  }}
                  class="accent-emerald-400 cursor-pointer"
                />
              </div>
              {#if openInfoKey === 'hideShare'}
                <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                  You see OpenCluely normally on your monitor, while anyone watching your screen share or recording sees only your desktop behind it.
                </p>
              {/if}
            </div>

            <div class="space-y-1.5">
              <div class="flex items-center justify-between">
                <div>
                  <div class="flex items-center gap-1.5 font-medium">
                    <span>Solid Background (Higher Privacy)</span>
                    <button type="button" onclick={() => toggleInfo('solidMode')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                      <Info class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div class="text-[11px] text-slate-400">Turns off see-through glass blur for extra compatibility</div>
                </div>
                <input
                  type="checkbox"
                  checked={draft.stealth.opaqueMode}
                  onchange={(e) => {
                    const next = clonePlain(draft);
                    next.stealth.opaqueMode = e.currentTarget.checked;
                    commit(next);
                  }}
                  class="accent-emerald-400 cursor-pointer"
                />
              </div>
              {#if openInfoKey === 'solidMode'}
                <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                  Switches the frosted glass look to a crisp dark solid panel while keeping screen-share invisibility enabled.
                </p>
              {/if}
            </div>

            <div class="space-y-1.5">
              <div class="flex items-center justify-between">
                <div>
                  <div class="flex items-center gap-1.5 font-medium">
                    <span>Never Steal Keyboard Focus</span>
                    <button type="button" onclick={() => toggleInfo('keepFocus')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                      <Info class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div class="text-[11px] text-slate-400">Prevents "tab switched" browser alerts when clicking buttons</div>
                </div>
                <input
                  type="checkbox"
                  checked={draft.stealth.nonActivating}
                  onchange={(e) => {
                    const next = clonePlain(draft);
                    next.stealth.nonActivating = e.currentTarget.checked;
                    commit(next);
                  }}
                  class="accent-emerald-400 cursor-pointer"
                />
              </div>
              {#if openInfoKey === 'keepFocus'}
                <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                  Keeps your active browser or editor selected when you click toolbar buttons, so sites don't notice you clicked another window.
                </p>
              {/if}
            </div>

            <div class="space-y-1.5">
              <div class="flex items-center justify-between">
                <div>
                  <div class="flex items-center gap-1.5 font-medium">
                    <span>Click Through Overlay</span>
                    <button type="button" onclick={() => toggleInfo('clickThrough')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                      <Info class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div class="text-[11px] text-slate-400">Mouse clicks pass straight through Toolbar & Answer Box</div>
                </div>
                <input
                  type="checkbox"
                  checked={draft.stealth.clickThrough}
                  onchange={(e) => {
                    const next = clonePlain(draft);
                    next.stealth.clickThrough = e.currentTarget.checked;
                    commit(next);
                  }}
                  class="accent-amber-400 cursor-pointer"
                />
              </div>
              {#if openInfoKey === 'clickThrough'}
                <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                  Lets you click buttons behind OpenCluely without moving it. Press Alt+A anytime to turn clicks back on. Settings stays clickable.
                </p>
              {/if}
            </div>

            {#if !draft.stealth.opaqueMode}
              <div class="flex items-center justify-between gap-4">
                <div class="flex items-center gap-1.5">
                  <Eye class="w-3.5 h-3.5 text-slate-400" />
                  <span class="font-medium">Window Visibility / Transparency ({Math.round(draft.stealth.opacity * 100)}%)</span>
                  <button type="button" onclick={() => toggleInfo('opacity')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <input
                  type="range"
                  min="0.35"
                  max="0.98"
                  step="0.03"
                  value={draft.stealth.opacity}
                  oninput={(e) => {
                    const next = clonePlain(draft);
                    next.stealth.opacity = Number(e.currentTarget.value);
                    commit(next);
                  }}
                  class="w-36 accent-emerald-400"
                />
              </div>
              {#if openInfoKey === 'opacity'}
                <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                  Lower makes the overlay more see-through so text behind it stays readable; higher makes answers easier to read.
                </p>
              {/if}
            {/if}
          </div>

          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-2">
              Global Shortcuts
            </div>
            <div class="grid grid-cols-2 gap-x-4 gap-y-1.5 text-[11px]">
              {#each GLOBAL_SHORTCUTS as sc (sc.keys)}
                <div class="flex items-center justify-between">
                  <span class="text-slate-300">{sc.action}</span>
                  <kbd class="font-mono text-[10px] px-1.5 py-0.5 rounded bg-white/10 text-emerald-200">{sc.keys}</kbd>
                </div>
              {/each}
            </div>
          </div>
        </div>
      {:else if activeTab === 'logs'}
        <div class="space-y-3">
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-2">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-emerald-300">
              Quick Start (0 to 10 Workflow)
            </div>
            <ol class="list-decimal list-inside space-y-1 text-[11px] text-slate-300 leading-relaxed">
              <li><strong class="text-white">Set an AI Key</strong> in <em>AI Models</em> (Gemini <span class="font-mono">AIza...</span>, Groq <span class="font-mono">gsk_...</span>, OpenRouter, or offline Ollama) and click <strong class="text-white">Test</strong>.</li>
              <li><strong class="text-white">Pick Answer Style & Language</strong> directly on the floating toolbar; drag empty spaces on the toolbar to move it anywhere.</li>
              <li><strong class="text-white">Whole Screen (<kbd class="font-mono">Ctrl+Shift+S</kbd>)</strong> or <strong class="text-white">Select Area (<kbd class="font-mono">Ctrl+Shift+A</kbd>)</strong> — opens Answer Box with loading indicator and puts clean comment-free code in the right Code Sidebar.</li>
              <li><strong class="text-white">Live Voice & Mic Chat (<kbd class="font-mono">Alt+R</kbd> or Mic icon in Chat)</strong> — opens Answer Box with live captions & voice dictation in the same session.</li>
              <li><strong class="text-white">One Connected Session</strong> — screen, snips, voice, dropped files, and follow-ups stay in the selected chat until deleted; switch chats with <strong class="text-white">&lt; &gt;</strong>.</li>
              <li><strong class="text-white">Auto-Type Controls</strong> — click <strong class="text-white">Type</strong> in the Code Sidebar and control it with <strong class="text-white">Play / Pause / End</strong> (or <kbd class="font-mono">Esc</kbd>).</li>
            </ol>
          </div>

          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 flex items-center justify-between gap-3 flex-wrap">
            <div>
              <div class="text-xs font-medium text-slate-100">Setup Wizard & Factory Defaults</div>
              <div class="text-[11px] text-slate-400">Re-run the welcome walkthrough or restore all app preferences to default values.</div>
            </div>
            <div class="flex items-center gap-2">
              {#if onRestartOnboarding}
                <button
                  type="button"
                  onclick={() => onRestartOnboarding?.()}
                  class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/30 px-2.5 py-1.5 text-[11px] font-medium text-emerald-100 cursor-pointer"
                >
                  <Sparkles class="w-3.5 h-3.5" />
                  Start from Onboarding
                </button>
              {/if}
              {#if onResetDefaults}
                <button
                  type="button"
                  onclick={handleResetDefaults}
                  class="inline-flex items-center gap-1.5 rounded-lg bg-white/10 hover:bg-white/20 px-2.5 py-1.5 text-[11px] font-medium text-slate-100 cursor-pointer"
                >
                  <RotateCcw class="w-3.5 h-3.5" />
                  Reset All Settings
                </button>
              {/if}
            </div>
          </div>

          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-2.5">
            <div class="flex items-center justify-between gap-2 flex-wrap">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-slate-300">
                Diagnostics Logger ({filteredLogs.length})
              </div>
              <div class="flex items-center gap-1">
                {#each ['ALL', 'ERROR', 'WARN', 'INFO'] as lvl (lvl)}
                  <button
                    type="button"
                    onclick={() => (logFilter = lvl as typeof logFilter)}
                    class="rounded px-2 py-0.5 text-[10px] font-mono cursor-pointer {logFilter === lvl
                      ? 'bg-emerald-500/25 text-emerald-200'
                      : 'bg-white/5 text-slate-400 hover:text-slate-200'}"
                  >
                    {lvl}
                  </button>
                {/each}
                <button
                  type="button"
                  onclick={() => onRefreshLogs?.()}
                  class="rounded p-1 bg-white/5 hover:bg-white/15 text-slate-300 cursor-pointer"
                  title="Refresh logs"
                >
                  <RefreshCw class="w-3 h-3" />
                </button>
                <button
                  type="button"
                  onclick={() => {
                    const dump = filteredLogs
                      .map((l) => `[${new Date(l.timestampMs).toISOString()}] [${l.level}] [${l.source}] ${l.message}`)
                      .join('\n');
                    onCopyText?.(dump || 'No logs recorded');
                  }}
                  class="rounded px-2 py-0.5 text-[10px] bg-white/5 hover:bg-white/15 text-slate-300 cursor-pointer"
                >
                  Copy
                </button>
                <button
                  type="button"
                  onclick={() => onClearLogs?.()}
                  class="rounded p-1 bg-rose-500/15 hover:bg-rose-500/30 text-rose-300 cursor-pointer"
                  title="Clear logs"
                >
                  <Trash2 class="w-3 h-3" />
                </button>
              </div>
            </div>

            <div class="max-h-52 overflow-y-auto hud-scroll rounded-lg border border-white/10 bg-black/45 p-2 font-mono text-[10px] space-y-1 select-text">
              {#if filteredLogs.length === 0}
                <div class="text-slate-500 py-4 text-center">No diagnostic entries matching filter.</div>
              {:else}
                {#each filteredLogs.slice().reverse() as log (log.id)}
                  <div class="leading-snug break-all">
                    <span class="text-slate-500">{new Date(log.timestampMs).toLocaleTimeString()}</span>
                    <span class="mx-1 {log.level === 'ERROR' ? 'text-rose-400' : log.level === 'WARN' ? 'text-amber-300' : 'text-emerald-300'}">[{log.level}]</span>
                    <span class="text-slate-400">{log.source}:</span>
                    <span class="text-slate-200 ml-1">{log.message}</span>
                  </div>
                {/each}
              {/if}
            </div>
          </div>
        </div>
      {:else}
        <div class="space-y-3.5">
          <!-- @OpenCluely V2 App Card -->
          <div class="rounded-2xl border border-emerald-400/20 bg-gradient-to-br from-emerald-500/12 via-white/[0.02] to-cyan-500/10 p-4 space-y-3">
            <div class="flex items-start justify-between gap-3 flex-wrap">
              <div class="flex items-center gap-3">
                <div class="h-10 w-10 rounded-xl bg-emerald-500/20 border border-emerald-400/35 flex items-center justify-center shrink-0">
                  <Sparkles class="w-5 h-5 text-emerald-300" />
                </div>
                <div>
                  <div class="flex items-center gap-2">
                    <h2 class="text-sm font-semibold text-white">@OpenCluely V2</h2>
                    <span class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-emerald-500/20 text-emerald-200">
                      v{updateState?.currentVersion ?? '2.0.3'}
                    </span>
                    <span class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-white/10 text-slate-300">
                      Windows x64
                    </span>
                  </div>
                  <p class="text-[11px] text-slate-300 mt-0.5">
                    100% private, screen-share invisible desktop AI copilot with zero telemetry or cloud accounts.
                  </p>
                </div>
              </div>

              {#if githubStats}
                <button
                  type="button"
                  onclick={() => onOpenUrl?.(githubStats.repoUrl)}
                  class="inline-flex items-center gap-2 rounded-full border border-white/15 bg-black/35 hover:bg-black/55 px-3 py-1 text-[10px] font-mono text-slate-200 cursor-pointer"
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

            <div class="grid grid-cols-2 gap-2 text-[11px] text-slate-300">
              <div class="rounded-lg border border-white/10 bg-black/25 px-3 py-2">
                <span class="font-medium text-white">Invisible Overlay:</span> Hidden from Zoom, Meet, Teams, Discord & OBS without stealing window focus.
              </div>
              <div class="rounded-lg border border-white/10 bg-black/25 px-3 py-2">
                <span class="font-medium text-white">Offline Voice & Screen:</span> Local Whisper audio + fast Windows OCR + Code Sidebar & Play/Pause typing.
              </div>
            </div>
          </div>

          <!-- Software Updates -->
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-4 space-y-2.5">
            <div class="flex items-center justify-between gap-2 flex-wrap">
              <div>
                <div class="text-xs font-semibold text-white">App Updates</div>
                <div class="text-[11px] text-slate-400">
                  {#if updateState?.status === 'available'}
                    New version <span class="font-mono text-emerald-300">v{updateState.availableVersion}</span> is ready to install.
                  {:else if updateState?.status === 'downloading'}
                    Downloading <span class="font-mono text-emerald-300">v{updateState.availableVersion}</span> ({updateState.percent}% · {(updateState.downloadedBytes / (1024 * 1024)).toFixed(1)}{updateState.totalBytes ? ` / ${(updateState.totalBytes / (1024 * 1024)).toFixed(1)}` : ''} MB)
                  {:else if updateState?.status === 'installing'}
                    Installing <span class="font-mono text-emerald-300">v{updateState.availableVersion}</span> and restarting...
                  {:else if updateState?.status === 'up_to_date'}
                    You are on the latest version (<span class="font-mono text-slate-200">v{updateState.currentVersion}</span>).
                  {:else if updateState?.status === 'checking'}
                    Checking GitHub Releases for a newer version...
                  {:else if updateState?.status === 'error'}
                    <span class="text-rose-300">{updateState.error}</span>
                  {:else}
                    Installed version <span class="font-mono text-slate-200">v{updateState?.currentVersion ?? '2.0.3'}</span>.
                  {/if}
                </div>
              </div>

              <div class="flex items-center gap-2 shrink-0">
                {#if updateState?.status === 'available' && onInstallUpdate}
                  <button
                    type="button"
                    onclick={() => onInstallUpdate?.()}
                    class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/35 px-3 py-1.5 text-[11px] font-medium text-emerald-100 cursor-pointer"
                  >
                    <Download class="w-3.5 h-3.5 text-emerald-300" />
                    Install v{updateState.availableVersion} & Restart
                  </button>
                {:else if updateState?.status === 'downloading' && updateState.canCancel && onCancelUpdate}
                  <button
                    type="button"
                    onclick={() => onCancelUpdate?.()}
                    class="inline-flex items-center gap-1.5 rounded-lg bg-rose-500/20 hover:bg-rose-500/30 border border-rose-400/30 px-3 py-1.5 text-[11px] font-medium text-rose-200 cursor-pointer"
                  >
                    <X class="w-3.5 h-3.5" />
                    Cancel Download
                  </button>
                {/if}
                {#if onCheckForUpdate}
                  <button
                    type="button"
                    disabled={updateState?.status === 'checking' || updateState?.status === 'downloading' || updateState?.status === 'installing'}
                    onclick={() => onCheckForUpdate?.()}
                    class="inline-flex items-center gap-1.5 rounded-lg bg-white/10 hover:bg-white/20 disabled:opacity-50 px-3 py-1.5 text-[11px] font-medium text-slate-100 cursor-pointer disabled:cursor-not-allowed"
                  >
                    <RefreshCw class="w-3.5 h-3.5 {updateState?.status === 'checking' ? 'animate-spin' : ''}" />
                    {updateState?.status === 'checking' ? 'Checking...' : 'Check for Updates'}
                  </button>
                {/if}
              </div>
            </div>

            {#if updateState?.status === 'downloading'}
              <div class="h-1.5 w-full rounded-full bg-white/10 overflow-hidden">
                <div
                  class="h-full bg-emerald-400 transition-all duration-150"
                  style="width: {updateState.percent}%"
                ></div>
              </div>
            {/if}

            {#if updateState?.status === 'available' && updateState.releaseNotes}
              <div class="rounded-lg border border-white/10 bg-black/30 p-2.5 text-[11px] text-slate-300 whitespace-pre-wrap max-h-28 overflow-y-auto">
                {updateState.releaseNotes}
              </div>
            {/if}
          </div>

          <!-- Author Card (@TechyCSR) -->
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-4 space-y-2.5">
            <div class="flex items-center justify-between gap-2 flex-wrap">
              <div>
                <div class="text-[10px] font-mono uppercase tracking-wider text-emerald-300">Author & Maintainer</div>
                <div class="text-sm font-semibold text-white mt-0.5">@TechyCSR</div>
              </div>
              <span class="text-[10px] font-mono px-2 py-0.5 rounded bg-white/10 text-slate-300">Open Source Creator</span>
            </div>
            <p class="text-[11px] text-slate-300 leading-relaxed">
              Built & maintained by <strong class="text-white">@TechyCSR</strong> — focused on fast, private, local-first desktop AI tools built in Rust, Tauri, and Svelte.
            </p>
            <div class="flex items-center gap-2 flex-wrap pt-0.5">
              <button
                type="button"
                onclick={() => onOpenUrl?.('https://techycsr.dev')}
                class="rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-400/30 px-3 py-1.5 text-[11px] font-medium text-emerald-100 cursor-pointer"
              >
                Website · techycsr.dev
              </button>
              <button
                type="button"
                onclick={() => onOpenUrl?.('https://github.com/TechyCSR')}
                class="rounded-lg bg-white/10 hover:bg-white/20 px-3 py-1.5 text-[11px] font-medium text-slate-100 cursor-pointer"
              >
                GitHub · @TechyCSR
              </button>
              <button
                type="button"
                onclick={() => onOpenUrl?.('https://github.com/TechyCSR/OpenCluely')}
                class="rounded-lg bg-white/10 hover:bg-white/20 px-3 py-1.5 text-[11px] font-medium text-slate-100 cursor-pointer"
              >
                OpenCluely Repo
              </button>
              <button
                type="button"
                onclick={() => onOpenUrl?.('https://x.com/OpenCluely')}
                class="rounded-lg bg-white/10 hover:bg-white/20 px-3 py-1.5 text-[11px] font-medium text-slate-100 cursor-pointer"
              >
                X · @OpenCluely
              </button>
            </div>
          </div>

          <!-- Windows Compatibility Notes -->
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-1.5 text-[11px] text-slate-400">
            <div class="text-[10px] font-semibold uppercase tracking-wider text-slate-300">Windows Notes</div>
            <p>
              <strong class="text-slate-200">Administrator Windows:</strong> Windows blocks standard apps from auto-typing into apps running as Administrator. If blocked, OpenCluely copies your snippet to clipboard automatically so you can press <kbd class="font-mono text-slate-200">Ctrl+V</kbd>.
            </p>
            <p>
              <strong class="text-slate-200">SmartScreen on Direct Downloads:</strong> Unsigned public builds show <em>More info → Run anyway</em> on first install until signed with an Authenticode certificate.
            </p>
          </div>
        </div>
      {/if}
    </div>

    <!-- Footer -->
    <div class="px-4 py-2 border-t border-white/10 bg-black/25 flex items-center justify-between text-[10px] text-slate-500 shrink-0">
      <span>@OpenCluely V2 · 100% Local & Private</span>
      <div class="flex items-center gap-3">
        <button
          type="button"
          onclick={() => onOpenUrl?.('https://techycsr.dev')}
          class="hover:text-emerald-300 transition-colors cursor-pointer"
        >
          @TechyCSR
        </button>
        <button
          type="button"
          onclick={() => onOpenUrl?.('https://x.com/OpenCluely')}
          class="hover:text-emerald-300 transition-colors cursor-pointer"
        >
          X @OpenCluely
        </button>
      </div>
    </div>
  </div>
</div>
