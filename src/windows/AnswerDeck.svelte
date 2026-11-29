<script lang="ts">
  import {
    ChevronLeft,
    ChevronRight,
    Clipboard,
    CornerDownLeft,
    GripHorizontal,
    Keyboard,
    Pause,
    Play,
    Sparkles,
    Square,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { renderAssistantMarkdown } from '../lib/markdown';
  import { stripReasoningTags } from '../lib/sanitizer';
  import type { AnswerEntry, AppSettings, TranscriptLine, TyperStatusPayload } from '../lib/types';

  interface Props {
    settings: AppSettings;
    entries: AnswerEntry[];
    activeIndex: number;
    liveTranscript: TranscriptLine | null;
    typerStatus?: TyperStatusPayload;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    onChangeIndex: (index: number) => void;
    onSubmitFollowUp: (prompt: string) => void;
    onSolveTranscript: (text: string) => void;
    onCopyText: (text: string) => void;
    onAutoTypeText: (text: string) => void;
    onPauseAutoType?: () => void;
    onResumeAutoType?: () => void;
    onStopAutoType?: () => void;
    onClearHistory: () => void;
    onClose: () => void;
    onInputFocusChange: (focused: boolean) => void;
  }

  let {
    settings,
    entries,
    activeIndex,
    liveTranscript,
    typerStatus = { state: 'idle', typedChars: 0, totalChars: 0 },
    fileDragActive = false,
    dropFeedback = null,
    onChangeIndex,
    onSubmitFollowUp,
    onSolveTranscript,
    onCopyText,
    onAutoTypeText,
    onPauseAutoType,
    onResumeAutoType,
    onStopAutoType,
    onClearHistory,
    onClose,
    onInputFocusChange,
  }: Props = $props();

  let followUp = $state('');
  let copiedFeedback = $state(false);

  const currentEntry = $derived(entries[activeIndex] ?? null);
  const cleanedText = $derived(currentEntry ? stripReasoningTags(currentEntry.content) : '');
  const rendered = $derived(renderAssistantMarkdown(cleanedText));

  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(11, 13, 18, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  function handleBodyClick(event: MouseEvent) {
    const target = event.target as HTMLElement | null;
    const btn = target?.closest('button[data-action]') as HTMLButtonElement | null;
    if (!btn) return;

    const action = btn.dataset.action;
    const idx = Number(btn.dataset.codeIndex ?? '-1');
    const block = rendered.codeBlocks[idx];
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

  function handleCopyAll() {
    if (!cleanedText) return;
    onCopyText(cleanedText);
    copiedFeedback = true;
    setTimeout(() => {
      copiedFeedback = false;
    }, 1200);
  }

  function submitFollowUp() {
    const text = followUp.trim();
    if (!text) return;
    followUp = '';
    onSubmitFollowUp(text);
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitFollowUp();
    }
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
      <div class="flex items-center gap-2 min-w-0 pointer-events-none">
        <GripHorizontal class="w-3.5 h-3.5 text-slate-500 shrink-0 pointer-events-none" />
        <Sparkles class="w-3.5 h-3.5 text-emerald-400 shrink-0 pointer-events-none" />
        <span class="text-[11px] font-medium truncate text-slate-200">
          {#if currentEntry}
            {currentEntry.model ?? currentEntry.provider ?? 'Ready'}
            {#if currentEntry.latencyMs}
              <span class="text-slate-400 font-mono"> · {currentEntry.latencyMs}ms</span>
            {/if}
            {#if currentEntry.ocrElapsedMs}
              <span class="text-emerald-300/80 font-mono"> · OCR {currentEntry.ocrElapsedMs}ms</span>
            {/if}
          {:else}
            OpenCluely Deck
          {/if}
        </span>
      </div>

      <div class="flex items-center gap-1 shrink-0">
        {#if entries.length > 1}
          <div class="flex items-center gap-0.5 rounded-md bg-white/[0.05] px-1 py-0.5 mr-1">
            <button
              type="button"
              disabled={activeIndex <= 0}
              onclick={() => onChangeIndex(Math.max(0, activeIndex - 1))}
              class="p-0.5 text-slate-300 disabled:opacity-30 hover:text-white cursor-pointer"
              title="Previous answer"
            >
              <ChevronLeft class="w-3.5 h-3.5" />
            </button>
            <span class="text-[10px] font-mono text-slate-400 px-1">
              {activeIndex + 1}/{entries.length}
            </span>
            <button
              type="button"
              disabled={activeIndex >= entries.length - 1}
              onclick={() => onChangeIndex(Math.min(entries.length - 1, activeIndex + 1))}
              class="p-0.5 text-slate-300 disabled:opacity-30 hover:text-white cursor-pointer"
              title="Next answer"
            >
              <ChevronRight class="w-3.5 h-3.5" />
            </button>
          </div>
        {/if}

        <button
          type="button"
          onclick={handleCopyAll}
          disabled={!cleanedText}
          class="rounded-md px-1.5 py-1 text-[11px] text-slate-300 hover:bg-white/10 hover:text-white disabled:opacity-30 transition-colors cursor-pointer"
          title="Copy full response"
        >
          {#if copiedFeedback}
            <span class="text-emerald-300 font-mono text-[10px]">OK</span>
          {:else}
            <Clipboard class="w-3.5 h-3.5" />
          {/if}
        </button>

        {#if typerStatus.state === 'typing' || typerStatus.state === 'paused'}
          <div class="flex items-center gap-0.5 rounded-md border border-emerald-400/30 bg-emerald-500/15 px-1.5 py-0.5">
            <span class="text-[10px] font-mono text-emerald-200 px-1">
              {typerStatus.state === 'paused' ? 'Paused' : `${typerStatus.typedChars}/${typerStatus.totalChars}`}
            </span>
            {#if typerStatus.state === 'paused'}
              <button
                type="button"
                onclick={() => onResumeAutoType?.()}
                class="rounded p-0.5 text-emerald-300 hover:bg-emerald-500/25 cursor-pointer"
                title="Resume auto-typing (Play)"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
            {:else}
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
        {:else if rendered.codeBlocks.length > 0}
          <button
            type="button"
            onclick={() => onAutoTypeText(rendered.codeBlocks[0].code)}
            class="rounded-md p-1 text-emerald-300 hover:bg-emerald-500/20 transition-colors cursor-pointer"
            title="Auto-type primary code block (Esc aborts)"
          >
            <Keyboard class="w-3.5 h-3.5" />
          </button>
        {/if}

        <button
          type="button"
          onclick={onClearHistory}
          disabled={entries.length === 0}
          class="rounded-md p-1 text-slate-400 hover:bg-white/10 hover:text-slate-100 disabled:opacity-30 transition-colors cursor-pointer"
          title="Clear session history"
        >
          <Trash2 class="w-3.5 h-3.5" />
        </button>

        <button
          type="button"
          onclick={onClose}
          class="rounded-md p-1 text-slate-400 hover:bg-rose-500/25 hover:text-rose-200 transition-colors cursor-pointer"
          title="Hide deck"
        >
          <X class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>

    {#if fileDragActive}
      <div class="px-3 py-1.5 bg-emerald-500/15 border-b border-emerald-400/30 text-[11px] font-medium text-emerald-200 text-center shrink-0">
        Drop image or text/code file to solve
      </div>
    {:else if dropFeedback}
      <div class="px-3 py-1.5 bg-amber-500/15 border-b border-amber-400/30 text-[11px] text-amber-200 shrink-0">
        {dropFeedback}
      </div>
    {/if}

    <!-- Live Transcription Ticker (only visible when listening) -->
    {#if liveTranscript}
      <div class="px-3 py-1.5 border-b border-white/10 bg-cyan-950/25 text-[11px] flex items-center justify-between gap-2 shrink-0">
        <div class="flex items-center gap-2 min-w-0">
          <span class="font-mono uppercase text-[10px] px-1.5 py-0.5 rounded bg-cyan-500/20 text-cyan-200 shrink-0">
            {liveTranscript.speaker}
          </span>
          <span class="truncate text-slate-200">{liveTranscript.text}</span>
        </div>
        {#if liveTranscript.isFinal}
          <button
            type="button"
            onclick={() => onSolveTranscript(liveTranscript.text)}
            class="shrink-0 rounded bg-cyan-500/25 hover:bg-cyan-500/40 px-2 py-0.5 text-[10px] font-medium text-cyan-100 cursor-pointer"
          >
            Answer
          </button>
        {/if}
      </div>
    {/if}

    <!-- Stacked Content Area -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div onclick={handleBodyClick} class="flex-1 overflow-y-auto hud-scroll px-4 py-3 text-[13px] leading-relaxed select-text">
      {#if !currentEntry}
        <div class="h-full flex flex-col items-center justify-center text-center gap-2 text-slate-400">
          <p class="text-xs font-medium text-slate-300">Ready for input</p>
          <p class="text-[11px] max-w-xs text-slate-400">
            Press <span class="font-mono text-slate-200">Ctrl+Shift+S</span> to capture screen,
            <span class="font-mono text-slate-200">Alt+R</span> for live voice, or ask a follow-up below.
          </p>
        </div>
      {:else if currentEntry.error}
        <div class="rounded-xl border border-rose-500/30 bg-rose-500/10 p-3 text-xs text-rose-200">
          {currentEntry.error}
        </div>
      {:else}
        {#if currentEntry.prompt}
          <div class="mb-2.5 text-[11px] text-slate-400 border-l-2 border-emerald-400/50 pl-2.5 line-clamp-2">
            {currentEntry.prompt}
          </div>
        {/if}

        <div class="prose-hud space-y-2.5">
          {@html rendered.html}
        </div>

        {#if currentEntry.streaming}
          <div class="mt-2 inline-flex items-center gap-1.5 text-[11px] text-emerald-300 font-mono">
            <span class="h-1.5 w-1.5 rounded-full bg-emerald-400 led-pulse"></span>
            <span>streaming</span>
          </div>
        {/if}
      {/if}
    </div>

    <!-- Bottom Follow-Up Drawer (unlocks focus ONLY while editing) -->
    <div class="px-3 py-2 border-t border-white/10 bg-black/25 shrink-0">
      <div class="flex items-center gap-2 rounded-xl border border-white/12 bg-white/[0.04] px-2.5 py-1.5 focus-within:border-emerald-400/50 transition-colors">
        <input
          type="text"
          bind:value={followUp}
          onkeydown={handleKeyDown}
          onfocus={() => onInputFocusChange(true)}
          onblur={() => onInputFocusChange(false)}
          placeholder="Click to ask a follow-up (keeps foreground focus otherwise)..."
          class="flex-1 bg-transparent text-xs text-slate-100 placeholder:text-slate-500 outline-none select-text"
        />
        <button
          type="button"
          onclick={submitFollowUp}
          disabled={!followUp.trim()}
          class="rounded-lg p-1.5 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/35 disabled:opacity-30 transition-colors cursor-pointer"
          title="Send"
        >
          <CornerDownLeft class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  </div>
</div>
