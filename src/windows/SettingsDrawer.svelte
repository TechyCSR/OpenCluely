<script lang="ts">
  import { untrack } from 'svelte';
  import {
    Check,
    Cpu,
    Download,
    Eye,
    Keyboard,
    Mic,
    Power,
    ShieldCheck,
    X,
  } from 'lucide-svelte';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import {
    BUILTIN_SKILLS,
    CODING_LANGUAGES,
    GLOBAL_SHORTCUTS,
    PROVIDER_PRESETS,
  } from '../lib/catalog';
  import type {
    AppSettings,
    CandidateProfile,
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
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    onSave: (next: AppSettings) => void;
    onSaveKey: (provider: string, key: string) => void;
    onDownloadWhisper: (modelId: WhisperModelId) => void;
    onSaveProfile: (profile: CandidateProfile) => void;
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
    fileDragActive = false,
    dropFeedback = null,
    onSave,
    onSaveKey,
    onDownloadWhisper,
    onSaveProfile,
    onClose,
    onQuit,
  }: Props = $props();

  let activeTab = $state<'models' | 'voice' | 'skills' | 'stealth'>('models');
  let draft = $state<AppSettings>(untrack(() => structuredClone(settings)));
  let profileDraft = $state<CandidateProfile>(untrack(() => structuredClone(profile)));
  let keyInputs = $state<Record<string, string>>({});
  let keyStatus = $state<string | null>(null);
  let lastSettingsJson = '';
  let lastProfileJson = '';

  function normalizeRoutes(routes: AppSettings['routes']): AppSettings['routes'] {
    const out = structuredClone(routes);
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
      const cloned = structuredClone(settings);
      cloned.routes = normalizeRoutes(cloned.routes);
      draft = cloned;
    }
  });

  $effect(() => {
    const incomingProfile = JSON.stringify(profile);
    if (incomingProfile !== lastProfileJson) {
      lastProfileJson = incomingProfile;
      profileDraft = structuredClone(profile);
    }
  });

  function saveKeyInput(provider: string, label: string) {
    const raw = (keyInputs[provider] ?? '').trim();
    if (!raw) {
      keyStatus = `Enter a valid ${label} key before clicking Save`;
      return;
    }
    onSaveKey(provider, raw);
    keyInputs[provider] = '';
    keyStatus = `Saved ${label} key in Windows Credential Manager`;
    setTimeout(() => {
      keyStatus = null;
    }, 3200);
  }

  function commit(next: AppSettings) {
    draft = next;
    lastSettingsJson = JSON.stringify(next);
    onSave(structuredClone(next));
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
      <div class="flex items-center gap-2.5 pointer-events-none">
        <span class="h-2.5 w-2.5 rounded-full bg-emerald-400"></span>
        <h1 class="text-xs font-semibold tracking-wide uppercase text-slate-200">
          Preferences
        </h1>
        <span class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-white/10 text-slate-300">
          {stealth.captureExcluded ? 'WDA Protected' : 'Standard'}
        </span>
      </div>

      <div class="flex items-center gap-2">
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
    <div class="px-4 py-2 border-b border-white/10 flex items-center gap-1.5 shrink-0">
      {#each [
        { id: 'models', label: 'AI Models', icon: Cpu },
        { id: 'voice', label: 'Audio & Whisper', icon: Mic },
        { id: 'skills', label: 'Skills & Profile', icon: Keyboard },
        { id: 'stealth', label: 'Stealth & Keys', icon: ShieldCheck },
      ] as tab (tab.id)}
        {@const Icon = tab.icon}
        <button
          type="button"
          onclick={() => (activeTab = tab.id as typeof activeTab)}
          class="inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-[11px] font-medium transition-colors cursor-pointer {activeTab === tab.id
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
              <span class="text-[10px] font-medium text-emerald-300 shrink-0">{keyStatus}</span>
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
                      const next = structuredClone(draft);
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
                    const next = structuredClone(draft);
                    next.routes[idx].model = e.currentTarget.value.trim();
                    commit(next);
                  }}
                  placeholder="Model ID"
                  class="rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
                />
                {#if route.provider === 'ollama' || route.provider === 'custom'}
                  <input
                    type="text"
                    value={route.baseUrl ?? preset?.defaultBaseUrl ?? ''}
                    onchange={(e) => {
                      const next = structuredClone(draft);
                      next.routes[idx].baseUrl = e.currentTarget.value.trim();
                      commit(next);
                    }}
                    placeholder="Base URL"
                    class="rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
                  />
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
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {:else if activeTab === 'voice'}
        <div class="space-y-3 rounded-xl border border-white/10 bg-white/[0.03] p-3.5">
          <div class="flex items-center justify-between">
            <div>
              <div class="font-medium">Speech Engine</div>
              <div class="text-[11px] text-slate-400">Embedded whisper.cpp offline or cloud fallback</div>
            </div>
            <DropdownMenu
              compact={false}
              value={draft.sttEngine}
              options={[
                { id: 'local_whisper', label: 'Local Whisper (Offline)' },
                { id: 'groq_whisper', label: 'Groq Whisper API' },
                { id: 'deepgram', label: 'Deepgram Nova-3' },
                { id: 'azure_rest', label: 'Azure Speech REST' },
              ]}
              onSelect={(id) => {
                const next = structuredClone(draft);
                next.sttEngine = id as AppSettings['sttEngine'];
                commit(next);
              }}
            />
          </div>

          <div class="flex items-center justify-between">
            <div>
              <div class="font-medium">Audio Capture Source</div>
              <div class="text-[11px] text-slate-400">WASAPI system loopback + microphone capture</div>
            </div>
            <DropdownMenu
              compact={false}
              value={draft.audioSourceMode}
              options={[
                { id: 'dual', label: 'Dual (You + Interviewer)' },
                { id: 'loopback', label: 'Interviewer Loopback Only' },
                { id: 'mic', label: 'Microphone Only' },
              ]}
              onSelect={(id) => {
                const next = structuredClone(draft);
                next.audioSourceMode = id as AppSettings['audioSourceMode'];
                commit(next);
              }}
            />
          </div>

          <div class="flex items-center justify-between gap-4">
            <div>
              <div class="font-medium">Turn Silence Hangover ({draft.vadSilenceMs} ms)</div>
              <div class="text-[11px] text-slate-400">Higher waits out interviewer mid-sentence pauses</div>
            </div>
            <input
              type="range"
              min="700"
              max="3200"
              step="100"
              value={draft.vadSilenceMs}
              oninput={(e) => {
                const next = structuredClone(draft);
                next.vadSilenceMs = Number(e.currentTarget.value);
                commit(next);
              }}
              class="w-36 accent-emerald-400"
            />
          </div>

          {#if draft.sttEngine === 'deepgram' || draft.sttEngine === 'azure_rest'}
            <div class="pt-2 border-t border-white/10 space-y-2">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium">Cloud Speech API Key ({draft.sttEngine === 'deepgram' ? 'Deepgram' : 'Azure Speech'})</span>
                {#if apiKeysConfigured[draft.sttEngine === 'deepgram' ? 'deepgram' : 'azure_speech']}
                  <span class="text-[10px] font-mono text-emerald-300">Key Stored</span>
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

          <div class="pt-2 border-t border-white/10 space-y-2">
            <div class="font-medium">Embedded Whisper GGML Models</div>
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
                      const next = structuredClone(draft);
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
                      onclick={() => onDownloadWhisper(model.id)}
                      class="inline-flex items-center gap-1 rounded bg-cyan-500/20 hover:bg-cyan-500/35 px-2 py-1 text-[10px] font-medium text-cyan-200 cursor-pointer"
                    >
                      <Download class="w-3 h-3" />
                      Download
                    </button>
                  {/if}
                </div>
              </div>
            {/each}

            {#if downloadProgress && !downloadProgress.done}
              <div class="space-y-1">
                <div class="flex justify-between text-[10px] font-mono text-cyan-300">
                  <span>Downloading {downloadProgress.modelId}...</span>
                  <span>{downloadProgress.percent}%</span>
                </div>
                <div class="h-1.5 w-full rounded-full bg-white/10 overflow-hidden">
                  <div class="h-full bg-cyan-400 transition-all" style="width: {downloadProgress.percent}%"></div>
                </div>
              </div>
            {/if}
          </div>
        </div>
      {:else if activeTab === 'skills'}
        <div class="space-y-3 rounded-xl border border-white/10 bg-white/[0.03] p-3.5">
          <div class="flex items-center justify-between">
            <div>
              <div class="font-medium">Default Skill Profile</div>
              <div class="text-[11px] text-slate-400">Never restricts open-ended or conceptual answers</div>
            </div>
            <DropdownMenu
              compact={false}
              value={draft.activeSkill}
              options={BUILTIN_SKILLS.map((s) => ({ id: s.id, label: s.name }))}
              onSelect={(id) => {
                const next = structuredClone(draft);
                next.activeSkill = id;
                commit(next);
              }}
            />
          </div>

          <div class="flex items-center justify-between">
            <div>
              <div class="font-medium">Preferred Coding Language</div>
              <div class="text-[11px] text-slate-400">14 supported languages</div>
            </div>
            <DropdownMenu
              compact={false}
              value={draft.codingLanguage}
              options={CODING_LANGUAGES.map((l) => ({ id: l.id, label: l.label }))}
              onSelect={(id) => {
                const next = structuredClone(draft);
                next.codingLanguage = id;
                commit(next);
              }}
            />
          </div>

          <label class="flex items-center justify-between cursor-pointer pt-1">
            <div>
              <div class="font-medium">Windows.Media.Ocr Fast-Path</div>
              <div class="text-[11px] text-slate-400">Extract code locally (&lt;60ms) before multimodal fallback</div>
            </div>
            <input
              type="checkbox"
              checked={draft.ocrPreferTextFastPath}
              onchange={(e) => {
                const next = structuredClone(draft);
                next.ocrPreferTextFastPath = e.currentTarget.checked;
                commit(next);
              }}
              class="accent-emerald-400"
            />
          </label>

          <label class="flex items-center justify-between cursor-pointer pt-1">
            <div>
              <div class="font-medium">Live Watch Mode (Change-Detected)</div>
              <div class="text-[11px] text-slate-400">Polls screen periodically and skips identical frames automatically</div>
            </div>
            <input
              type="checkbox"
              checked={draft.liveWatchEnabled}
              onchange={(e) => {
                const next = structuredClone(draft);
                next.liveWatchEnabled = e.currentTarget.checked;
                commit(next);
              }}
              class="accent-emerald-400"
            />
          </label>

          <div class="pt-3 border-t border-white/10 space-y-2">
            <div class="font-medium">Local Candidate Profile (Resume & Target JD)</div>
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
              onclick={() => onSaveProfile(structuredClone(profileDraft))}
              class="rounded-lg bg-emerald-500/20 hover:bg-emerald-500/35 px-3 py-1 text-[11px] font-medium text-emerald-200 cursor-pointer"
            >
              Save Local Profile
            </button>
          </div>
        </div>
      {:else}
        <div class="space-y-3">
          <div class="rounded-xl border border-white/10 bg-white/[0.03] p-3.5 space-y-3">
            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-medium">Screen-Capture Exclusion (WDA_EXCLUDEFROMCAPTURE)</div>
                <div class="text-[11px] text-slate-400">Hides HUD from Zoom, Teams, Meet, Discord & OBS</div>
              </div>
              <input
                type="checkbox"
                checked={draft.stealth.excludeFromCapture}
                onchange={(e) => {
                  const next = structuredClone(draft);
                  next.stealth.excludeFromCapture = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400"
              />
            </label>

            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-medium">Anti-Proctor Opaque Mode (Strip WS_EX_LAYERED)</div>
                <div class="text-[11px] text-slate-400">Drops transparency flag while keeping capture invisibility</div>
              </div>
              <input
                type="checkbox"
                checked={draft.stealth.opaqueMode}
                onchange={(e) => {
                  const next = structuredClone(draft);
                  next.stealth.opaqueMode = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400"
              />
            </label>

            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-medium">Non-Activating Focus Guard (WS_EX_NOACTIVATE)</div>
                <div class="text-[11px] text-slate-400">Prevents browser blur / tab-switch events when clicking HUD</div>
              </div>
              <input
                type="checkbox"
                checked={draft.stealth.nonActivating}
                onchange={(e) => {
                  const next = structuredClone(draft);
                  next.stealth.nonActivating = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-emerald-400"
              />
            </label>

            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-medium">Click-Through Passthrough (Pill & Deck)</div>
                <div class="text-[11px] text-slate-400">Lets mouse clicks pass through Pill & Answer Deck (Settings stays clickable)</div>
              </div>
              <input
                type="checkbox"
                checked={draft.stealth.clickThrough}
                onchange={(e) => {
                  const next = structuredClone(draft);
                  next.stealth.clickThrough = e.currentTarget.checked;
                  commit(next);
                }}
                class="accent-amber-400"
              />
            </label>

            {#if !draft.stealth.opaqueMode}
              <div class="flex items-center justify-between gap-4">
                <div class="flex items-center gap-1.5">
                  <Eye class="w-3.5 h-3.5 text-slate-400" />
                  <span class="font-medium">Glass Opacity ({Math.round(draft.stealth.opacity * 100)}%)</span>
                </div>
                <input
                  type="range"
                  min="0.35"
                  max="0.98"
                  step="0.03"
                  value={draft.stealth.opacity}
                  oninput={(e) => {
                    const next = structuredClone(draft);
                    next.stealth.opacity = Number(e.currentTarget.value);
                    commit(next);
                  }}
                  class="w-36 accent-emerald-400"
                />
              </div>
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
      {/if}
    </div>
  </div>
</div>
