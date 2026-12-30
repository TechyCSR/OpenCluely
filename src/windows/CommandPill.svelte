<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    AlertCircle,
    Camera,
    Crop,
    EyeOff,
    GripVertical,
    Info,
    MessageSquare,
    Mic,
    MicOff,
    MousePointerClick,
    Settings,
    Shield,
    X,
  } from 'lucide-svelte';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import { BUILTIN_SKILLS, CODING_LANGUAGES, findSkill } from '../lib/catalog';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { getOsLabels } from '../lib/platform';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import type { AppSettings, AppUpdateState, AudioSourceMode, StealthStatus } from '../lib/types';

  interface Props {
    platformOs?: string;
    settings: AppSettings;
    stealth: StealthStatus;
    listening: boolean;
    answerOpen: boolean;
    voiceBlockedReason?: string | null;
    aiBlockedReason?: string | null;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    collapsePopoversTick?: number;
    updateState?: AppUpdateState | null;
    onSnap: () => void;
    onSnip: () => void;
    onToggleMic: () => void;
    onCycleAudioMode: (mode: AudioSourceMode) => void;
    onToggleAutoAnswer?: (enabled: boolean) => void;
    onSelectSkill: (skillId: string) => void;
    onSelectLanguage: (langId: string) => void;
    onToggleAnswer: () => void;
    onToggleClickThrough: () => void;
    onOpenSettings: () => void;
    onOpenUpdateSettings?: () => void;
    onHideAll: () => void;
    onPopoverStateChange: (open: boolean) => void;
    onDismissFeedback?: () => void;
  }

  let {
    platformOs = 'windows',
    settings,
    stealth,
    listening,
    answerOpen,
    voiceBlockedReason = null,
    aiBlockedReason = null,
    fileDragActive = false,
    dropFeedback = null,
    collapsePopoversTick = 0,
    updateState = null,
    onSnap,
    onSnip,
    onToggleMic,
    onCycleAudioMode,
    onToggleAutoAnswer,
    onSelectSkill,
    onSelectLanguage,
    onToggleAnswer,
    onToggleClickThrough,
    onOpenSettings,
    onOpenUpdateSettings = onOpenSettings,
    onHideAll,
    onPopoverStateChange,
    onDismissFeedback = () => {},
  }: Props = $props();

  let skillMenuOpen = $state(false);
  let langMenuOpen = $state(false);
  let manualCollapseCount = $state(0);
  let leaveCollapseTimer: ReturnType<typeof setTimeout> | null = null;
  let lastNotifiedPopoverOpen = false;
  const osLabels = $derived(getOsLabels(platformOs));
  const effectiveCollapseSignal = $derived(collapsePopoversTick + manualCollapseCount);

  const activeSkillMeta = $derived(findSkill(settings.activeSkill));
  const hasUpdateNotice = $derived(
    updateState?.status === 'available' ||
      updateState?.status === 'downloading' ||
      updateState?.status === 'installing'
  );
  const updateTooltip = $derived(
    updateState?.status === 'downloading'
      ? `Downloading update v${updateState.availableVersion ?? ''} (${updateState.percent}%). Click to open Settings`
      : updateState?.status === 'installing'
        ? `Installing update v${updateState.availableVersion ?? ''}...`
        : `New version v${updateState?.availableVersion ?? ''} available. Check Settings`
  );
  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(11, 13, 18, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  function notifyPopover(open: boolean) {
    if (open === lastNotifiedPopoverOpen) return;
    lastNotifiedPopoverOpen = open;
    onPopoverStateChange(open);
  }

  onDestroy(() => {
    cancelLeaveCollapse();
  });

  function cancelLeaveCollapse() {
    if (leaveCollapseTimer) {
      clearTimeout(leaveCollapseTimer);
      leaveCollapseTimer = null;
    }
  }

  function collapseAllMenus() {
    cancelLeaveCollapse();
    if (skillMenuOpen || langMenuOpen) {
      manualCollapseCount += 1;
      skillMenuOpen = false;
      langMenuOpen = false;
      notifyPopover(false);
    }
  }

  function scheduleLeaveCollapse() {
    if (!skillMenuOpen && !langMenuOpen) return;
    cancelLeaveCollapse();
    leaveCollapseTimer = setTimeout(() => {
      collapseAllMenus();
    }, 120);
  }

  function updatePopoverHeight(which: 'skill' | 'lang', open: boolean) {
    cancelLeaveCollapse();
    if (which === 'skill') skillMenuOpen = open;
    else langMenuOpen = open;
    notifyPopover(skillMenuOpen || langMenuOpen);
  }

  function nextAudioMode() {
    const order: AudioSourceMode[] = ['dual', 'loopback', 'mic'];
    const idx = order.indexOf(settings.audioSourceMode);
    onCycleAudioMode(order[(idx + 1) % order.length]);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="w-full h-full flex flex-col items-stretch p-1"
  onmouseenter={cancelLeaveCollapse}
  onmouseleave={scheduleLeaveCollapse}
  onpointerdown={(e) => {
    // Clicking invisible transparent padding below/around open dropdown immediately restores compact height.
    if (e.target === e.currentTarget) {
      collapseAllMenus();
    }
  }}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onmousedown={handleDragRegionMouseDown}
    class="hud-surface h-[40px] w-full rounded-xl px-2 flex items-center justify-between gap-1 text-slate-200 select-none cursor-grab active:cursor-grabbing transition-shadow {settings.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-emerald-400/70' : ''}"
    style={surfaceStyle}
  >
    <!-- Drag Grip + Stealth LED -->
    <div
      class="flex items-center gap-1.5 pl-1 pr-1.5 py-1 cursor-grab active:cursor-grabbing shrink-0"
      title={dropFeedback ?? stealth.summary}
    >
      <GripVertical class="w-3.5 h-3.5 text-slate-500 pointer-events-none" />
      <span
        class="h-2 w-2 rounded-full pointer-events-none transition-colors {settings.stealth.clickThrough
          ? 'bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.75)]'
          : stealth.captureExcluded
            ? 'bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]'
            : 'bg-rose-400 shadow-[0_0_8px_rgba(251,113,133,0.75)]'}"
      ></span>
    </div>

    <!-- Capture Actions -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={() => {
          collapseAllMenus();
          onSnap();
        }}
        class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors {aiBlockedReason
          ? 'opacity-50 text-rose-300/90 hover:bg-rose-500/15 cursor-not-allowed'
          : 'hover:bg-white/10 text-slate-100 cursor-pointer'}"
        title={aiBlockedReason ?? `Snap screen & solve (${osLabels.snapKey})`}
      >
        <Camera class="w-3.5 h-3.5 {aiBlockedReason ? 'text-rose-400' : 'text-emerald-300'}" />
        <span>Snap</span>
      </button>

      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={() => {
          collapseAllMenus();
          onSnip();
        }}
        class="inline-flex items-center justify-center rounded-lg p-1.5 transition-colors {aiBlockedReason
          ? 'opacity-50 text-rose-300/90 hover:bg-rose-500/15 cursor-not-allowed'
          : 'hover:bg-white/10 text-slate-300 hover:text-white cursor-pointer'}"
        title={aiBlockedReason ?? `Select region snip (${osLabels.snipKey})`}
      >
        <Crop class="w-3.5 h-3.5" />
      </button>
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- Audio Control + Source Pill -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        aria-disabled={Boolean(!listening && voiceBlockedReason)}
        onclick={() => {
          collapseAllMenus();
          onToggleMic();
        }}
        class="relative inline-flex items-center gap-1.5 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors {listening
          ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-400/30 cursor-pointer'
          : voiceBlockedReason
            ? 'opacity-55 bg-rose-500/10 text-rose-300 border border-rose-400/25 hover:bg-rose-500/20 cursor-not-allowed'
            : 'hover:bg-white/10 text-slate-300 cursor-pointer'}"
        title={!listening && voiceBlockedReason
          ? voiceBlockedReason
          : `Toggle real-time speech listening (${osLabels.micKey})`}
      >
        {#if listening}
          <Mic class="w-3.5 h-3.5 text-cyan-300 led-pulse" />
          <span class="text-[10px] font-mono">LIVE</span>
        {:else if voiceBlockedReason}
          <MicOff class="w-3.5 h-3.5 text-rose-300" />
          <span class="h-1.5 w-1.5 rounded-full bg-rose-400"></span>
        {:else}
          <MicOff class="w-3.5 h-3.5 text-slate-400" />
        {/if}
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          nextAudioMode();
        }}
        class="rounded px-1.5 py-0.5 text-[10px] font-mono uppercase tracking-wider text-slate-400 hover:text-slate-100 hover:bg-white/10 transition-colors cursor-pointer"
        title="Audio channel mode: Dual / Loopback / Mic"
      >
        {settings.audioSourceMode === 'dual'
          ? 'DUAL'
          : settings.audioSourceMode === 'loopback'
            ? 'SYS'
            : 'MIC'}
      </button>

      {#if onToggleAutoAnswer}
        <button
          type="button"
          aria-pressed={settings.liveAutoAnswer}
          onclick={() => {
            collapseAllMenus();
            onToggleAutoAnswer(!settings.liveAutoAnswer);
          }}
          class="rounded px-1.5 py-0.5 text-[10px] font-mono uppercase tracking-wider transition-colors cursor-pointer {settings.liveAutoAnswer
            ? 'bg-emerald-500/25 text-emerald-200 border border-emerald-400/35'
            : 'text-slate-400 hover:text-slate-100 hover:bg-white/10'}"
          title={settings.liveAutoAnswer
            ? 'Auto-Answer ON: spoken interviewer questions answer live (click to pause)'
            : 'Auto-Answer OFF: click to auto-answer spoken interviewer questions'}
        >
          AUTO
        </button>
      {/if}
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- In-DOM Skill & Language Selectors (zero native <select> capture leaks) -->
    <div class="flex items-center gap-0.5">
      <DropdownMenu
        value={settings.activeSkill}
        maxHeightClass="max-h-[172px]"
        collapseSignal={effectiveCollapseSignal}
        options={BUILTIN_SKILLS.map((s) => ({
          id: s.id,
          label: s.name,
          shortLabel: s.shortLabel,
          description: s.description,
        }))}
        onSelect={onSelectSkill}
        onOpenChange={(open) => updatePopoverHeight('skill', open)}
      />

      {#if activeSkillMeta.requiresCodeLanguage !== false}
        <DropdownMenu
          value={settings.codingLanguage}
          align="right"
          maxHeightClass="max-h-[172px]"
          collapseSignal={effectiveCollapseSignal}
          options={CODING_LANGUAGES.map((l) => ({
            id: l.id,
            label: l.label,
            shortLabel: l.shortLabel,
          }))}
          onSelect={onSelectLanguage}
          onOpenChange={(open) => updatePopoverHeight('lang', open)}
        />
      {/if}
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- Right Controls -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onToggleAnswer();
        }}
        class="rounded-lg p-1.5 transition-colors cursor-pointer {answerOpen
          ? 'bg-white/15 text-white'
          : 'text-slate-300 hover:bg-white/10 hover:text-white'}"
        title={`Open Answer & Chat window (${osLabels.chatKey})`}
      >
        <MessageSquare class="w-3.5 h-3.5" />
      </button>

      {#if hasUpdateNotice}
        <button
          type="button"
          onclick={() => {
            collapseAllMenus();
            onOpenUpdateSettings();
          }}
          class="relative rounded-lg p-1.5 bg-emerald-500/15 text-emerald-300 hover:bg-emerald-500/25 border border-emerald-400/30 transition-colors cursor-pointer"
          title={updateTooltip}
        >
          <Info class="w-3.5 h-3.5" />
          <span class="absolute top-0.5 right-0.5 h-1.5 w-1.5 rounded-full bg-emerald-400 led-pulse"></span>
        </button>
      {/if}

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onOpenSettings();
        }}
        class="rounded-lg p-1.5 text-slate-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
        title={`Settings & API Keys (${osLabels.settingsKey})`}
      >
        {#if stealth.captureExcluded}
          <Settings class="w-3.5 h-3.5" />
        {:else}
          <Shield class="w-3.5 h-3.5 text-rose-400" />
        {/if}
      </button>

      <div class="h-3.5 w-px bg-white/10 mx-0.5 shrink-0"></div>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onToggleClickThrough();
        }}
        class="rounded-lg p-1.5 transition-colors cursor-pointer {settings.stealth.clickThrough
          ? 'bg-amber-500/20 text-amber-300'
          : 'text-slate-300 hover:bg-white/10 hover:text-white'}"
        title={`Click through overlay: clicks pass through Toolbar & Answer Box (${osLabels.clickThroughKey})`}
      >
        <MousePointerClick class="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onHideAll();
        }}
        class="rounded-lg p-1.5 text-slate-400 hover:bg-white/10 hover:text-slate-100 transition-colors cursor-pointer"
        title={`Hide OpenCluely (${osLabels.hideKey} · Panic clear ${osLabels.panicKey})`}
      >
        <EyeOff class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
  {#if dropFeedback && !skillMenuOpen && !langMenuOpen}
    <div
      role="alert"
      class="mx-auto mt-1 max-w-[548px] flex items-center gap-1.5 rounded-lg border border-rose-400/35 bg-[#0b0d12]/95 px-2.5 py-1 text-[10px] text-rose-200 shadow-lg"
    >
      <AlertCircle class="w-3 h-3 text-rose-300 shrink-0" />
      <span class="truncate" title={dropFeedback}>{dropFeedback}</span>
      {#if errorNeedsSettingsAction(dropFeedback)}
        <button
          type="button"
          onclick={() => {
            onDismissFeedback();
            onOpenSettings();
          }}
          class="shrink-0 rounded bg-white/15 hover:bg-white/25 px-1.5 py-0.5 text-[9px] font-medium text-white cursor-pointer"
        >
          Set in Settings
        </button>
      {/if}
      <button
        type="button"
        onclick={onDismissFeedback}
        class="shrink-0 rounded p-0.5 text-slate-400 hover:bg-white/10 hover:text-white cursor-pointer"
        title="Dismiss error"
      >
        <X class="w-3 h-3" />
      </button>
    </div>
  {/if}
</div>
