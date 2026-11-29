<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    Camera,
    Crop,
    EyeOff,
    GripVertical,
    MessageSquare,
    Mic,
    MicOff,
    MousePointerClick,
    Settings,
    Shield,
  } from 'lucide-svelte';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import { BUILTIN_SKILLS, CODING_LANGUAGES, findSkill } from '../lib/catalog';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import type { AppSettings, AudioSourceMode, StealthStatus } from '../lib/types';

  interface Props {
    settings: AppSettings;
    stealth: StealthStatus;
    listening: boolean;
    answerOpen: boolean;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    collapsePopoversTick?: number;
    onSnap: () => void;
    onSnip: () => void;
    onToggleMic: () => void;
    onCycleAudioMode: (mode: AudioSourceMode) => void;
    onSelectSkill: (skillId: string) => void;
    onSelectLanguage: (langId: string) => void;
    onToggleAnswer: () => void;
    onToggleClickThrough: () => void;
    onOpenSettings: () => void;
    onHideAll: () => void;
    onPopoverStateChange: (open: boolean) => void;
  }

  let {
    settings,
    stealth,
    listening,
    answerOpen,
    fileDragActive = false,
    dropFeedback = null,
    collapsePopoversTick = 0,
    onSnap,
    onSnip,
    onToggleMic,
    onCycleAudioMode,
    onSelectSkill,
    onSelectLanguage,
    onToggleAnswer,
    onToggleClickThrough,
    onOpenSettings,
    onHideAll,
    onPopoverStateChange,
  }: Props = $props();

  let skillMenuOpen = $state(false);
  let langMenuOpen = $state(false);
  let manualCollapseCount = $state(0);
  let leaveCollapseTimer: ReturnType<typeof setTimeout> | null = null;
  let lastNotifiedPopoverOpen = false;
  const effectiveCollapseSignal = $derived(collapsePopoversTick + manualCollapseCount);

  const activeSkillMeta = $derived(findSkill(settings.activeSkill));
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
        onclick={() => {
          collapseAllMenus();
          onSnap();
        }}
        class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium hover:bg-white/10 text-slate-100 transition-colors cursor-pointer"
        title="Snap screen & solve (Ctrl+Shift+S)"
      >
        <Camera class="w-3.5 h-3.5 text-emerald-300" />
        <span>Snap</span>
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onSnip();
        }}
        class="inline-flex items-center justify-center rounded-lg p-1.5 hover:bg-white/10 text-slate-300 hover:text-white transition-colors cursor-pointer"
        title="Select region snip (Ctrl+Shift+A)"
      >
        <Crop class="w-3.5 h-3.5" />
      </button>
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- Audio Control + Source Pill -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onToggleMic();
        }}
        class="inline-flex items-center gap-1.5 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer {listening
          ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-400/30'
          : 'hover:bg-white/10 text-slate-300'}"
        title="Toggle real-time speech listening (Alt+R)"
      >
        {#if listening}
          <Mic class="w-3.5 h-3.5 text-cyan-300 led-pulse" />
          <span class="text-[10px] font-mono">LIVE</span>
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
        title="Open Answer & Chat window (Ctrl+Shift+C)"
      >
        <MessageSquare class="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onOpenSettings();
        }}
        class="rounded-lg p-1.5 text-slate-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
        title="Settings & API Keys (Ctrl+,)"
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
        title="Click through overlay — clicks pass through Toolbar & Answer Box (Alt+A)"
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
        title="Hide OpenCluely (Ctrl+Shift+V · Panic clear Ctrl+Alt+Q)"
      >
        <EyeOff class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
  {#if dropFeedback && !skillMenuOpen && !langMenuOpen}
    <div class="mx-auto mt-0.5 max-w-[520px] truncate rounded-md border border-amber-400/30 bg-[#0b0d12]/95 px-2.5 py-0.5 text-[10px] text-amber-200 shadow-lg">
      {dropFeedback}
    </div>
  {/if}
</div>
