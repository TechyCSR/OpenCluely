<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { writeText } from '@tauri-apps/plugin-clipboard-manager';
  import { createHudClient, defaultSettings } from './stores/app.svelte';
  import { clonePlain } from './lib/clone';
  import type {
    AnswerEntry,
    AppSettings,
    AudioSourceMode,
    CandidateProfile,
    CaptureRect,
    HudWindowLabel,
    ModelDownloadProgress,
    StealthStatus,
    StreamDelta,
    TranscriptLine,
    TyperStatusPayload,
    WhisperModelId,
    WhisperModelSpec,
  } from './lib/types';
  import CommandPill from './windows/CommandPill.svelte';
  import AnswerDeck from './windows/AnswerDeck.svelte';
  import SnipperOverlay from './windows/SnipperOverlay.svelte';
  import SettingsDrawer from './windows/SettingsDrawer.svelte';
  import Onboarding from './windows/Onboarding.svelte';

  function resolveSurface(): HudWindowLabel {
    try {
      const label = getCurrentWindow().label;
      if (label === 'answer' || label === 'snipper' || label === 'settings' || label === 'onboarding') {
        return label;
      }
    } catch {
      const hash = window.location.hash.replace('#', '');
      if (hash === 'answer' || hash === 'snipper' || hash === 'settings' || hash === 'onboarding') {
        return hash;
      }
    }
    return 'pill';
  }

  const surface = resolveSurface();
  const hud = createHudClient();

  let settings = $state<AppSettings>(clonePlain(defaultSettings));
  let stealth = $state<StealthStatus>({
    captureExcluded: true,
    nonActivating: true,
    layeredStripped: false,
    summary: 'Initializing Windows stealth...',
  });
  let apiKeysConfigured = $state<Record<string, boolean>>({});
  let whisperModels = $state<WhisperModelSpec[]>([]);
  let downloadProgress = $state<ModelDownloadProgress | null>(null);
  let profile = $state<CandidateProfile>({ resumeSummary: '', targetRole: '', jobDescription: '' });
  let listening = $state(false);
  let answerOpen = $state(false);
  let entries = $state<AnswerEntry[]>([]);
  let activeIndex = $state(0);
  let liveTranscript = $state<TranscriptLine | null>(null);
  let fileDragActive = $state(false);
  let dropFeedback = $state<string | null>(null);
  let collapsePopoversTick = $state(0);
  let globalSettingsHotkeyRegistered = $state(false);
  let typerStatus = $state<TyperStatusPayload>({
    state: 'idle',
    typedChars: 0,
    totalChars: 0,
  });
  let dropFeedbackTimer: ReturnType<typeof setTimeout> | null = null;

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (!globalSettingsHotkeyRegistered && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key === ',') {
      e.preventDefault();
      void hud.toggleSettings();
      return;
    }
    if (surface === 'settings' && e.key === 'Escape' && !(e.target instanceof HTMLSelectElement)) {
      e.preventDefault();
      void hud.toggleSettings(false);
    }
  }

  function showDropFeedback(message: string) {
    dropFeedback = message;
    if (dropFeedbackTimer) clearTimeout(dropFeedbackTimer);
    dropFeedbackTimer = setTimeout(() => {
      dropFeedback = null;
    }, 3500);
  }

  async function handleDroppedFiles(paths: string[]) {
    const firstPath = paths[0];
    if (!firstPath) return;

    try {
      if (surface === 'settings') {
        const text = await hud.readDroppedText(firstPath);
        const nextProfile: CandidateProfile = {
          ...profile,
          resumeSummary: text.trim(),
        };
        profile = nextProfile;
        await hud.saveCandidateProfile(nextProfile);
        const fileName = firstPath.split(/[/\\]/).pop() ?? 'file';
        showDropFeedback(`Loaded resume from ${fileName}`);
      } else if (surface === 'pill' || surface === 'answer') {
        await hud.solveDroppedFile(firstPath);
      }
    } catch (err) {
      showDropFeedback(err instanceof Error ? err.message : String(err));
    }
  }

  function applyDelta(delta: StreamDelta) {
    const idx = entries.findIndex((e) => e.id === delta.requestId);
    if (idx === -1) return;

    const target = entries[idx];
    const next = { ...target };
    if (delta.kind === 'start') {
      next.provider = delta.provider;
      next.model = delta.model;
      next.streaming = true;
    } else if (delta.kind === 'chunk' && delta.text) {
      next.content += delta.text;
      next.latencyMs = delta.latencyMs ?? next.latencyMs;
    } else if (delta.kind === 'done') {
      next.streaming = false;
      next.latencyMs = delta.latencyMs ?? next.latencyMs;
    } else if (delta.kind === 'error') {
      next.streaming = false;
      next.error = delta.error ?? 'Unknown AI error';
    }
    entries = entries.map((item, i) => (i === idx ? next : item));
  }

  async function toggleMicListening() {
    listening = !listening;
    try {
      if (listening) {
        await hud.startListening();
      } else {
        await hud.stopListening();
      }
    } catch {
      listening = false;
    }
  }

  async function handleRegionSnip(rect: CaptureRect) {
    await hud.closeSnipper();
    await new Promise((resolve) => setTimeout(resolve, 90));
    await hud.captureAndSolve(rect, undefined, false);
  }

  $effect(() => {
    if (surface !== 'pill' || !settings.liveWatchEnabled) return;
    const ms = Math.max(1200, settings.liveWatchIntervalMs || 2500);
    const id = setInterval(() => {
      void hud.captureAndSolve(undefined, undefined, true);
    }, ms);
    return () => clearInterval(id);
  });

  onMount(() => {
    void (async () => {
      try {
        const boot = await hud.bootstrap();
        settings = boot.settings;
        stealth = boot.stealth;
        answerOpen = boot.visibility.answerOpen;
        apiKeysConfigured = boot.apiKeysConfigured;
        globalSettingsHotkeyRegistered = await hud.isSettingsShortcutRegistered();
        if (surface === 'settings') {
          whisperModels = await hud.listWhisperModels();
          profile = await hud.getCandidateProfile();
        }
      } catch {
        // Pure browser preview fallback
      }
    })();

    const unlistenPromise = Promise.all([
      hud.onSettingsUpdated((next) => {
        settings = next;
      }),
      hud.onStealthChanged((next) => {
        stealth = next;
      }),
      hud.onKeysUpdated((keys) => {
        apiKeysConfigured = keys;
      }),
      hud.onAnswerInit((init) => {
        const entry: AnswerEntry = {
          id: init.requestId,
          prompt: init.prompt,
          source: init.source,
          skillId: init.skillId,
          ocrElapsedMs: init.ocrElapsedMs,
          content: '',
          streaming: true,
          createdAt: Date.now(),
        };
        entries = [...entries, entry];
        activeIndex = entries.length - 1;
        answerOpen = true;
      }),
      hud.onAnswerDelta((delta) => {
        applyDelta(delta);
      }),
      hud.onTranscriptLine((line) => {
        liveTranscript = line;
      }),
      hud.onShortcutSnap(() => {
        if (surface === 'pill') {
          void hud.captureAndSolve(undefined, undefined, false);
        }
      }),
      hud.onShortcutMic(() => {
        if (surface === 'pill') {
          void toggleMicListening();
        }
      }),
      hud.onPanicWipe(() => {
        entries = [];
        liveTranscript = null;
        listening = false;
        answerOpen = false;
      }),
      hud.onCollapsePopovers(() => {
        collapsePopoversTick += 1;
      }),
      hud.onTyperState((payload) => {
        if (payload.state === 'done' || payload.state === 'cancelled') {
          typerStatus = { state: 'idle', typedChars: 0, totalChars: 0 };
        } else {
          typerStatus = {
            state: payload.state,
            typedChars: payload.typedChars || typerStatus.typedChars,
            totalChars: payload.totalChars || typerStatus.totalChars,
          };
        }
      }),
      hud
        .onDragDrop((payload) => {
          if (payload.type === 'enter' || payload.type === 'over') {
            fileDragActive = true;
          } else if (payload.type === 'leave') {
            fileDragActive = false;
          } else if (payload.type === 'drop') {
            fileDragActive = false;
            void handleDroppedFiles(payload.paths);
          }
        })
        .catch(() => () => {}),
    ]);

    return () => {
      void unlistenPromise.then((fns) => fns.forEach((u) => u()));
    };
  });

  async function saveSettings(next: AppSettings) {
    settings = next;
    try {
      stealth = await hud.updateSettings(next);
    } catch {
      // Ignore outside native Tauri context
    }
  }

  async function handleCopy(text: string) {
    try {
      await writeText(text);
    } catch {
      await navigator.clipboard?.writeText(text);
    }
  }

  async function handleDownloadWhisper(modelId: WhisperModelId) {
    downloadProgress = { modelId, downloadedBytes: 0, percent: 0, done: false };
    try {
      await hud.downloadWhisperModel(modelId, (prog) => {
        downloadProgress = prog;
      });
      whisperModels = await hud.listWhisperModels();
    } catch {
      downloadProgress = null;
    }
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

{#if surface === 'pill'}
  <CommandPill
    {settings}
    {stealth}
    {listening}
    {answerOpen}
    {fileDragActive}
    {dropFeedback}
    {collapsePopoversTick}
    onSnap={() => void hud.captureAndSolve(undefined, undefined, false)}
    onSnip={() => void hud.openSnipper()}
    onToggleMic={() => void toggleMicListening()}
    onCycleAudioMode={(mode: AudioSourceMode) =>
      void saveSettings({ ...settings, audioSourceMode: mode })}
    onSelectSkill={(activeSkill) => void saveSettings({ ...settings, activeSkill })}
    onSelectLanguage={(codingLanguage) => void saveSettings({ ...settings, codingLanguage })}
    onToggleAnswer={() => {
      answerOpen = !answerOpen;
      void (answerOpen ? hud.openAnswerDeck() : hud.closeAnswerDeck());
    }}
    onToggleClickThrough={() => void hud.toggleClickThrough()}
    onOpenSettings={() => void hud.toggleSettings()}
    onHideAll={() => void hud.toggleVisibility()}
    onPopoverStateChange={(open) => void hud.setPillPopover(open)}
  />
{:else if surface === 'answer'}
  <AnswerDeck
    {settings}
    {entries}
    {activeIndex}
    {liveTranscript}
    {fileDragActive}
    {dropFeedback}
    onChangeIndex={(idx) => (activeIndex = idx)}
    onSubmitFollowUp={(prompt) => void hud.askAiPrompt(prompt, 'chat')}
    onSolveTranscript={(text) => void hud.askAiPrompt(text, 'voice')}
    onCopyText={handleCopy}
    onAutoTypeText={(code) => void hud.autoTypeText(code)}
    {typerStatus}
    onPauseAutoType={() => void hud.pauseAutoType()}
    onResumeAutoType={() => void hud.resumeAutoType()}
    onStopAutoType={() => void hud.cancelAutoType()}
    onClearHistory={() => {
      entries = [];
      activeIndex = 0;
      void hud.clearHistory();
    }}
    onClose={() => {
      answerOpen = false;
      void hud.closeAnswerDeck();
    }}
    onInputFocusChange={(focused) => void hud.setFocusUnlock('answer', focused)}
  />
{:else if surface === 'snipper'}
  <SnipperOverlay
    onConfirmRegion={(rect) => void handleRegionSnip(rect)}
    onCancel={() => void hud.closeSnipper()}
  />
{:else if surface === 'settings'}
  <SettingsDrawer
    {settings}
    {stealth}
    {apiKeysConfigured}
    {whisperModels}
    {downloadProgress}
    {profile}
    {fileDragActive}
    {dropFeedback}
    onSave={saveSettings}
    onSaveKey={(provider, key) =>
      void hud.setProviderApiKey(provider, key).then((keys) => (apiKeysConfigured = keys))}
    onDownloadWhisper={handleDownloadWhisper}
    onSaveProfile={(nextProfile) => {
      profile = nextProfile;
      void hud.saveCandidateProfile(nextProfile);
    }}
    onClose={() => void hud.toggleSettings(false)}
    onQuit={() => void hud.quitApp()}
  />
{:else}
  <Onboarding
    {settings}
    {stealth}
    {apiKeysConfigured}
    onSaveKey={(provider, key) =>
      void hud.setProviderApiKey(provider, key).then((keys) => (apiKeysConfigured = keys))}
    onFinish={(next) => void hud.completeOnboarding(next)}
  />
{/if}
