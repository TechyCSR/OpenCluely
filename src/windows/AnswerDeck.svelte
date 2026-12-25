<script lang="ts">
  import { untrack } from 'svelte';
  import {
    AlertCircle,
    ChevronLeft,
    ChevronRight,
    Clipboard,
    Code2,
    CornerDownLeft,
    GripHorizontal,
    Keyboard,
    Loader2,
    Mic,
    MicOff,
    PanelRightClose,
    PanelRightOpen,
    Pause,
    Play,
    Plus,
    Settings,
    Sparkles,
    Square,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { getOsLabels } from '../lib/platform';
  import { renderAssistantMarkdown } from '../lib/markdown';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import { stripReasoningTags } from '../lib/sanitizer';
  import type { AnswerEntry, AppSettings, ChatSession, TranscriptLine, TyperStatusPayload } from '../lib/types';

  interface Props {
    platformOs?: string;
    settings: AppSettings;
    sessions?: ChatSession[];
    activeSessionId?: string;
    entries: AnswerEntry[];
    activeIndex: number;
    liveTranscript: TranscriptLine | null;
    listening?: boolean;
    voiceBlockedReason?: string | null;
    aiBlockedReason?: string | null;
    typerStatus?: TyperStatusPayload;
    focusFollowupTick?: number;
    panicWipeTick?: number;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    onDismissFeedback?: () => void;
    onSelectSession?: (sessionId: string) => void;
    onCreateSession?: () => void;
    onDeleteSession?: (sessionId: string) => void;
    onChangeIndex: (index: number) => void;
    onSubmitFollowUp: (prompt: string) => void;
    onSolveTranscript: (text: string) => void;
    onToggleMic?: () => void;
    onOpenSettings?: () => void;
    onOpenUrl?: (url: string) => void;
    onCopyText: (text: string) => void;
    onAutoTypeText: (text: string) => void;
    onStartTapType?: (text: string) => void;
    onPauseAutoType?: () => void;
    onResumeAutoType?: () => void;
    onStopAutoType?: () => void;
    onClearHistory: () => void;
    onClose: () => void;
    onInputFocusChange: (focused: boolean) => void;
  }

  let {
    platformOs = 'windows',
    settings,
    sessions = [],
    activeSessionId = '',
    entries,
    activeIndex,
    liveTranscript,
    listening = false,
    voiceBlockedReason = null,
    aiBlockedReason = null,
    typerStatus = { state: 'idle', typedChars: 0, totalChars: 0 },
    focusFollowupTick = 0,
    panicWipeTick = 0,
    fileDragActive = false,
    dropFeedback = null,
    onDismissFeedback = () => {},
    onSelectSession,
    onCreateSession,
    onDeleteSession,
    onChangeIndex,
    onSubmitFollowUp,
    onSolveTranscript,
    onToggleMic,
    onOpenSettings,
    onOpenUrl,
    onCopyText,
    onAutoTypeText,
    onStartTapType,
    onPauseAutoType,
    onResumeAutoType,
    onStopAutoType,
    onClearHistory,
    onClose,
    onInputFocusChange,
  }: Props = $props();

  const SIDEBAR_WIDTH_STORAGE_KEY = 'opencluely:code-sidebar-width';
  const DEFAULT_SIDEBAR_WIDTH_PX = 265;
  const MIN_SIDEBAR_WIDTH_PX = 200;
  const MIN_MAIN_WIDTH_PX = 180;
  const DIVIDER_FLEX_WIDTH_PX = 2;

  function loadSidebarWidth(): number {
    try {
      const raw = globalThis.localStorage?.getItem(SIDEBAR_WIDTH_STORAGE_KEY);
      if (!raw) return DEFAULT_SIDEBAR_WIDTH_PX;
      const parsed = Number(raw);
      return Number.isFinite(parsed) && parsed >= MIN_SIDEBAR_WIDTH_PX
        ? Math.round(parsed)
        : DEFAULT_SIDEBAR_WIDTH_PX;
    } catch {
      return DEFAULT_SIDEBAR_WIDTH_PX;
    }
  }

  function saveSidebarWidth(width: number | null): void {
    try {
      if (width === null) {
        globalThis.localStorage?.removeItem(SIDEBAR_WIDTH_STORAGE_KEY);
      } else {
        globalThis.localStorage?.setItem(SIDEBAR_WIDTH_STORAGE_KEY, String(Math.round(width)));
      }
    } catch {
      // Ignore storage access errors in restricted webviews.
    }
  }

  function maxSidebarWidthFor(containerWidth: number): number | null {
    if (containerWidth <= 0) return null;
    return Math.max(
      MIN_SIDEBAR_WIDTH_PX,
      Math.floor(containerWidth - MIN_MAIN_WIDTH_PX - DIVIDER_FLEX_WIDTH_PX)
    );
  }

  function clampSidebarWidth(rawWidth: number, containerWidth: number): number {
    const rounded = Math.round(rawWidth);
    const max = maxSidebarWidthFor(containerWidth);
    if (max === null) {
      return Math.max(MIN_SIDEBAR_WIDTH_PX, rounded);
    }
    return Math.min(max, Math.max(MIN_SIDEBAR_WIDTH_PX, rounded));
  }

  let followUp = $state('');
  let copiedFeedback = $state(false);
  let sidebarCopied = $state(false);
  let showCodeSidebar = $state(true);
  let sidebarWidth = $state(loadSidebarWidth());
  let splitContainer = $state<HTMLDivElement | null>(null);
  let splitContainerWidth = $state(0);
  let isResizingSidebar = $state(false);
  let stopActiveSidebarResize: (() => void) | null = null;
  let selectedSnippetIndex = $state(0);
  let tapSnippetKey = $state<string | null>(null);
  let followUpInput = $state<HTMLInputElement | null>(null);
  let scrollContainer = $state<HTMLDivElement | null>(null);
  let lastDictatedId = '';
  let lastSnippetCount = 0;
  let lastFocusTick = 0;
  let lastPanicTick = 0;

  const maxSidebarWidth = $derived(
    maxSidebarWidthFor(splitContainerWidth) ?? Math.max(DEFAULT_SIDEBAR_WIDTH_PX, sidebarWidth)
  );
  const effectiveSidebarWidth = $derived(clampSidebarWidth(sidebarWidth, splitContainerWidth));

  $effect(() => {
    const el = splitContainer;
    if (!el) return;
    const measure = () => {
      const next = el.getBoundingClientRect().width;
      if (next > 0) splitContainerWidth = next;
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  });

  $effect(() => {
    return () => {
      stopActiveSidebarResize?.();
    };
  });

  function resetSidebarWidth() {
    sidebarWidth = DEFAULT_SIDEBAR_WIDTH_PX;
    saveSidebarWidth(null);
  }

  function handleSidebarResizeStart(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    stopActiveSidebarResize?.();
    const liveWidth = splitContainer?.getBoundingClientRect().width ?? 0;
    if (liveWidth > 0) splitContainerWidth = liveWidth;
    const startX = e.clientX;
    const startWidth = clampSidebarWidth(sidebarWidth, splitContainerWidth);
    let moved = false;
    isResizingSidebar = true;

    const handleMove = (moveEvent: PointerEvent) => {
      const deltaX = startX - moveEvent.clientX;
      if (deltaX !== 0) moved = true;
      sidebarWidth = clampSidebarWidth(startWidth + deltaX, splitContainerWidth);
    };

    const cleanup = () => {
      window.removeEventListener('pointermove', handleMove);
      window.removeEventListener('pointerup', handleEnd);
      window.removeEventListener('pointercancel', handleEnd);
      window.removeEventListener('blur', handleEnd);
      stopActiveSidebarResize = null;
      isResizingSidebar = false;
    };

    const handleEnd = () => {
      const shouldSave = moved;
      const finalWidth = clampSidebarWidth(sidebarWidth, splitContainerWidth);
      cleanup();
      if (shouldSave) {
        saveSidebarWidth(finalWidth);
      }
    };

    stopActiveSidebarResize = cleanup;
    window.addEventListener('pointermove', handleMove);
    window.addEventListener('pointerup', handleEnd);
    window.addEventListener('pointercancel', handleEnd);
    window.addEventListener('blur', handleEnd);
  }

  function handleSidebarResizeKeyDown(e: KeyboardEvent) {
    const step = e.shiftKey ? 60 : 24;
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      const next = clampSidebarWidth(effectiveSidebarWidth + step, splitContainerWidth);
      sidebarWidth = next;
      saveSidebarWidth(next);
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      const next = clampSidebarWidth(effectiveSidebarWidth - step, splitContainerWidth);
      sidebarWidth = next;
      saveSidebarWidth(next);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      resetSidebarWidth();
    } else if (e.key === 'Home') {
      e.preventDefault();
      sidebarWidth = MIN_SIDEBAR_WIDTH_PX;
      saveSidebarWidth(MIN_SIDEBAR_WIDTH_PX);
    } else if (e.key === 'End') {
      e.preventDefault();
      const max = maxSidebarWidthFor(splitContainerWidth);
      if (max !== null) {
        sidebarWidth = max;
        saveSidebarWidth(max);
      }
    }
  }

  const effectiveSessions = $derived(
    sessions.length > 0
      ? sessions
      : [{ id: activeSessionId || 'default-chat', title: 'Chat 1', createdAt: 0, updatedAt: 0, entries }]
  );
  const activeSessionIndex = $derived.by(() => {
    const idx = effectiveSessions.findIndex((s) => s.id === activeSessionId);
    return idx >= 0 ? idx : Math.max(0, effectiveSessions.length - 1);
  });
  const activeChat = $derived(effectiveSessions[activeSessionIndex] ?? effectiveSessions[0]);

  const latestEntry = $derived(entries[activeIndex] ?? entries[entries.length - 1] ?? null);
  const renderedEntries = $derived(
    entries.map((entry) => {
      const cleanedText = stripReasoningTags(entry.content);
      return {
        entry,
        cleanedText,
        rendered: renderAssistantMarkdown(cleanedText, {
          stripCodeBlocksToSidebar: showCodeSidebar,
        }),
      };
    })
  );
  const latestRendered = $derived(renderedEntries[renderedEntries.length - 1] ?? null);

  const allCodeSnippets = $derived.by(() => {
    const out: { key: string; index: number; language: string; code: string; source: AnswerEntry['source'] }[] = [];
    for (let eIdx = 0; eIdx < renderedEntries.length; eIdx++) {
      const item = renderedEntries[eIdx];
      for (let bIdx = 0; bIdx < item.rendered.codeBlocks.length; bIdx++) {
        const block = item.rendered.codeBlocks[bIdx];
        out.push({
          key: `${item.entry.id}-${bIdx}`,
          index: out.length,
          language: block.language || settings.codingLanguage || 'code',
          code: block.code,
          source: item.entry.source,
        });
      }
    }
    return out;
  });

  const activeSnippet = $derived(
    allCodeSnippets[selectedSnippetIndex] ?? allCodeSnippets[allCodeSnippets.length - 1] ?? null
  );

  // Auto-select latest snippet and ensure sidebar reveals when new code arrives (unless user pinned Tap mode).
  $effect(() => {
    const count = allCodeSnippets.length;
    if (count > lastSnippetCount) {
      if (typerStatus.state !== 'tap') {
        selectedSnippetIndex = count - 1;
      }
      if (untrack(() => !showCodeSidebar)) {
        showCodeSidebar = true;
      }
    } else if (selectedSnippetIndex >= count && count > 0) {
      selectedSnippetIndex = count - 1;
    }
    lastSnippetCount = count;
  });

  $effect(() => {
    if (typerStatus.state !== 'tap') {
      tapSnippetKey = null;
    } else if (tapSnippetKey === null && activeSnippet) {
      tapSnippetKey = activeSnippet.key;
    }
  });

  $effect(() => {
    if (focusFollowupTick > lastFocusTick) {
      lastFocusTick = focusFollowupTick;
      followUpInput?.focus();
    }
  });

  $effect(() => {
    if (panicWipeTick > lastPanicTick) {
      lastPanicTick = panicWipeTick;
      followUp = '';
      tapSnippetKey = null;
      selectedSnippetIndex = 0;
    }
  });

  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(11, 13, 18, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  // Append finalized microphone speech into the chat input box for effortless voice follow-ups.
  $effect(() => {
    const line = liveTranscript;
    if (!line || !line.isFinal || line.speaker !== 'you') return;
    if (line.id === lastDictatedId) return;
    lastDictatedId = line.id;
    const spoken = line.text.trim();
    if (!spoken) return;
    followUp = followUp.trim() ? `${followUp.trim()} ${spoken}` : spoken;
  });

  // Auto-scroll conversation thread as answers arrive or stream.
  $effect(() => {
    void entries.length;
    void latestEntry?.content.length;
    if (scrollContainer) {
      scrollContainer.scrollTop = scrollContainer.scrollHeight;
    }
  });

  function handleBodyClick(event: MouseEvent) {
    const target = event.target as HTMLElement | null;
    const btn = target?.closest('button[data-action]') as HTMLButtonElement | null;
    if (!btn) return;

    const action = btn.dataset.action;
    const idx = Number(btn.dataset.codeIndex ?? '-1');
    const turnAttr = btn.closest('[data-entry-idx]')?.getAttribute('data-entry-idx');
    const entryIdx = turnAttr !== null && turnAttr !== undefined ? Number(turnAttr) : renderedEntries.length - 1;
    const item = renderedEntries[entryIdx] ?? latestRendered;
    const block = item?.rendered.codeBlocks[idx];
    if (!block) return;

    if (action === 'copy-code') {
      onCopyText(block.code);
      btn.textContent = 'Copied';
      setTimeout(() => {
        btn.textContent = 'Copy';
      }, 1200);
    } else if (action === 'type-code') {
      onAutoTypeText(block.code);
    }
  }

  function handleCopyLatest() {
    const text = latestRendered?.cleanedText;
    if (!text) return;
    onCopyText(text);
    copiedFeedback = true;
    setTimeout(() => {
      copiedFeedback = false;
    }, 1200);
  }

  function handleCopySidebarSnippet() {
    if (!activeSnippet) return;
    onCopyText(activeSnippet.code);
    sidebarCopied = true;
    setTimeout(() => {
      sidebarCopied = false;
    }, 1200);
  }

  function submitFollowUp() {
    const text = followUp.trim();
    if (!text) return;
    if (aiBlockedReason) {
      onSubmitFollowUp(text);
      return;
    }
    followUp = '';
    onSubmitFollowUp(text);
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitFollowUp();
    }
  }

  function sourceBadgeLabel(source: AnswerEntry['source']): string {
    switch (source) {
      case 'snip':
        return 'Snip';
      case 'screen':
        return 'Screen';
      case 'voice':
        return 'Voice';
      default:
        return 'Chat';
    }
  }

  function errorNeedsSettings(err: string): boolean {
    return errorNeedsSettingsAction(err);
  }
</script>

<div class="w-full h-full p-1">
  <div
    class="hud-surface relative w-full h-full rounded-2xl flex flex-col overflow-hidden text-slate-100 {settings.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-emerald-400/75' : ''}"
    style={surfaceStyle}
  >
    <!-- Header -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onmousedown={handleDragRegionMouseDown}
      class="h-9 px-3 border-b border-white/10 bg-white/[0.03] flex items-center justify-between gap-2 shrink-0 select-none cursor-grab active:cursor-grabbing"
    >
      <div class="flex items-center gap-2 min-w-0">
        <GripHorizontal class="w-3.5 h-3.5 text-slate-500 shrink-0 pointer-events-none" />
        <Sparkles class="w-3.5 h-3.5 text-emerald-400 shrink-0 pointer-events-none" />

        <div class="flex items-center gap-0.5 rounded-md border border-white/10 bg-black/30 px-1 py-0.5 shrink-0">
          <button
            type="button"
            disabled={activeSessionIndex <= 0}
            onclick={() => {
              const prev = effectiveSessions[activeSessionIndex - 1];
              if (prev) {
                selectedSnippetIndex = 0;
                onSelectSession?.(prev.id);
              }
            }}
            class="rounded p-0.5 text-slate-300 hover:bg-white/10 hover:text-white disabled:opacity-25 cursor-pointer"
            title="Previous saved chat"
          >
            <ChevronLeft class="w-3 h-3" />
          </button>
          <span
            class="px-1.5 text-[10px] font-mono text-slate-200 max-w-[115px] truncate"
            title={`${activeChat?.title ?? 'Chat'} (${activeSessionIndex + 1} of ${effectiveSessions.length})`}
          >
            {activeSessionIndex + 1}/{effectiveSessions.length} · {activeChat?.title ?? 'Chat'}
          </span>
          <button
            type="button"
            disabled={activeSessionIndex >= effectiveSessions.length - 1}
            onclick={() => {
              const next = effectiveSessions[activeSessionIndex + 1];
              if (next) {
                selectedSnippetIndex = 0;
                onSelectSession?.(next.id);
              }
            }}
            class="rounded p-0.5 text-slate-300 hover:bg-white/10 hover:text-white disabled:opacity-25 cursor-pointer"
            title="Next saved chat"
          >
            <ChevronRight class="w-3 h-3" />
          </button>
        </div>

        <span class="text-[11px] font-medium truncate text-slate-400 pointer-events-none hidden sm:inline">
          {#if latestEntry}
            {latestEntry.model ?? latestEntry.provider ?? 'Working...'}
            {#if latestEntry.latencyMs}
              <span class="font-mono"> · {latestEntry.latencyMs}ms</span>
            {/if}
            {#if latestEntry.ocrElapsedMs}
              <span class="text-emerald-300/80 font-mono"> · {latestEntry.ocrElapsedMs}ms read</span>
            {/if}
          {/if}
        </span>
      </div>

      <div class="flex items-center gap-1 shrink-0">
        {#if allCodeSnippets.length > 0}
          <button
            type="button"
            onclick={() => (showCodeSidebar = !showCodeSidebar)}
            class="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] font-medium transition-colors cursor-pointer {showCodeSidebar
              ? 'bg-emerald-500/20 text-emerald-200 border border-emerald-400/30'
              : 'bg-white/[0.06] text-slate-300 hover:text-white'}"
            title="Show/hide extracted code snippets sidebar"
          >
            {#if showCodeSidebar}
              <PanelRightClose class="w-3 h-3" />
            {:else}
              <PanelRightOpen class="w-3 h-3" />
            {/if}
            <span>Code ({allCodeSnippets.length})</span>
          </button>
        {/if}

        <button
          type="button"
          onclick={handleCopyLatest}
          disabled={!latestRendered?.cleanedText}
          class="rounded-md px-1.5 py-1 text-[11px] text-slate-300 hover:bg-white/10 hover:text-white disabled:opacity-30 transition-colors cursor-pointer"
          title="Copy latest full answer"
        >
          {#if copiedFeedback}
            <span class="text-emerald-300 font-mono text-[10px]">OK</span>
          {:else}
            <Clipboard class="w-3.5 h-3.5" />
          {/if}
        </button>

        {#if typerStatus.state === 'countdown' || typerStatus.state === 'typing' || typerStatus.state === 'paused' || typerStatus.state === 'tap'}
          <div class="flex items-center gap-0.5 rounded-md border px-1.5 py-0.5 {typerStatus.state === 'countdown'
            ? 'border-cyan-400/35 bg-cyan-500/15'
            : typerStatus.state === 'tap'
              ? 'border-amber-400/35 bg-amber-500/15'
              : 'border-emerald-400/30 bg-emerald-500/15'}">
            <span class="text-[10px] font-mono px-1 {typerStatus.state === 'countdown'
              ? 'text-cyan-200 led-pulse'
              : typerStatus.state === 'tap'
                ? 'text-amber-200'
                : 'text-emerald-200'}">
              {typerStatus.state === 'countdown'
                ? `Starting in ${typerStatus.remainingSecs ?? 0}s`
                : typerStatus.state === 'tap'
                  ? `Tap ${typerStatus.typedChars}/${typerStatus.totalChars}`
                  : typerStatus.state === 'paused'
                    ? 'Paused'
                    : `${typerStatus.typedChars}/${typerStatus.totalChars}`}
            </span>
            {#if typerStatus.state === 'countdown'}
              <button
                type="button"
                onclick={() => onResumeAutoType?.()}
                class="rounded p-0.5 text-emerald-300 hover:bg-emerald-500/25 cursor-pointer"
                title="Start typing immediately"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
            {:else if typerStatus.state === 'paused'}
              <button
                type="button"
                onclick={() => onResumeAutoType?.()}
                class="rounded p-0.5 text-emerald-300 hover:bg-emerald-500/25 cursor-pointer"
                title="Resume auto-typing (Play)"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
            {:else if typerStatus.state === 'typing'}
              <button
                type="button"
                onclick={() => onPauseAutoType?.()}
                class="rounded p-0.5 text-amber-300 hover:bg-amber-500/25 cursor-pointer"
                title="Pause auto-typing"
              >
                <Pause class="w-3.5 h-3.5" />
              </button>
            {/if}
            <button
              type="button"
              onclick={() => onStopAutoType?.()}
              class="rounded p-0.5 text-rose-300 hover:bg-rose-500/25 cursor-pointer"
              title="End auto-typing (Esc)"
            >
              <Square class="w-3 h-3" />
            </button>
          </div>
        {:else if activeSnippet}
          <button
            type="button"
            onclick={() => onAutoTypeText(activeSnippet.code)}
            class="rounded-md p-1 text-emerald-300 hover:bg-emerald-500/20 transition-colors cursor-pointer"
            title={settings.typerDelaySecs > 0
              ? `Auto-type selected code after ${settings.typerDelaySecs}s countdown (Esc cancels)`
              : 'Auto-type selected code into your active editor (Esc stops)'}
          >
            <Keyboard class="w-3.5 h-3.5" />
          </button>
        {/if}

        <button
          type="button"
          onclick={() => {
            onChangeIndex(0);
            selectedSnippetIndex = 0;
            if (onCreateSession) {
              onCreateSession();
            } else {
              onClearHistory();
            }
          }}
          class="inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-[10px] font-medium text-emerald-200 bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-400/25 transition-colors cursor-pointer"
          title="Start a new saved chat (previous chats remain accessible via < >)"
        >
          <Plus class="w-3 h-3" />
          <span class="hidden sm:inline">New Chat</span>
        </button>

        <button
          type="button"
          disabled={effectiveSessions.length <= 1 && entries.length === 0}
          onclick={() => {
            onChangeIndex(0);
            selectedSnippetIndex = 0;
            if (onDeleteSession && activeChat) {
              onDeleteSession(activeChat.id);
            } else {
              onClearHistory();
            }
          }}
          class="rounded-md p-1 text-slate-400 hover:bg-rose-500/20 hover:text-rose-200 disabled:opacity-25 transition-colors cursor-pointer"
          title="Delete active chat"
        >
          <Trash2 class="w-3.5 h-3.5" />
        </button>

        <button
          type="button"
          onclick={onClose}
          class="rounded-md p-1 text-slate-400 hover:bg-rose-500/25 hover:text-rose-200 transition-colors cursor-pointer"
          title="Hide Answer Box"
        >
          <X class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>

    {#if fileDragActive}
      <div class="px-3 py-1.5 bg-emerald-500/15 border-b border-emerald-400/30 text-[11px] font-medium text-emerald-200 text-center shrink-0">
        Drop image or text/code file to solve in this session
      </div>
    {:else if dropFeedback}
      <div
        role="alert"
        class="px-3 py-1.5 bg-rose-500/15 border-b border-rose-400/30 text-[11px] text-rose-200 flex items-center justify-between gap-2 shrink-0"
      >
        <div class="flex items-center gap-1.5 min-w-0">
          <AlertCircle class="w-3.5 h-3.5 text-rose-300 shrink-0" />
          <span class="truncate" title={dropFeedback}>{dropFeedback}</span>
        </div>
        <div class="flex items-center gap-1.5 shrink-0">
          {#if onOpenSettings && errorNeedsSettings(dropFeedback)}
            <button
              type="button"
              onclick={() => {
                onDismissFeedback();
                onOpenSettings();
              }}
              class="rounded bg-white/15 hover:bg-white/25 px-2 py-0.5 text-[10px] font-medium text-white cursor-pointer"
            >
              Set in Settings
            </button>
          {/if}
          <button
            type="button"
            onclick={onDismissFeedback}
            class="rounded p-0.5 text-slate-400 hover:bg-white/10 hover:text-white cursor-pointer"
            title="Dismiss"
          >
            <X class="w-3 h-3" />
          </button>
        </div>
      </div>
    {/if}

    <!-- Live Voice Captions Ticker -->
    {#if listening || liveTranscript}
      <div class="px-3 py-1.5 border-b border-white/10 bg-cyan-950/30 text-[11px] flex items-center justify-between gap-2 shrink-0">
        <div class="flex items-center gap-2 min-w-0">
          <span class="font-mono uppercase text-[10px] px-1.5 py-0.5 rounded bg-cyan-500/20 text-cyan-200 shrink-0 {listening ? 'led-pulse' : ''}">
            {liveTranscript ? (liveTranscript.speaker === 'you' ? 'You' : 'Speaker') : `Mic · ${settings.audioSourceMode.toUpperCase()}`}
          </span>
          <!-- A live caption keeps its newest words visible: the RTL box cuts the start, <bdi> keeps the text LTR. -->
          <span
            class="truncate text-slate-200"
            style={liveTranscript && !liveTranscript.isFinal ? 'direction: rtl; text-align: left;' : undefined}
            title={liveTranscript?.text}
          >
            <bdi>{liveTranscript ? liveTranscript.text : 'Listening for speech... speak or play system audio.'}</bdi>
          </span>
        </div>
        {#if liveTranscript?.isFinal && liveTranscript.text.trim()}
          <button
            type="button"
            aria-disabled={Boolean(aiBlockedReason)}
            onclick={() => onSolveTranscript(liveTranscript.text)}
            class="shrink-0 rounded px-2 py-0.5 text-[10px] font-medium {aiBlockedReason
              ? 'bg-rose-500/20 text-rose-200 opacity-65 cursor-not-allowed'
              : 'bg-cyan-500/25 hover:bg-cyan-500/40 text-cyan-100 cursor-pointer'}"
            title={aiBlockedReason ?? 'Send transcript to AI'}
          >
            Answer
          </button>
        {/if}
      </div>
    {/if}

    <!-- Split Workspace: Main Session Thread (Left) + Extracted Code Snippets Sidebar (Right) -->
    <div
      bind:this={splitContainer}
      class="flex-1 min-h-0 flex overflow-hidden {isResizingSidebar ? 'select-none cursor-col-resize' : ''}"
    >
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        bind:this={scrollContainer}
        onclick={handleBodyClick}
        style={isResizingSidebar ? 'pointer-events: none;' : undefined}
        class="flex-1 min-w-0 overflow-y-auto hud-scroll px-4 py-3 text-[13px] leading-relaxed select-text space-y-4"
      >
        {#if renderedEntries.length === 0}
          <div class="h-full flex flex-col items-center justify-center text-center gap-2 text-slate-400">
            <p class="text-xs font-medium text-slate-300">{activeChat?.title ?? 'Chat'} Ready</p>
            <p class="text-[11px] max-w-sm text-slate-400 leading-relaxed">
              Saved chats stay stored until you delete them. Switch chats anytime with <span class="font-mono text-slate-200">&lt; &gt;</span>. Whatever chat is open receives your Screen, Snip, Voice, Drop, and Follow-up questions.
            </p>
          </div>
        {:else}
          {#each renderedEntries as item, idx (item.entry.id)}
            <div data-entry-idx={idx} class="space-y-2 {idx > 0 ? 'pt-3 border-t border-white/10' : ''}">
              <div class="flex items-center gap-2">
                <span class="text-[9px] font-mono uppercase tracking-wider px-1.5 py-0.5 rounded bg-white/10 text-emerald-300 shrink-0">
                  {sourceBadgeLabel(item.entry.source)}
                </span>
                {#if item.entry.prompt}
                  <div class="text-[11px] text-slate-400 border-l-2 border-emerald-400/50 pl-2 line-clamp-2">
                    {item.entry.prompt}
                  </div>
                {/if}
              </div>

              {#if item.entry.streaming && !item.cleanedText && !item.entry.error}
                <div class="rounded-xl border border-emerald-400/20 bg-emerald-500/[0.06] px-3 py-2.5 inline-flex items-center gap-2 text-xs text-emerald-200">
                  <Loader2 class="w-3.5 h-3.5 animate-spin text-emerald-300" />
                  <span>Analyzing context & generating answer...</span>
                </div>
              {:else}
                {#if item.rendered.html.trim()}
                  <div class="prose-hud space-y-2.5">
                    {@html item.rendered.html}
                  </div>
                {/if}

                {#if showCodeSidebar && item.rendered.codeBlocks.length > 0}
                  <button
                    type="button"
                    onclick={() => {
                      const firstForTurn = allCodeSnippets.find((s) => s.key === `${item.entry.id}-0`);
                      if (firstForTurn) selectedSnippetIndex = firstForTurn.index;
                    }}
                    class="inline-flex items-center gap-1.5 rounded-lg border border-emerald-400/25 bg-emerald-500/[0.08] hover:bg-emerald-500/15 px-2.5 py-1 text-[11px] text-emerald-200 transition-colors cursor-pointer"
                  >
                    <Code2 class="w-3.5 h-3.5" />
                    <span>
                      {item.rendered.codeBlocks.length === 1
                        ? `${item.rendered.codeBlocks[0].language} snippet shown in Code Sidebar →`
                        : `${item.rendered.codeBlocks.length} code snippets shown in Code Sidebar →`}
                    </span>
                  </button>
                {/if}

                {#if item.entry.streaming}
                  <div class="mt-1 inline-flex items-center gap-1.5 text-[11px] text-emerald-300 font-mono">
                    <span class="h-1.5 w-1.5 rounded-full bg-emerald-400 led-pulse"></span>
                    <span>streaming</span>
                  </div>
                {/if}
              {/if}

              <!-- Shown below any text that streamed before the error, so a cut answer stays readable. -->
              {#if item.entry.error}
                <div class="rounded-xl border border-rose-500/30 bg-rose-500/10 p-3 text-xs text-rose-200 space-y-2">
                  <div>{item.entry.error}</div>
                  {#if onOpenSettings && errorNeedsSettings(item.entry.error)}
                    <button
                      type="button"
                      onclick={onOpenSettings}
                      class="inline-flex items-center gap-1.5 rounded-lg bg-white/10 hover:bg-white/20 px-2.5 py-1 text-[11px] font-medium text-white cursor-pointer"
                    >
                      <Settings class="w-3 h-3" />
                      Open AI Models & API Keys
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        {/if}
      </div>

      {#if showCodeSidebar && allCodeSnippets.length > 0 && activeSnippet}
        <!-- WAI-ARIA window splitter pattern: focusable separator supports keyboard resizing. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize code sidebar"
          aria-valuemin={MIN_SIDEBAR_WIDTH_PX}
          aria-valuemax={maxSidebarWidth}
          aria-valuenow={effectiveSidebarWidth}
          tabindex="0"
          title="Drag to resize code sidebar (double-click to reset)"
          onpointerdown={handleSidebarResizeStart}
          ondblclick={resetSidebarWidth}
          onkeydown={handleSidebarResizeKeyDown}
          class="group relative w-1.5 -mr-[4px] z-10 shrink-0 cursor-col-resize flex justify-start pl-px focus:outline-none"
        >
          <div
            class="w-px h-full transition-colors {isResizingSidebar
              ? 'bg-emerald-400/80'
              : 'bg-white/10 group-hover:bg-emerald-400/60 group-focus-visible:bg-emerald-400/80'}"
          ></div>
        </div>
        <aside
          style={`width: ${effectiveSidebarWidth}px;${isResizingSidebar ? ' pointer-events: none;' : ''}`}
          class="shrink-0 bg-black/30 flex flex-col min-h-0 min-w-0"
        >
          <div class="px-2.5 py-2 border-b border-white/10 flex items-center justify-between gap-1.5 shrink-0">
            <div class="inline-flex items-center gap-1.5 text-[11px] font-medium text-emerald-300 min-w-0">
              <Code2 class="w-3.5 h-3.5 shrink-0" />
              <span class="truncate">Code Sidebar</span>
            </div>
            <div class="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onclick={handleCopySidebarSnippet}
                class="rounded px-2 py-0.5 text-[10px] bg-white/10 hover:bg-white/20 text-slate-200 cursor-pointer"
                title="Copy snippet to clipboard"
              >
                {sidebarCopied ? 'Copied' : 'Copy'}
              </button>
              <button
                type="button"
                disabled={typerStatus.state !== 'idle'}
                onclick={() => onAutoTypeText(activeSnippet.code)}
                class="rounded px-2 py-0.5 text-[10px] bg-emerald-500/20 hover:bg-emerald-500/35 disabled:opacity-50 text-emerald-200 cursor-pointer"
                title={settings.typerDelaySecs > 0
                  ? `Auto-type this snippet after ${settings.typerDelaySecs}s countdown`
                  : 'Auto-type this snippet into your editor'}
              >
                {typerStatus.state === 'countdown'
                  ? `${typerStatus.remainingSecs ?? 0}s`
                  : typerStatus.state === 'typing'
                    ? 'Typing'
                    : 'Type'}
              </button>
              {#if settings.typerTapEnabled}
                <label
                  class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] border cursor-pointer select-none transition-colors {typerStatus.state === 'tap' && tapSnippetKey === activeSnippet.key
                    ? 'bg-amber-500/20 border-amber-400/40 text-amber-200'
                    : 'bg-white/5 border-white/10 text-slate-300 hover:bg-white/10'}"
                  title="Tap-to-Type: tick to output this snippet 1 char per keystroke (Esc stops)"
                >
                  <input
                    type="checkbox"
                    checked={typerStatus.state === 'tap' && tapSnippetKey === activeSnippet.key}
                    disabled={typerStatus.state === 'countdown' || typerStatus.state === 'typing' || typerStatus.state === 'paused'}
                    onchange={(e) => {
                      if (e.currentTarget.checked) {
                        tapSnippetKey = activeSnippet.key;
                        onStartTapType?.(activeSnippet.code);
                      } else {
                        tapSnippetKey = null;
                        onStopAutoType?.();
                      }
                    }}
                    class="w-3 h-3 accent-amber-400 cursor-pointer"
                  />
                  <span>Tap</span>
                </label>
              {/if}
            </div>
          </div>

          {#if allCodeSnippets.length > 1}
            <div class="px-2 py-1.5 border-b border-white/10 flex items-center gap-1 overflow-x-auto shrink-0">
              {#each allCodeSnippets as snip (snip.key)}
                <button
                  type="button"
                  onclick={() => (selectedSnippetIndex = snip.index)}
                  class="rounded px-1.5 py-0.5 text-[10px] font-mono shrink-0 cursor-pointer {activeSnippet.index === snip.index
                    ? 'bg-emerald-500/25 text-emerald-200 border border-emerald-400/30'
                    : 'bg-white/5 text-slate-400 hover:text-slate-200'}"
                >
                  #{snip.index + 1} · {snip.language}
                </button>
              {/each}
            </div>
          {/if}

          <div class="flex-1 overflow-auto hud-scroll p-2.5 select-text">
            <div class="text-[9px] font-mono uppercase tracking-wider text-slate-400 mb-1.5">
              {activeSnippet.language} · comment-free ready
            </div>
            <pre class="text-[11px] leading-relaxed font-mono text-emerald-100 whitespace-pre overflow-x-auto"><code>{activeSnippet.code}</code></pre>
          </div>
        </aside>
      {/if}
    </div>

    <!-- Bottom Follow-Up Drawer with Voice Input & Clean Attribution -->
    <div class="px-3 py-2 border-t border-white/10 bg-black/30 shrink-0 space-y-1.5">
      <div class="flex items-center gap-1.5 rounded-xl border border-white/12 bg-white/[0.04] px-2 py-1 focus-within:border-emerald-400/50 transition-colors">
        <button
          type="button"
          aria-disabled={Boolean(!listening && voiceBlockedReason)}
          onclick={() => onToggleMic?.()}
          class="rounded-lg p-1.5 transition-colors {listening
            ? 'bg-cyan-500/25 text-cyan-200 led-pulse cursor-pointer'
            : voiceBlockedReason
              ? 'opacity-55 bg-rose-500/10 text-rose-300 border border-rose-400/25 hover:bg-rose-500/20 cursor-not-allowed'
              : 'text-slate-400 hover:bg-white/10 hover:text-slate-200 cursor-pointer'}"
          title={!listening && voiceBlockedReason
            ? voiceBlockedReason
            : listening
              ? `Stop voice listening (${getOsLabels(platformOs).micKey})`
              : `Voice input into chat (${getOsLabels(platformOs).micKey})`}
        >
          {#if listening}
            <Mic class="w-3.5 h-3.5 text-cyan-300" />
          {:else}
            <MicOff class="w-3.5 h-3.5" />
          {/if}
        </button>

        <input
          bind:this={followUpInput}
          type="text"
          bind:value={followUp}
          onkeydown={handleKeyDown}
          onpointerdown={() => onInputFocusChange(true)}
          onfocus={() => onInputFocusChange(true)}
          onblur={() => onInputFocusChange(false)}
          placeholder={aiBlockedReason
            ? 'AI API key not set. Configure in Settings...'
            : listening
              ? 'Listening... speak or type follow-up in this session...'
              : 'Ask follow-up in same session (text or mic)...'}
          class="flex-1 bg-transparent text-xs text-slate-100 placeholder:text-slate-500 outline-none select-text"
        />

        <button
          type="button"
          aria-disabled={Boolean(aiBlockedReason)}
          disabled={!followUp.trim()}
          onclick={submitFollowUp}
          class="rounded-lg p-1.5 transition-colors disabled:opacity-30 {aiBlockedReason
            ? 'bg-rose-500/15 text-rose-200 opacity-60 cursor-not-allowed'
            : 'bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/35 cursor-pointer'}"
          title={aiBlockedReason ?? 'Send follow-up'}
        >
          <CornerDownLeft class="w-3.5 h-3.5" />
        </button>
      </div>

      <div class="flex items-center justify-between px-1 text-[10px] text-slate-500">
        <span>Active mode: <span class="text-slate-400 font-mono">{settings.activeSkill}</span></span>
        <div class="flex items-center gap-2.5">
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
</div>
