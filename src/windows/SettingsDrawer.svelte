<script lang="ts">
  import { untrack } from 'svelte';
  import {
    BookOpen,
    Check,
    Cpu,
    Download,
    Eye,
    FileText,
    Info,
    Keyboard,
    Mic,
    Pause,
    Play,
    Power,
    RefreshCw,
    RotateCcw,
    ShieldCheck,
    Sparkles,
    Star,
    Trash2,
    Upload,
    X,
  } from 'lucide-svelte';
  import { version as packageVersion } from '../../package.json';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import ModelPicker from '../components/ModelPicker.svelte';
  import { clonePlain } from '../lib/clone';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { getGlobalShortcutsForOs, getOsLabels, type MacosPermissionsStatus } from '../lib/platform';
  import {
    BUILTIN_SKILLS,
    CODING_LANGUAGES,
    PROVIDER_PRESETS,
  } from '../lib/catalog';
  import type {
    AppSettings,
    AppUpdateState,
    AttachedDocument,
    CandidateProfile,
    GitHubRepoStats,
    LlmProviderId,
    LogEntry,
    ModelDownloadProgress,
    ParsedDocument,
    ProviderRoute,
    ResponseSpeedMode,
    RouteTestReport,
    StealthStatus,
    WhisperModelId,
    WhisperModelSpec,
  } from '../lib/types';

  interface Props {
    platformOs?: string;
    macosPermissions?: MacosPermissionsStatus | null;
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
    onRequestMacosPermission?: (kind: 'screen' | 'accessibility' | 'microphone') => void;
    onRefreshMacosPermissions?: () => void;
    onSave: (next: AppSettings) => void;
    onSaveKey: (provider: string, key: string) => void;
    onVerifyKey?: (provider: LlmProviderId, key?: string, baseUrl?: string) => Promise<string>;
    onDownloadWhisper: (modelId: WhisperModelId) => void;
    onPauseDownload?: () => void;
    onResumeDownload?: () => void;
    onCancelDownload?: () => void;
    onCheckForUpdate?: () => void;
    onInstallUpdate?: () => void;
    onCancelUpdate?: () => void;
    /** Model ids that the provider lists; throws with the reason on failure. */
    onListModels?: (provider: LlmProviderId, key?: string, baseUrl?: string) => Promise<string[]>;
    onListLiveModels?: (apiKey?: string) => Promise<string[]>;
    onRefreshLogs?: () => void;
    onClearLogs?: () => void;
    onCopyText?: (text: string) => void;
    onOpenUrl?: (url: string) => void;
    /** Sends one short prompt through a route; throws with the reason on failure. */
    onTestRoute?: (route: ProviderRoute, key?: string) => Promise<RouteTestReport>;
    onSaveProfile: (profile: CandidateProfile) => void;
    onParseDocumentFile?: (file: File) => Promise<ParsedDocument>;
    onDistillProfile?: (profile: CandidateProfile) => Promise<string>;
    onResetDefaults?: () => void;
    onRestartOnboarding?: () => void;
    onClose: () => void;
    onQuit: () => void;
  }

  let {
    platformOs = 'windows',
    macosPermissions = null,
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
    onRequestMacosPermission,
    onRefreshMacosPermissions,
    onSave,
    onSaveKey,
    onVerifyKey,
    onDownloadWhisper,
    onPauseDownload,
    onResumeDownload,
    onCancelDownload,
    onCheckForUpdate,
    onInstallUpdate,
    onCancelUpdate,
    onListModels,
    onListLiveModels,
    onRefreshLogs,
    onClearLogs,
    onCopyText,
    onOpenUrl,
    onTestRoute,
    onSaveProfile,
    onParseDocumentFile,
    onDistillProfile,
    onResetDefaults,
    onRestartOnboarding,
    onClose,
    onQuit,
  }: Props = $props();

  let activeTab = $state<'models' | 'voice' | 'skills' | 'stealth' | 'logs' | 'about'>('models');
  const osLabels = $derived(getOsLabels(platformOs));
  const osShortcuts = $derived(getGlobalShortcutsForOs(platformOs));
  let logFilter = $state<'ALL' | 'ERROR' | 'WARN' | 'INFO'>('ALL');
  let openInfoKey = $state<string | null>(null);
  let resetBanner = $state<string | null>(null);
  let draft = $state<AppSettings>(untrack(() => clonePlain(settings)));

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
  let profileStatus = $state<string | null>(null);
  let profileStatusError = $state(false);
  let profileStatusTimer: ReturnType<typeof setTimeout> | null = null;
  let distillingProfile = $state(false);
  let resumeFileInput = $state<HTMLInputElement | null>(null);
  let extraFileInputs = $state<Record<number, HTMLInputElement | null>>({});
  let keyInputs = $state<Record<string, string>>({});
  let keyStatus = $state<string | null>(null);
  let keyStatusError = $state(false);
  let verifyingProvider = $state<string | null>(null);
  let routeTests = $state<Record<string, { ok: boolean; text: string }>>({});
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

  function setProfileNotice(msg: string, isError = false) {
    profileStatusError = isError;
    profileStatus = msg;
    if (profileStatusTimer) clearTimeout(profileStatusTimer);
    profileStatusTimer = setTimeout(() => {
      profileStatus = null;
    }, 4000);
  }

  async function parseAttachedFile(file: File): Promise<ParsedDocument> {
    if (file.size > 20 * 1024 * 1024) {
      throw new Error(`File \`${file.name}\` exceeds 20 MB limit`);
    }
    if (onParseDocumentFile) {
      return onParseDocumentFile(file);
    }
    const text = await file.text();
    const trimmed = text.trim();
    const words = trimmed ? trimmed.split(/\s+/).length : 0;
    const ext = file.name.split('.').pop()?.toLowerCase() ?? 'txt';
    return {
      fileName: file.name,
      extension: ext,
      text: trimmed,
      wordCount: words,
      truncated: false,
    };
  }

  async function handleResumeFilePick(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      const parsed = await parseAttachedFile(file);
      const next: CandidateProfile = {
        ...clonePlain(profileDraft),
        resumeSummary: parsed.text,
        resumeFileName: parsed.fileName,
      };
      profileDraft = next;
      onSaveProfile(next);
      setProfileNotice(`Attached ${parsed.fileName} (${parsed.wordCount} words)`);
    } catch (err) {
      setProfileNotice(err instanceof Error ? err.message : String(err), true);
    }
  }

  function addExtraDocSlot() {
    const existing = clonePlain(profileDraft.extraDocs ?? []);
    if (existing.length >= 2) return;
    existing.push({
      id: `doc-${Date.now()}-${existing.length + 1}`,
      label: existing.length === 0 ? 'Project / Role Context' : 'Additional Reference',
      fileName: '',
      content: '',
    });
    profileDraft = { ...clonePlain(profileDraft), extraDocs: existing };
  }

  function removeExtraDocSlot(idx: number) {
    const nextDocs = clonePlain(profileDraft.extraDocs ?? []).filter((_, i) => i !== idx);
    const next: CandidateProfile = { ...clonePlain(profileDraft), extraDocs: nextDocs };
    profileDraft = next;
    onSaveProfile(next);
  }

  async function handleExtraDocFilePick(idx: number, e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      const parsed = await parseAttachedFile(file);
      const docs = clonePlain(profileDraft.extraDocs ?? []);
      const baseDoc: AttachedDocument = docs[idx] ?? {
        id: `doc-${Date.now()}-${idx + 1}`,
        label: parsed.fileName.replace(/\.[^.]+$/, ''),
        fileName: parsed.fileName,
        content: parsed.text,
      };
      docs[idx] = {
        ...baseDoc,
        label: baseDoc.label.trim() || parsed.fileName.replace(/\.[^.]+$/, ''),
        fileName: parsed.fileName,
        content: parsed.text,
      };
      const next: CandidateProfile = { ...clonePlain(profileDraft), extraDocs: docs };
      profileDraft = next;
      onSaveProfile(next);
      setProfileNotice(`Attached ${parsed.fileName} (${parsed.wordCount} words)`);
    } catch (err) {
      setProfileNotice(err instanceof Error ? err.message : String(err), true);
    }
  }

  async function handleDistillProfile() {
    if (!onDistillProfile) return;
    distillingProfile = true;
    try {
      const brief = await onDistillProfile(clonePlain(profileDraft));
      const next: CandidateProfile = {
        ...clonePlain(profileDraft),
        distilledBrief: brief,
      };
      profileDraft = next;
      onSaveProfile(next);
      setProfileNotice('Generated & saved AI context brief');
    } catch (err) {
      setProfileNotice(err instanceof Error ? err.message : String(err), true);
    } finally {
      distillingProfile = false;
    }
  }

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
    keyStatus = `Saved ${label} key in ${osLabels.credStore}`;
    setTimeout(() => {
      keyStatus = null;
    }, 3200);
  }

  async function testKeyInput(provider: LlmProviderId, label: string, baseUrl?: string) {
    if (!onVerifyKey) return;
    verifyingProvider = provider;
    keyStatusError = false;
    keyStatus = `Testing ${label}...`;
    const typed = (keyInputs[provider] ?? '').trim() || undefined;
    let verified = false;
    try {
      const okMsg = await onVerifyKey(provider, typed, baseUrl);
      verified = true;
      if (typed) {
        onSaveKey(provider, typed);
        keyInputs[provider] = '';
      }
      keyStatusError = false;
      keyStatus = okMsg;
    } catch (err) {
      keyStatusError = true;
      keyStatus = `${label}: ${err instanceof Error ? err.message : String(err)}`;
    }
    try {
      const routeOk = await testRoute(provider, typed);
      if (!verified && routeOk && typed) {
        onSaveKey(provider, typed);
        keyInputs[provider] = '';
        keyStatusError = false;
        keyStatus = `${label} chat verified and key saved`;
      }
    } finally {
      verifyingProvider = null;
    }
  }

  /**
   * A key check only reads the model list. One short prompt with the route's model shows the
   * real chat result: no credits, a retired model, or a Base URL that is not a chat API.
   */
  async function testRoute(provider: LlmProviderId, typedKey?: string): Promise<boolean> {
    const route = draft.routes.find((r) => r.provider === provider);
    if (!route || !onTestRoute) return false;
    routeTests[provider] = { ok: true, text: `Sending a short prompt to ${route.model}...` };
    try {
      const report = await onTestRoute(clonePlain(route), typedKey);
      const seconds = (report.elapsedMs / 1000).toFixed(1);
      routeTests[provider] = {
        ok: true,
        text: `Chat OK: ${route.model} replied "${report.reply}" in ${seconds} s`,
      };
      return true;
    } catch (err) {
      routeTests[provider] = {
        ok: false,
        text: `Chat failed: ${err instanceof Error ? err.message : String(err)}`,
      };
      return false;
    }
  }

  const filteredLogs = $derived(
    logFilter === 'ALL' ? logs : logs.filter((entry) => entry.level === logFilter)
  );

  function commit(next: AppSettings) {
    draft = next;
    lastSettingsJson = JSON.stringify(next);
    onSave(clonePlain(next));
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.defaultPrevented) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    }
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
            title="New version available: click to download, install, and restart"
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
              ? (updateState.error ?? 'Update check failed. Click to retry')
              : updateState?.status === 'up_to_date'
                ? `On latest version (v${updateState.currentVersion}). Click to check again`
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
          <div class="rounded-xl border border-emerald-400/20 bg-emerald-500/[0.04] p-3 flex flex-col gap-2">
            <div class="flex items-center justify-between gap-3">
              <div>
                <div class="font-medium text-emerald-200">Response Speed &amp; Reasoning</div>
                <div class="text-[11px] text-slate-400">Applies across Gemini 2.5/3, OpenAI o-series/GPT-5, Groq, Anthropic, &amp; OpenRouter</div>
              </div>
              <div class="inline-flex rounded-lg border border-white/10 bg-black/35 p-0.5 shrink-0">
                {#each [
                  { id: 'instant', label: 'Instant' },
                  { id: 'balanced', label: 'Balanced' },
                  { id: 'deep', label: 'Deep' },
                ] as mode (mode.id)}
                  <button
                    type="button"
                    aria-pressed={draft.responseSpeed === mode.id}
                    onclick={() => {
                      const next = clonePlain(draft);
                      next.responseSpeed = mode.id as ResponseSpeedMode;
                      commit(next);
                    }}
                    class="rounded-md px-2.5 py-1 text-[10px] font-medium transition-colors cursor-pointer {draft.responseSpeed === mode.id
                      ? 'bg-emerald-500/25 text-emerald-100 border border-emerald-400/35'
                      : 'text-slate-400 hover:text-slate-200'}"
                  >
                    {mode.label}
                  </button>
                {/each}
              </div>
            </div>
            <p class="text-[10px] text-slate-400">
              Balanced uses light reasoning for crisp, reliable answers; Instant minimizes thinking budgets &amp; fires early live drafts; Deep unlocks full reasoning.
            </p>
          </div>

          <div class="flex items-center justify-between gap-2">
            <p class="text-[11px] text-slate-400">
              Enable ordered fallback providers. Keys save directly into {osLabels.credStore}.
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
                <ModelPicker
                  value={route.model}
                  providerName={preset?.name ?? route.provider}
                  listSource={`${route.baseUrl ?? ''}|${hasStoredKey}`}
                  loadModels={onListModels
                    ? () =>
                        onListModels(
                          route.provider,
                          (keyInputs[route.provider] ?? '').trim() || undefined,
                          route.baseUrl
                        )
                    : undefined}
                  onChange={(model) => {
                    const next = clonePlain(draft);
                    next.routes[idx].model = model;
                    commit(next);
                  }}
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
                        title="Checks the key, then sends one short prompt with this route's model"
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
                        title="Checks the key, then sends one short prompt with this route's model"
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
                      title="Checks the key, then sends one short prompt with this route's model"
                      class="rounded-lg bg-white/10 hover:bg-cyan-500/25 disabled:opacity-40 px-2 py-1.5 text-[11px] text-slate-200 cursor-pointer"
                    >
                      {verifyingProvider === 'custom' ? '...' : 'Test'}
                    </button>
                  {/if}
                </div>
              {/if}
              {#if routeTests[route.provider]}
                {@const test = routeTests[route.provider]}
                <p
                  data-testid="route-test-{route.provider}"
                  class="text-[10px] leading-snug break-words {test.ok ? 'text-emerald-300' : 'text-rose-300'}"
                >
                  {test.text}
                </p>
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
                  { id: 'deepgram', label: 'Deepgram Streaming (Flux / Nova-3)' },
                  { id: 'azure_rest', label: 'Azure Speech' },
                  { id: 'gemini_live', label: 'Gemini Live (Real-Time)' },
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
                Choose Offline Voice to convert speech to text privately on your PC with zero API cost, or pick a cloud service if you already have a key. Gemini Live streams your audio to Google while you listen, so captions appear as people speak. It uses the Gemini key from the AI Models tab.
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
                  <span>Live Captions</span>
                  <button type="button" onclick={() => toggleInfo('liveCaptions')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Show words while they are spoken (heavier on CPU/GPU)</div>
              </div>
              <input
                type="checkbox"
                checked={draft.liveCaptions}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.liveCaptions = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'liveCaptions'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                On: the speech engine re-reads the sentence about every second to show live text. Off: each sentence is transcribed once, when it ends, so a local Whisper model does several times less work. Gemini Live streams all audio either way; Off only hides its live words. Applies right away, even while listening.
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
                min="300"
                max="3200"
                step="50"
                value={draft.vadSilenceMs}
                oninput={(e) => {
                  draft.vadSilenceMs = Number(e.currentTarget.value);
                }}
                onchange={(e) => {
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
                <span class="text-[10px] font-mono {apiKeysConfigured.gemini ? 'text-emerald-300' : 'text-amber-300'}">
                  {apiKeysConfigured.gemini ? 'Gemini Key Stored' : 'Gemini Key Needed (AI Models tab)'}
                </span>
              </div>
              <ModelPicker
                value={draft.geminiLiveModel}
                providerName="Gemini Live Transcribe"
                inputAriaLabel="Gemini Live Model"
                placeholder="gemini-3.5-transcribe-live"
                emptyText="No live transcription models listed for this Gemini key."
                listSource={`${apiKeysConfigured.gemini}|${(keyInputs.gemini ?? '').trim()}`}
                loadModels={onListLiveModels
                  ? () => onListLiveModels((keyInputs.gemini ?? '').trim() || undefined)
                  : undefined}
                onChange={(model) => {
                  const next = clonePlain(draft);
                  next.geminiLiveModel = model;
                  commit(next);
                }}
              />
              <p class="text-[10px] text-slate-400">
                Your mic and the speaker audio each get their own live transcribe session, so captions keep the right speaker. Sessions renew automatically before Google's 10-minute limit.
              </p>
            </div>
          {/if}

          <div class="pt-2 border-t border-white/10 space-y-2.5">
            <div class="flex items-center justify-between text-[11px]">
              <span class="font-medium text-emerald-200">Auto-Answer &amp; Live Dialogue</span>
              <span class="text-[10px] text-slate-400">Hands-free live answers</span>
            </div>

            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="flex items-center gap-1.5 font-medium">
                  <span>Auto-Answer Spoken Questions</span>
                  <button type="button" onclick={() => toggleInfo('liveAutoAnswer')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                    <Info class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div class="text-[11px] text-slate-400">Automatically answer genuine interviewer questions on Speaker audio</div>
              </div>
              <input
                type="checkbox"
                aria-label="Auto-Answer Spoken Questions"
                checked={draft.liveAutoAnswer}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.liveAutoAnswer = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
            {#if openInfoKey === 'liveAutoAnswer'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Works across Offline Whisper, Groq, Deepgram, Azure, and Gemini Live. Ignores greetings or filler ("okay", "sounds good"), cancels older streams if interrupted, and keeps both speakers in rolling dialogue context.
              </p>
            {/if}

            <div class="flex items-center justify-between gap-4">
              <div>
                <div class="font-medium">Speakable Teleprompter Style</div>
                <div class="text-[11px] text-slate-400">Start live answers with one natural first-person spoken opener + crisp bullets</div>
              </div>
              <input
                type="checkbox"
                aria-label="Speakable Teleprompter Style"
                checked={draft.liveTeleprompterStyle}
                onchange={(e) => {
                  const next = clonePlain(draft);
                  next.liveTeleprompterStyle = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400 cursor-pointer"
              />
            </div>
          </div>

          <div class="pt-2 border-t border-white/10 space-y-2">
            <div class="flex items-center gap-1.5 font-medium">
              <span>Offline Voice Models (No Key Needed)</span>
              <button type="button" onclick={() => toggleInfo('whisperModels')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                <Info class="w-3.5 h-3.5" />
              </button>
            </div>
            {#if openInfoKey === 'whisperModels'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Download once to turn speech into text locally on your PC. Small (~190 MB) works well on any laptop; Base (~60 MB) is fastest.
              </p>
            {/if}
            {#each whisperModels as model (model.id)}
              <div class="flex items-center justify-between rounded-lg border border-white/10 bg-black/25 px-3 py-2">
                <div>
                  <div class="font-mono text-[11px] text-slate-200">
                    {model.id} <span class="text-slate-400">· ~{model.approxMb} MB</span>
                  </div>
                  <div class="text-[10px] text-slate-400">{model.filename}</div>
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
                    <span class="text-[10px] font-mono text-emerald-300">Ready</span>
                  {:else}
                    <button
                      type="button"
                      disabled={Boolean(downloadProgress && !downloadProgress.done && downloadProgress.status === 'downloading')}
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
              <div class="text-[11px] text-slate-400">{CODING_LANGUAGES.length} languages supported</div>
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
                How it works: every 2.5s it captures your full desktop, computes a fast sampled pixel hash, and triggers OCR/AI whenever pixels differ from the last frame. Can fire when switching tabs or flickering, so manual Snap ({osLabels.snapKey}) or Snip ({osLabels.snipKey}) stays exact.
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
                How it works: when enabled and ticked on a snippet in the Code Sidebar, OpenCluely installs a temporary {osLabels.isMac ? 'CGEventTap keyboard hook' : 'low-level keyboard hook'} that intercepts printable keys (ignoring system modifier chords) and types one character of the selected snippet per tap, matching your exact hand pace and pausing whenever you stop. Press Esc or untick the snippet box to stop anytime.
              </p>
            {/if}
          </div>

          <div class="pt-3 border-t border-white/10 space-y-2.5">
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-1.5 font-medium">
                <span>Your Resume &amp; Role Context (Optional)</span>
                <button type="button" onclick={() => toggleInfo('profile')} class="text-slate-400 hover:text-emerald-300 cursor-pointer" title="What does this do?">
                  <Info class="w-3.5 h-3.5" />
                </button>
              </div>
              <div class="flex items-center gap-1.5">
                <input
                  bind:this={resumeFileInput}
                  type="file"
                  accept=".pdf,.docx,.doc,.txt,.md,.markdown"
                  onchange={handleResumeFilePick}
                  class="hidden"
                />
                <button
                  type="button"
                  onclick={() => resumeFileInput?.click()}
                  class="inline-flex items-center gap-1 rounded-lg bg-white/10 hover:bg-emerald-500/20 px-2.5 py-1 text-[10px] font-medium text-emerald-200 cursor-pointer"
                >
                  <Upload class="w-3 h-3" /> Attach Resume (PDF/DOCX/DOC)
                </button>
              </div>
            </div>
            {#if openInfoKey === 'profile'}
              <p class="text-[10px] text-emerald-200/90 bg-emerald-500/10 rounded-lg px-2.5 py-1.5">
                Saved locally on your PC so AI answers naturally in first person using your real projects, metrics, and role terminology. Supports attaching or dropping PDF, DOCX, legacy DOC, TXT, and Markdown files.
              </p>
            {/if}
            {#if profileDraft.resumeFileName}
              <div class="flex items-center justify-between rounded-lg border border-emerald-400/25 bg-emerald-500/10 px-2.5 py-1 text-[10px] text-emerald-200">
                <span class="inline-flex items-center gap-1.5 truncate">
                  <FileText class="w-3 h-3 shrink-0" />
                  <span class="truncate">{profileDraft.resumeFileName}</span>
                </span>
                <button
                  type="button"
                  onclick={() => {
                    const next: CandidateProfile = {
                      ...clonePlain(profileDraft),
                      resumeFileName: '',
                      resumeSummary: '',
                    };
                    profileDraft = next;
                    onSaveProfile(next);
                  }}
                  class="text-slate-300 hover:text-rose-200 ml-2 cursor-pointer"
                  title="Clear attached resume"
                >
                  <X class="w-3 h-3" />
                </button>
              </div>
            {/if}
            <input
              type="text"
              aria-label="Target Role"
              bind:value={profileDraft.targetRole}
              placeholder="Target Role (e.g. Senior Systems Engineer)"
              class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50"
            />
            <textarea
              rows="3"
              aria-label="Resume Summary"
              bind:value={profileDraft.resumeSummary}
              placeholder="Attach PDF/DOC/DOCX above or paste key resume highlights / project details..."
              class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50 resize-none"
            ></textarea>
            <textarea
              rows="3"
              aria-label="Job Description"
              bind:value={profileDraft.jobDescription}
              placeholder="Paste target job description / requirements (stored strictly locally)..."
              class="w-full rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50 resize-none"
            ></textarea>

            <!-- Up to 2 Additional Context Documents (Full JD, Project Architecture, Company Notes) -->
            <div class="pt-1 space-y-2">
              <div class="flex items-center justify-between">
                <span class="text-[11px] font-medium text-slate-300">Additional Context Documents (Up to 2)</span>
                {#if (profileDraft.extraDocs?.length ?? 0) < 2}
                  <button
                    type="button"
                    onclick={addExtraDocSlot}
                    class="rounded-lg bg-white/10 hover:bg-cyan-500/20 px-2 py-0.5 text-[10px] font-medium text-cyan-200 cursor-pointer"
                  >
                    + Add Document
                  </button>
                {/if}
              </div>
              {#each profileDraft.extraDocs ?? [] as doc, docIdx (doc.id)}
                <div class="rounded-lg border border-white/10 bg-black/25 p-2.5 space-y-1.5">
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      aria-label={`Additional Document ${docIdx + 1} Label`}
                      bind:value={doc.label}
                      placeholder="Label (e.g. Full JD or Project Architecture)"
                      class="flex-1 rounded border border-white/10 bg-black/40 px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-emerald-400/50"
                    />
                    <input
                      bind:this={extraFileInputs[docIdx]}
                      type="file"
                      accept=".pdf,.docx,.doc,.txt,.md,.markdown"
                      onchange={(e) => void handleExtraDocFilePick(docIdx, e)}
                      class="hidden"
                    />
                    <button
                      type="button"
                      onclick={() => extraFileInputs[docIdx]?.click()}
                      class="inline-flex items-center gap-1 rounded bg-white/10 hover:bg-emerald-500/20 px-2 py-1 text-[10px] text-emerald-200 cursor-pointer"
                    >
                      <Upload class="w-3 h-3" /> File
                    </button>
                    <button
                      type="button"
                      onclick={() => removeExtraDocSlot(docIdx)}
                      class="rounded p-1 text-slate-400 hover:text-rose-300 hover:bg-rose-500/15 cursor-pointer"
                      title="Remove document"
                    >
                      <Trash2 class="w-3.5 h-3.5" />
                    </button>
                  </div>
                  {#if doc.fileName}
                    <div class="text-[10px] text-cyan-300/90 font-mono truncate">Attached: {doc.fileName}</div>
                  {/if}
                  <textarea
                    rows="2"
                    aria-label={`Additional Document ${docIdx + 1}`}
                    bind:value={doc.content}
                    placeholder="Attached document text or extra notes for AI..."
                    class="w-full rounded border border-white/10 bg-black/40 px-2 py-1 text-[11px] text-slate-200 outline-none focus:border-emerald-400/50 resize-none"
                  ></textarea>
                </div>
              {/each}
            </div>

            {#if profileDraft.distilledBrief}
              <div class="rounded-lg border border-emerald-400/25 bg-emerald-500/[0.06] p-2.5 space-y-1">
                <div class="flex items-center justify-between text-[10px]">
                  <span class="font-medium text-emerald-200">AI Context Brief (Injected First for Fast Grounding)</span>
                  <button
                    type="button"
                    onclick={() => {
                      const next: CandidateProfile = { ...clonePlain(profileDraft), distilledBrief: '' };
                      profileDraft = next;
                      onSaveProfile(next);
                    }}
                    class="text-slate-400 hover:text-rose-300 cursor-pointer"
                  >
                    Clear Brief
                  </button>
                </div>
                <textarea
                  rows="3"
                  aria-label="Distilled Context Brief"
                  bind:value={profileDraft.distilledBrief}
                  class="w-full rounded border border-white/10 bg-black/40 px-2 py-1 text-[11px] text-slate-200 outline-none focus:border-emerald-400/50 resize-none"
                ></textarea>
              </div>
            {/if}

            <div class="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onclick={() => {
                  onSaveProfile(clonePlain(profileDraft));
                  setProfileNotice('Saved profile locally');
                }}
                class="rounded-lg bg-emerald-500/20 hover:bg-emerald-500/35 px-3 py-1 text-[11px] font-medium text-emerald-200 cursor-pointer"
              >
                Save Local Profile
              </button>
              {#if onDistillProfile}
                <button
                  type="button"
                  disabled={distillingProfile}
                  onclick={() => void handleDistillProfile()}
                  class="inline-flex items-center gap-1 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 disabled:opacity-45 px-2.5 py-1 text-[11px] font-medium text-cyan-200 cursor-pointer"
                  title="Creates a concise grounded fact sheet from your resume, JD, and extra docs for faster live answers"
                >
                  <Sparkles class="w-3 h-3" />
                  <span>{distillingProfile ? 'Distilling...' : 'Distill Context with AI'}</span>
                </button>
              {/if}
              {#if profileStatus}
                <span class="text-[11px] {profileStatusError ? 'text-rose-300' : 'text-emerald-300'}">{profileStatus}</span>
              {/if}
            </div>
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
                  Lets you click buttons behind OpenCluely without moving it. Press {osLabels.clickThroughKey} anytime to turn clicks back on. Settings stays clickable.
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
              {#each osShortcuts as sc (sc.keys)}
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
              <li><strong class="text-white">Whole Screen (<kbd class="font-mono">{osLabels.snapKey}</kbd>)</strong> or <strong class="text-white">Select Area (<kbd class="font-mono">{osLabels.snipKey}</kbd>)</strong>: opens Answer Box with loading indicator and puts clean comment-free code in the right Code Sidebar.</li>
              <li><strong class="text-white">Live Voice & Mic Chat (<kbd class="font-mono">{osLabels.micKey}</kbd> or Mic icon in Chat)</strong>: opens Answer Box with live captions & voice dictation in the same session.</li>
              <li><strong class="text-white">One Connected Session</strong>: screen, snips, voice, dropped files, and follow-ups stay in the selected chat until deleted; switch chats with <strong class="text-white">&lt; &gt;</strong>.</li>
              <li><strong class="text-white">Auto-Type Controls</strong>: click <strong class="text-white">Type</strong> in the Code Sidebar and control it with <strong class="text-white">Play / Pause / End</strong> (or <kbd class="font-mono">Esc</kbd>).</li>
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
                      v{updateState?.currentVersion ?? packageVersion}
                    </span>
                    <span class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-white/10 text-slate-300">
                      {osLabels.osBadge}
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
                <span class="font-medium text-white">Offline Voice & Screen:</span> Local Whisper audio + fast {osLabels.ocrEngineName} + Code Sidebar & Play/Pause typing.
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
                    Installed version <span class="font-mono text-slate-200">v{updateState?.currentVersion ?? packageVersion}</span>.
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
              Built & maintained by <strong class="text-white">@TechyCSR</strong>. Focused on fast, private, local-first desktop AI tools built in Rust, Tauri, and Svelte.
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

          {#if osLabels.isMac}
            <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-2 text-[11px] text-slate-400">
              <div class="flex items-center justify-between">
                <div class="text-[10px] font-semibold uppercase tracking-wider text-slate-300">macOS Permissions & Notes</div>
                {#if onRefreshMacosPermissions}
                  <button type="button" onclick={() => onRefreshMacosPermissions?.()} class="text-[10px] text-cyan-300 hover:underline cursor-pointer">
                    Refresh Status
                  </button>
                {/if}
              </div>
              {#if macosPermissions}
                <div class="flex flex-wrap gap-2 text-[10px]">
                  <button
                    type="button"
                    onclick={() => onRequestMacosPermission?.('screen')}
                    class="rounded-lg border border-white/10 bg-black/30 px-2.5 py-1 hover:border-cyan-400/40 cursor-pointer"
                  >
                    Screen Recording: <span class={macosPermissions.screenRecording ? 'text-emerald-300' : 'text-amber-300'}>{macosPermissions.screenRecording ? 'Granted' : 'Enable'}</span>
                  </button>
                  <button
                    type="button"
                    onclick={() => onRequestMacosPermission?.('microphone')}
                    class="rounded-lg border border-white/10 bg-black/30 px-2.5 py-1 hover:border-cyan-400/40 cursor-pointer"
                  >
                    Microphone: <span class={macosPermissions.microphone === 'granted' ? 'text-emerald-300' : 'text-amber-300'}>{macosPermissions.microphone === 'granted' ? 'Granted' : macosPermissions.microphone}</span>
                  </button>
                  <button
                    type="button"
                    onclick={() => onRequestMacosPermission?.('accessibility')}
                    class="rounded-lg border border-white/10 bg-black/30 px-2.5 py-1 hover:border-cyan-400/40 cursor-pointer"
                  >
                    Accessibility (Auto-Type): <span class={macosPermissions.accessibility ? 'text-emerald-300' : 'text-amber-300'}>{macosPermissions.accessibility ? 'Granted' : 'Enable'}</span>
                  </button>
                </div>
              {/if}
              <p>
                <strong class="text-slate-200">Accessibility Fallback:</strong> If Accessibility is not enabled for Auto-Type, OpenCluely copies your snippet automatically so you can press <kbd class="font-mono text-slate-200">Cmd+V</kbd>.
              </p>
              <p>
                <strong class="text-slate-200">Gatekeeper on Direct Builds:</strong> If an unsigned <code class="font-mono">.dmg</code> build shows a Gatekeeper warning, right-click Open or run <code class="font-mono text-slate-200">xattr -cr /Applications/OpenCluely.app</code>.
              </p>
            </div>
          {:else}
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
          {/if}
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
