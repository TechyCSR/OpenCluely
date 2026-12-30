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
    MessageSquare,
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
    Zap,
  } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { getOsLabels } from '../lib/platform';
  import { renderAssistantMarkdown } from '../lib/markdown';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import { stripReasoningTags } from '../lib/sanitizer';
  import type {
    AnswerEntry,
    AppSettings,
    ChatSession,
    DialogueTurn,
    TranscriptLine,
    TyperStatusPayload,
  } from '../lib/types';

  interface Props {
    platformOs?: string;
    settings: AppSettings;
    sessions?: ChatSession[];
    activeSessionId?: string;
    entries: AnswerEntry[];
    activeIndex: number;
    liveTranscript: TranscriptLine | null;
    dialogue?: DialogueTurn[];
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
    onToggleAutoAnswer?: (enabled: boolean) => void;
    onClearTranscript?: () => void;
    onClearDialogue?: () => void;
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
    dialogue = [],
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
    onToggleAutoAnswer,
    onClearTranscript,
    onClearDialogue,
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

  let followUp = $state('');
  let copiedFeedback = $state(false);
  let sidebarCopied = $state(false);
  let showCodeSidebar = $state(true);
  let showTranscriptPanel = $state(false);
  let selectedSnippetIndex = $state(0);
  let tapSnippetKey = $state<string | null>(null);
  let followUpInput = $state<HTMLInputElement | null>(null);
  let scrollContainer = $state<HTMLDivElement | null>(null);
  let lastSnippetCount = 0;
  let lastFocusTick = 0;
  let lastPanicTick = 0;
  const renderedEntryCache = new Map<
    string,
    { content: string; strip: boolean; cleanedText: string; rendered: ReturnType<typeof renderAssistantMarkdown> }
  >();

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
  const renderedEntries = $derived.by(() => {
    if (entries.length === 0 || renderedEntryCache.size > 120) {
      renderedEntryCache.clear();
    }
    return entries.map((entry) => {
      if (!entry.streaming) {
        const cached = renderedEntryCache.get(entry.id);
        if (cached && cached.content === entry.content && cached.strip === showCodeSidebar) {
          return {
            entry,
            cleanedText: cached.cleanedText,
            rendered: cached.rendered,
          };
        }
      }
      const cleanedText = stripReasoningTags(entry.content);
      const rendered = renderAssistantMarkdown(cleanedText, {
        stripCodeBlocksToSidebar: showCodeSidebar,
      });
      if (!entry.streaming) {
        renderedEntryCache.set(entry.id, {
          content: entry.content,
          strip: showCodeSidebar,
          cleanedText,
          rendered,
        });
      }
      return {
        entry,
        cleanedText,
        rendered,
      };
    });
  });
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
      case 'live_auto':
        return 'Auto';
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
        {#if onToggleAutoAnswer}
          <button
            type="button"
            aria-pressed={settings.liveAutoAnswer}
            onclick={() => onToggleAutoAnswer(!settings.liveAutoAnswer)}
            class="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] font-mono uppercase transition-colors cursor-pointer {settings.liveAutoAnswer
              ? 'bg-emerald-500/25 text-emerald-200 border border-emerald-400/35'
              : 'bg-white/[0.06] text-slate-300 hover:text-white'}"
            title={settings.liveAutoAnswer
              ? 'Auto-Answer ON: spoken interviewer questions answer live'
              : 'Auto-Answer OFF: toggle live interviewer auto-answers'}
          >
            <Zap class="w-3 h-3" />
            <span>Auto</span>
          </button>
        {/if}

        {#if dialogue.length > 0 || listening}
          <button
            type="button"
            onclick={() => (showTranscriptPanel = !showTranscriptPanel)}
            class="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] font-medium transition-colors cursor-pointer {showTranscriptPanel
              ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-400/30'
              : 'bg-white/[0.06] text-slate-300 hover:text-white'}"
            title="Show or hide live 2-speaker conversation transcript"
          >
            <MessageSquare class="w-3 h-3" />
            <span>Transcript{dialogue.length > 0 ? ` (${dialogue.length})` : ''}</span>
          </button>
        {/if}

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
            {liveTranscript ? (liveTranscript.speaker === 'you' ? 'You' : 'Interviewer') : `Mic · ${settings.audioSourceMode.toUpperCase()}`}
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
        <div class="flex items-center gap-1 shrink-0">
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
          {#if liveTranscript?.text.trim() || dialogue.length > 0}
            <button
              type="button"
              aria-label="Clear recorded text"
              onclick={() => {
                onClearTranscript?.();
                onClearDialogue?.();
              }}
              class="inline-flex items-center gap-0.5 shrink-0 rounded px-1.5 py-0.5 text-[10px] text-slate-300 bg-white/10 hover:bg-rose-500/25 hover:text-rose-100 cursor-pointer transition-colors"
              title="Clear recorded caption text and conversation context"
            >
              <X class="w-3 h-3" />
              <span>Clear</span>
            </button>
          {/if}
        </div>
      </div>
    {/if}

    <!-- Expandable 2-Speaker Live Dialogue Transcript -->
    {#if showTranscriptPanel && dialogue.length > 0}
      <div class="px-3 py-2 border-b border-white/10 bg-black/35 max-h-[148px] overflow-y-auto hud-scroll space-y-1.5 shrink-0">
        <div class="flex items-center justify-between text-[10px] text-slate-400">
          <span class="font-mono uppercase tracking-wider">Live Dialogue ({dialogue.length})</span>
          {#if onClearDialogue}
            <button
              type="button"
              onclick={onClearDialogue}
              class="hover:text-rose-300 transition-colors cursor-pointer"
            >
              Clear
            </button>
          {/if}
        </div>
        {#each dialogue as turn (turn.id)}
          <div class="flex items-start justify-between gap-2 text-[11px] leading-snug">
            <div class="min-w-0">
              <span class="inline-block font-mono uppercase text-[9px] px-1 py-0.5 rounded mr-1.5 {turn.speaker === 'you'
                ? 'bg-emerald-500/20 text-emerald-200'
                : 'bg-cyan-500/20 text-cyan-200'}">
                {turn.speaker === 'you' ? 'You' : 'Interviewer'}
              </span>
              <span class="text-slate-200">{turn.text}</span>
            </div>
            {#if turn.speaker === 'interviewer'}
              <button
                type="button"
                onclick={() => onSolveTranscript(turn.text)}
                class="shrink-0 rounded px-1.5 py-0.5 text-[9px] font-medium bg-white/10 hover:bg-cyan-500/25 text-cyan-200 cursor-pointer"
              >
                Ask AI
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    <!-- Split Workspace: Main Session Thread (Left) + Extracted Code Snippets Sidebar (Right) -->
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        bind:this={scrollContainer}
        onclick={handleBodyClick}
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
        <aside class="w-[265px] shrink-0 border-l border-white/10 bg-black/30 flex flex-col min-h-0">
          <div class="px-2.5 py-2 border-b border-white/10 flex items-center justify-between gap-1.5 shrink-0">
            <div class="inline-flex items-center gap-1.5 text-[11px] font-medium text-emerald-300">
              <Code2 class="w-3.5 h-3.5" />
              <span>Code Sidebar</span>
            </div>
            <div class="flex items-center gap-1">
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
              : `Voice input for AI dialogue context (${getOsLabels(platformOs).micKey})`}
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
              ? 'Listening (speech saved to AI context)... type manual question here...'
              : 'Ask follow-up in this session (type here)...'}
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
