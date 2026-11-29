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
    ChatSession,
    GitHubRepoStats,
    HudWindowLabel,
    LogEntry,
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
  let appLogs = $state<LogEntry[]>([]);
  let profile = $state<CandidateProfile>({ resumeSummary: '', targetRole: '', jobDescription: '' });
  let listening = $state(false);
  let answerOpen = $state(false);
  let chatSessions = $state<ChatSession[]>([
    {
      id: 'default-chat',
      title: 'Chat 1',
      createdAt: Date.now(),
      updatedAt: Date.now(),
      entries: [],
    },
  ]);
  let activeChatId = $state('default-chat');
  const activeSession = $derived(
    chatSessions.find((s) => s.id === activeChatId) ?? chatSessions[0] ?? null
  );
  const entries = $derived(activeSession?.entries ?? []);
  let activeIndex = $state(0);
  let onboardingResetTick = $state(0);
  let snipperOpenTick = $state(0);
  let githubStats = $state<GitHubRepoStats | null>(null);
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
    }, 5500);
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
    const targetSessionId = delta.sessionId || activeChatId;
    chatSessions = chatSessions.map((session) => {
      if (session.id !== targetSessionId) return session;
      const idx = session.entries.findIndex((e) => e.id === delta.requestId);
      if (idx === -1) return session;

      const target = session.entries[idx];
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
      return {
        ...session,
        entries: session.entries.map((item, i) => (i === idx ? next : item)),
      };
    });
  }

  async function toggleMicListening() {
    listening = !listening;
    try {
      if (listening) {
        await hud.startListening();
      } else {
        await hud.stopListening();
      }
    } catch (err) {
      listening = false;
      const msg = err instanceof Error ? err.message : String(err);
      showDropFeedback(msg);
      void hud.logFrontendEvent('ERROR', surface, `Audio listen error: ${msg}`);
    }
  }

  async function refreshLogs() {
    try {
      appLogs = await hud.getAppLogs();
    } catch {
      // Ignore outside native Tauri context
    }
  }

  async function handleRegionSnip(rect: CaptureRect) {
    await hud.closeSnipper();
    await new Promise((resolve) => setTimeout(resolve, 90));
    try {
      await hud.captureAndSolve(rect, undefined, false);
    } catch (err) {
      void hud.logFrontendEvent('ERROR', 'snipper', `Snip capture error: ${err instanceof Error ? err.message : String(err)}`);
    }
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
        if (boot.chats && boot.chats.length > 0) {
          chatSessions = boot.chats;
          activeChatId = boot.activeChatId || boot.chats[0].id;
        }
        globalSettingsHotkeyRegistered = await hud.isSettingsShortcutRegistered();
        if (surface === 'settings') {
          whisperModels = await hud.listWhisperModels();
          profile = await hud.getCandidateProfile();
          appLogs = await hud.getAppLogs();
        }
        if (surface === 'settings' || surface === 'onboarding') {
          void hud.getGitHubStats().then((stats) => {
            githubStats = stats;
          }).catch(() => {});
        }
      } catch {
        // Pure browser preview fallback
      }
    })();

    const onWindowError = (e: ErrorEvent) => {
      void hud.logFrontendEvent('ERROR', surface, `${e.message} (${e.filename}:${e.lineno})`);
    };
    const onUnhandledRejection = (e: PromiseRejectionEvent) => {
      void hud.logFrontendEvent('ERROR', surface, `Unhandled rejection: ${String(e.reason)}`);
    };
    window.addEventListener('error', onWindowError);
    window.addEventListener('unhandledrejection', onUnhandledRejection);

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
      hud.onListeningChanged((nextListening) => {
        listening = nextListening;
      }),
      hud.onAudioError((msg) => {
        showDropFeedback(msg);
      }),
      hud.onVisibilityChanged((snap) => {
        answerOpen = snap.answerOpen;
      }),
      hud.onSnipperOpened(() => {
        snipperOpenTick += 1;
      }),
      hud.onHistoryCleared(() => {
        activeIndex = 0;
      }),
      hud.onChatsUpdated((payload) => {
        if (payload.sessions.length > 0) {
          chatSessions = payload.sessions;
          activeChatId = payload.activeSessionId || payload.sessions[0].id;
          const active = payload.sessions.find((s) => s.id === activeChatId);
          activeIndex = Math.max(0, (active?.entries.length ?? 1) - 1);
        }
      }),
      hud.onOnboardingReset(() => {
        onboardingResetTick += 1;
      }),
      hud.onAnswerInit((init) => {
        const targetId = init.sessionId || activeChatId;
        chatSessions = chatSessions.map((session) => {
          if (session.id !== targetId) return session;
          const existingIdx = session.entries.findIndex((e) => e.id === init.requestId);
          if (existingIdx !== -1) {
            const updated = {
              ...session.entries[existingIdx],
              prompt: init.prompt || session.entries[existingIdx].prompt,
              source: init.source,
              skillId: init.skillId,
              ocrElapsedMs: init.ocrElapsedMs ?? session.entries[existingIdx].ocrElapsedMs,
              streaming: true,
            };
            activeIndex = existingIdx;
            return {
              ...session,
              entries: session.entries.map((item, i) => (i === existingIdx ? updated : item)),
            };
          } else {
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
            const nextEntries = [...session.entries, entry];
            activeIndex = nextEntries.length - 1;
            return {
              ...session,
              entries: nextEntries,
            };
          }
        });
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
        liveTranscript = null;
        listening = false;
        answerOpen = false;
        activeIndex = 0;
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
      window.removeEventListener('error', onWindowError);
      window.removeEventListener('unhandledrejection', onUnhandledRejection);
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
    downloadProgress = {
      modelId,
      downloadedBytes: 0,
      percent: 0,
      done: false,
      status: 'downloading',
    };
    try {
      await hud.downloadWhisperModel(modelId, (prog) => {
        downloadProgress = prog;
      });
      whisperModels = await hud.listWhisperModels();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      const cancelled = msg.toLowerCase().includes('cancel');
      downloadProgress = {
        modelId,
        downloadedBytes: 0,
        percent: 0,
        done: true,
        status: cancelled ? 'cancelled' : 'error',
        error: cancelled ? null : msg,
      };
      void hud.logFrontendEvent(cancelled ? 'INFO' : 'ERROR', 'whisper', `Download ${modelId}: ${msg}`);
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
    onSnap={() => void hud.captureAndSolve(undefined, undefined, false).catch(() => {})}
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
    sessions={chatSessions}
    activeSessionId={activeChatId}
    {entries}
    {activeIndex}
    {liveTranscript}
    {listening}
    {fileDragActive}
    {dropFeedback}
    onSelectSession={(sessionId) => {
      activeChatId = sessionId;
      const target = chatSessions.find((s) => s.id === sessionId);
      activeIndex = Math.max(0, (target?.entries.length ?? 1) - 1);
      void hud.selectChatSession(sessionId);
    }}
    onCreateSession={() => void hud.createChatSession()}
    onDeleteSession={(sessionId) => void hud.deleteChatSession(sessionId)}
    onChangeIndex={(idx) => (activeIndex = idx)}
    onSubmitFollowUp={(prompt) => void hud.askAiPrompt(prompt, 'chat').catch(() => {})}
    onSolveTranscript={(text) => void hud.askAiPrompt(text, 'voice').catch(() => {})}
    onToggleMic={() => void toggleMicListening()}
    onOpenSettings={() => void hud.toggleSettings(true)}
    onOpenUrl={(url) => void hud.openExternalUrl(url)}
    onCopyText={handleCopy}
    onAutoTypeText={(code) =>
      void hud.autoTypeText(code).catch((err) => {
        const msg = err instanceof Error ? err.message : String(err);
        showDropFeedback(msg);
        void hud.logFrontendEvent('ERROR', 'typer', msg);
      })}
    {typerStatus}
    onPauseAutoType={() => void hud.pauseAutoType()}
    onResumeAutoType={() => void hud.resumeAutoType()}
    onStopAutoType={() => void hud.cancelAutoType()}
    onClearHistory={() => void hud.createChatSession()}
    onClose={() => {
      answerOpen = false;
      void hud.closeAnswerDeck();
    }}
    onInputFocusChange={(focused) => void hud.setFocusUnlock('answer', focused)}
  />
{:else if surface === 'snipper'}
  <SnipperOverlay
    openTick={snipperOpenTick}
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
    {githubStats}
    logs={appLogs}
    {fileDragActive}
    {dropFeedback}
    onSave={saveSettings}
    onSaveKey={(provider, key) =>
      void hud.setProviderApiKey(provider, key).then((keys) => (apiKeysConfigured = keys))}
    onVerifyKey={(provider, key, baseUrl) => hud.verifyProviderKey(provider, key, baseUrl)}
    onDownloadWhisper={handleDownloadWhisper}
    onPauseDownload={() => {
      if (downloadProgress) downloadProgress = { ...downloadProgress, status: 'paused' };
      void hud.pauseWhisperDownload();
    }}
    onResumeDownload={() => {
      if (downloadProgress) downloadProgress = { ...downloadProgress, status: 'downloading' };
      void hud.resumeWhisperDownload();
    }}
    onCancelDownload={() => {
      void hud.cancelWhisperDownload();
    }}
    onRefreshLogs={() => void refreshLogs()}
    onClearLogs={() => {
      appLogs = [];
      void hud.clearAppLogs();
    }}
    onCopyText={handleCopy}
    onOpenUrl={(url) => void hud.openExternalUrl(url)}
    onSaveProfile={(nextProfile) => {
      profile = nextProfile;
      void hud.saveCandidateProfile(nextProfile);
    }}
    onResetDefaults={() =>
      void hud.resetSettingsToDefaults().then((boot) => {
        settings = boot.settings;
        stealth = boot.stealth;
      })}
    onRestartOnboarding={() => void hud.restartOnboarding()}
    onClose={() => void hud.toggleSettings(false)}
    onQuit={() => void hud.quitApp()}
  />
{:else}
  <Onboarding
    {settings}
    {stealth}
    {apiKeysConfigured}
    {githubStats}
    resetTick={onboardingResetTick}
    onSaveKey={(provider, key) =>
      void hud.setProviderApiKey(provider, key).then((keys) => (apiKeysConfigured = keys))}
    onVerifyKey={(provider, key) => hud.verifyProviderKey(provider, key)}
    onOpenUrl={(url) => void hud.openExternalUrl(url)}
    onFinish={(next) => void hud.completeOnboarding(next)}
  />
{/if}
