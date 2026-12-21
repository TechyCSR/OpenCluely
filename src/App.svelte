<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { writeText } from '@tauri-apps/plugin-clipboard-manager';
  import { createHudClient, defaultSettings } from './stores/app.svelte';
  import { clonePlain } from './lib/clone';
  import { applyAnswerDelta, mergeBackendChats, upsertAnswerInit } from './lib/chatSync';
  import type { MacosPermissionsStatus } from './lib/platform';
  import { checkAiReadiness, checkVoiceReadiness } from './lib/readiness';
  import { createSingleFlight } from './lib/singleFlight';
  import { createInterviewerQuestion } from './lib/interviewer-question';
  import type {
    AppSettings,
    AppUpdateState,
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

  let platformOs = $state<string>('windows');
  let macosPermissions = $state<MacosPermissionsStatus | null>(null);
  let settings = $state<AppSettings>(clonePlain(defaultSettings));
  let stealth = $state<StealthStatus>({
    captureExcluded: true,
    nonActivating: true,
    layeredStripped: false,
    summary: 'Initializing OS stealth...',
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
  let focusFollowupTick = $state(0);
  let panicWipeTick = $state(0);
  let githubStats = $state<GitHubRepoStats | null>(null);
  let liveTranscript = $state<TranscriptLine | null>(null);
  // What the interviewer said since the last answer; only the answer window sends it.
  const interviewerQuestion = createInterviewerQuestion();
  let fileDragActive = $state(false);
  let dropFeedback = $state<string | null>(null);
  let collapsePopoversTick = $state(0);
  let globalSettingsHotkeyRegistered = $state(false);
  let typerStatus = $state<TyperStatusPayload>({
    state: 'idle',
    typedChars: 0,
    totalChars: 0,
  });
  let updateState = $state<AppUpdateState | null>(null);
  let requestedSettingsTab = $state<{ tab: 'about'; tick: number } | null>(null);
  let dropFeedbackTimer: ReturnType<typeof setTimeout> | null = null;
  let bootLoaded = $state(false);
  let voiceRuntimeError = $state<string | null>(null);
  let lastVoiceConfigSig = '';

  const voiceReadiness = $derived(checkVoiceReadiness(settings, apiKeysConfigured, whisperModels));
  const aiReadiness = $derived(checkAiReadiness(settings, apiKeysConfigured));
  const voiceBlockedReason = $derived(
    bootLoaded ? (!voiceReadiness.ready ? voiceReadiness.message : voiceRuntimeError) : null
  );
  const aiBlockedReason = $derived(bootLoaded && !aiReadiness.ready ? aiReadiness.message : null);

  $effect(() => {
    const installed = whisperModels.find((m) => m.id === settings.whisperModel)?.installed ?? false;
    const sig = [
      settings.sttEngine,
      settings.whisperModel,
      settings.geminiLiveModel,
      settings.audioSourceMode,
      installed,
      Boolean(apiKeysConfigured.gemini),
      Boolean(apiKeysConfigured.groq),
      Boolean(apiKeysConfigured.deepgram),
      Boolean(apiKeysConfigured.azure_speech),
      Boolean(apiKeysConfigured.azure_region),
    ].join('|');
    if (sig !== lastVoiceConfigSig) {
      lastVoiceConfigSig = sig;
      voiceRuntimeError = null;
    }
  });

  $effect(() => {
    if (surface === 'pill') {
      void hud.setPillBanner(Boolean(dropFeedback)).catch(() => {});
    }
  });

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (!globalSettingsHotkeyRegistered && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key === ',') {
      e.preventDefault();
      void hud.toggleSettings();
      return;
    }
    if (e.defaultPrevented) return;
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
    }, 6000);
  }

  function dismissFeedback() {
    dropFeedback = null;
    voiceRuntimeError = null;
    if (dropFeedbackTimer) {
      clearTimeout(dropFeedbackTimer);
      dropFeedbackTimer = null;
    }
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

  function syncChatsFromBackend(
    incomingSessions: ChatSession[] | undefined,
    incomingActiveId?: string,
    jumpToLatestOnChange = false
  ) {
    if (!incomingSessions || incomingSessions.length === 0) return;
    const synced = mergeBackendChats(
      chatSessions,
      activeChatId,
      activeIndex,
      incomingSessions,
      incomingActiveId,
      { jumpToLatestOnChange }
    );
    chatSessions = synced.sessions;
    activeChatId = synced.activeChatId;
    activeIndex = synced.activeIndex;
  }

  function applyDelta(delta: StreamDelta) {
    const next = applyAnswerDelta(
      chatSessions,
      activeChatId,
      activeIndex,
      delta,
      settings.activeSkill,
      !bootLoaded
    );
    chatSessions = next.sessions;
    activeChatId = next.activeChatId;
    activeIndex = next.activeIndex;
    if (next.missedInit && delta.kind !== 'done') {
      // Recover missing Question prompt if WebView2 woke up after hud:answer-init already fired.
      void refreshLiveReadiness();
    }
  }

  async function toggleMicListening() {
    listening = !listening;
    try {
      if (listening) {
        await hud.startListening();
        voiceRuntimeError = null;
      } else {
        await hud.stopListening();
      }
    } catch (err) {
      listening = false;
      const msg = err instanceof Error ? err.message : String(err);
      voiceRuntimeError = msg;
      showDropFeedback(msg);
      void hud.logFrontendEvent('ERROR', surface, `Audio listen error: ${msg}`);
    }
  }

  async function handleSnapAction() {
    try {
      await hud.captureAndSolve(undefined, undefined, false);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showDropFeedback(msg);
    }
  }

  async function handleSnipAction() {
    try {
      await hud.openSnipper();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showDropFeedback(msg);
    }
  }

  async function handleAskAiPrompt(prompt: string, source: 'chat' | 'voice') {
    try {
      await hud.askAiPrompt(prompt, source);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showDropFeedback(msg);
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

  // One Auto-Watch capture and answer at a time; a tick that comes while one runs is skipped.
  const autoWatchTicks = createSingleFlight();

  $effect(() => {
    if (surface !== 'pill' || !settings.liveWatchEnabled) return;
    const ms = Math.max(1200, settings.liveWatchIntervalMs || 2500);
    const id = setInterval(() => {
      void autoWatchTicks
        .run(() => hud.captureAndSolve(undefined, undefined, true))
        .catch((err) => {
          const msg = err instanceof Error ? err.message : String(err);
          void hud.logFrontendEvent('ERROR', surface, `Auto-Watch error: ${msg}`);
        });
    }, ms);
    return () => clearInterval(id);
  });

  async function refreshLiveReadiness() {
    try {
      const boot = await hud.bootstrap();
      settings = boot.settings;
      stealth = boot.stealth;
      answerOpen = boot.visibility.answerOpen;
      apiKeysConfigured = boot.apiKeysConfigured;
      syncChatsFromBackend(boot.chats, boot.activeChatId);
      bootLoaded = true;
      if (surface === 'pill' || surface === 'answer' || surface === 'settings') {
        whisperModels = await hud.listWhisperModels();
      }
    } catch {
      // Ignore outside native Tauri context
    }
  }

  onMount(() => {
    const onWindowFocus = () => {
      void refreshLiveReadiness();
    };
    const onDocumentVisibility = () => {
      if (document.visibilityState === 'visible') {
        void refreshLiveReadiness();
      }
    };
    window.addEventListener('focus', onWindowFocus);
    document.addEventListener('visibilitychange', onDocumentVisibility);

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
        void refreshLiveReadiness();
      }),
      hud.onStealthChanged((next) => {
        stealth = next;
      }),
      hud.onKeysUpdated((keys) => {
        apiKeysConfigured = keys;
      }),
      hud.onListeningChanged((nextListening) => {
        listening = nextListening;
        interviewerQuestion.clear();
      }),
      hud.onAudioError((msg) => {
        // An error does not always end listening (a failed turn, or one of two sources lost),
        // so keep `listening`; the backend sends hud:listening-changed when capture really ends.
        voiceRuntimeError = msg;
        showDropFeedback(msg);
      }),
      hud.onWhisperModelsUpdated((models) => {
        whisperModels = models;
      }),
      hud.onFeatureError((msg) => {
        showDropFeedback(msg);
      }),
      hud.onVisibilityChanged((snap) => {
        answerOpen = snap.answerOpen;
        if (snap.hudVisible || snap.answerOpen || snap.settingsOpen) {
          void refreshLiveReadiness();
        }
      }),
      hud.onSnipperOpened(() => {
        snipperOpenTick += 1;
      }),
      hud.onHistoryCleared(() => {
        activeIndex = 0;
        interviewerQuestion.clear();
      }),
      hud.onChatsUpdated((payload) => {
        // A new chat, or a switch made elsewhere: the question belonged to the chat before.
        if (payload.activeSessionId !== activeChatId) interviewerQuestion.clear();
        syncChatsFromBackend(payload.sessions, payload.activeSessionId, true);
      }),
      hud.onFocusFollowup(() => {
        if (surface === 'answer') {
          answerOpen = true;
          void hud
            .setFocusUnlock('answer', true)
            .catch(() => {})
            .finally(() => {
              focusFollowupTick += 1;
            });
        }
      }),
      hud.onOnboardingReset(() => {
        onboardingResetTick += 1;
      }),
      hud.onUpdateState((nextUpdate) => {
        updateState = nextUpdate;
      }),
      hud.onSettingsTab((tab) => {
        if (tab === 'about') {
          requestedSettingsTab = { tab: 'about', tick: (requestedSettingsTab?.tick ?? 0) + 1 };
        }
      }),
      hud.onAnswerInit((init) => {
        const next = upsertAnswerInit(chatSessions, activeChatId, init);
        chatSessions = next.sessions;
        activeChatId = next.activeChatId;
        activeIndex = next.activeIndex;
        answerOpen = true;
      }),
      hud.onAnswerDelta((delta) => {
        applyDelta(delta);
      }),
      hud.onTranscriptLine((line) => {
        liveTranscript = line;
        if (surface === 'answer' && interviewerQuestion.add(line) && settings.autoAnswer) {
          void interviewerQuestion.autoAnswer(
            (question) => handleAskAiPrompt(question, 'voice'),
            () => settings.autoAnswer
          );
        }
      }),
      hud.onShortcutSnap(() => {
        if (surface === 'pill') {
          void handleSnapAction();
        }
      }),
      hud.onShortcutMic(() => {
        if (surface === 'pill') {
          void toggleMicListening();
        }
      }),
      hud.onPanicWipe(() => {
        liveTranscript = null;
        interviewerQuestion.clear();
        listening = false;
        answerOpen = false;
        activeIndex = 0;
        dropFeedback = null;
        voiceRuntimeError = null;
        panicWipeTick += 1;
      }),
      hud.onCollapsePopovers(() => {
        collapsePopoversTick += 1;
      }),
      hud.onTyperState((payload) => {
        if (payload.state === 'done' || payload.state === 'cancelled') {
          typerStatus = { state: 'idle', typedChars: 0, totalChars: 0, remainingSecs: null };
        } else if (payload.state === 'countdown') {
          typerStatus = {
            state: 'countdown',
            typedChars: 0,
            totalChars: payload.totalChars,
            remainingSecs: payload.remainingSecs ?? null,
          };
        } else if (payload.state === 'paused' && payload.typedChars === 0 && payload.totalChars === 0) {
          typerStatus = {
            ...typerStatus,
            state: 'paused',
            remainingSecs: null,
          };
        } else {
          typerStatus = {
            state: payload.state,
            typedChars: payload.typedChars,
            totalChars: payload.totalChars || typerStatus.totalChars,
            remainingSecs: payload.remainingSecs ?? null,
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

    void (async () => {
      // Subscribe to Tauri events before snapshotting state so early startup answers cannot slip past.
      await unlistenPromise.catch(() => []);
      try {
        const boot = await hud.bootstrap();
        platformOs = boot.os || 'windows';
        settings = boot.settings;
        stealth = boot.stealth;
        answerOpen = boot.visibility.answerOpen;
        apiKeysConfigured = boot.apiKeysConfigured;
        syncChatsFromBackend(boot.chats, boot.activeChatId);
        bootLoaded = true;
        globalSettingsHotkeyRegistered = await hud.isSettingsShortcutRegistered();
        if (platformOs === 'macos' && (surface === 'settings' || surface === 'onboarding')) {
          macosPermissions = await hud.checkMacosPermissions().catch(() => null);
        }
        if (surface === 'pill' || surface === 'answer' || surface === 'settings') {
          whisperModels = await hud.listWhisperModels();
        }
        if (surface === 'settings') {
          profile = await hud.getCandidateProfile();
          appLogs = await hud.getAppLogs();
        }
        if (surface === 'settings' || surface === 'onboarding') {
          void hud.getGitHubStats().then((stats) => {
            githubStats = stats;
          }).catch(() => {});
        }
        if (surface === 'pill' || surface === 'settings') {
          void hud.getUpdateState().then((st) => {
            updateState = st;
          }).catch(() => {});
        }
      } catch {
        // Pure browser preview fallback
      }
    })();

    return () => {
      window.removeEventListener('focus', onWindowFocus);
      document.removeEventListener('visibilitychange', onDocumentVisibility);
      window.removeEventListener('error', onWindowError);
      window.removeEventListener('unhandledrejection', onUnhandledRejection);
      void unlistenPromise.then((fns) => fns.forEach((u) => u()));
    };
  });

  function handleTyperError(source: string, err: unknown) {
    const msg = err instanceof Error ? err.message : String(err);
    if (msg === 'Auto-typing stopped' || msg === 'Tap-to-Type stopped') {
      return;
    }
    showDropFeedback(msg);
    void hud.logFrontendEvent('ERROR', source, msg);
  }

  async function saveSettings(next: AppSettings) {
    settings = next;
    try {
      // The backend restarts a running listener when a voice setting changes, for every window.
      stealth = await hud.updateSettings(next);
    } catch (err) {
      showDropFeedback(err instanceof Error ? err.message : String(err));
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
    {platformOs}
    {settings}
    {stealth}
    {listening}
    {answerOpen}
    {voiceBlockedReason}
    {aiBlockedReason}
    {fileDragActive}
    {dropFeedback}
    {collapsePopoversTick}
    {updateState}
    onSnap={() => void handleSnapAction()}
    onSnip={() => void handleSnipAction()}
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
    onOpenUpdateSettings={() => void hud.toggleSettings(true, 'about')}
    onHideAll={() => void hud.toggleVisibility()}
    onPopoverStateChange={(open) => void hud.setPillPopover(open)}
    onDismissFeedback={dismissFeedback}
  />
{:else if surface === 'answer'}
  <AnswerDeck
    {platformOs}
    {settings}
    sessions={chatSessions}
    activeSessionId={activeChatId}
    {entries}
    {activeIndex}
    {liveTranscript}
    {listening}
    {voiceBlockedReason}
    {aiBlockedReason}
    {fileDragActive}
    {dropFeedback}
    onDismissFeedback={dismissFeedback}
    onSelectSession={(sessionId) => {
      if (sessionId !== activeChatId) interviewerQuestion.clear();
      activeChatId = sessionId;
      const target = chatSessions.find((s) => s.id === sessionId);
      activeIndex = Math.max(0, (target?.entries.length ?? 1) - 1);
      void hud.selectChatSession(sessionId);
    }}
    onCreateSession={() => void hud.createChatSession()}
    onDeleteSession={(sessionId) => void hud.deleteChatSession(sessionId)}
    onChangeIndex={(idx) => (activeIndex = idx)}
    onSubmitFollowUp={(prompt) => void handleAskAiPrompt(prompt, 'chat')}
    onSolveTranscript={(text) =>
      void handleAskAiPrompt(
        (liveTranscript?.speaker === 'interviewer' && interviewerQuestion.take()) || text,
        'voice'
      )}
    onToggleMic={() => void toggleMicListening()}
    onOpenSettings={() => void hud.toggleSettings(true)}
    onOpenUrl={(url) => void hud.openExternalUrl(url)}
    onCopyText={handleCopy}
    onAutoTypeText={(code) =>
      void hud.autoTypeText(code).catch((err) => handleTyperError('typer', err))}
    onStartTapType={(code) =>
      void hud.startTapType(code).catch((err) => handleTyperError('tap-typer', err))}
    {typerStatus}
    {focusFollowupTick}
    {panicWipeTick}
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
    {platformOs}
    {macosPermissions}
    {settings}
    {stealth}
    {apiKeysConfigured}
    {whisperModels}
    {downloadProgress}
    {profile}
    {githubStats}
    {updateState}
    requestedTab={requestedSettingsTab}
    logs={appLogs}
    {fileDragActive}
    {dropFeedback}
    onRequestMacosPermission={(kind) =>
      void hud.requestMacosPermission(kind).then((p) => (macosPermissions = p)).catch(() => {})}
    onRefreshMacosPermissions={() =>
      void hud.checkMacosPermissions().then((p) => (macosPermissions = p)).catch(() => {})}
    onCheckForUpdate={() => void hud.checkForUpdate().then((st) => (updateState = st)).catch(() => {})}
    onInstallUpdate={() => void hud.installAppUpdate().then((st) => (updateState = st)).catch(() => {})}
    onCancelUpdate={() => void hud.cancelAppUpdate().then((st) => (updateState = st)).catch(() => {})}
    onListModels={(provider, key, baseUrl) => hud.listProviderModels(provider, key, baseUrl)}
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
    onTestRoute={(route, key) => hud.testAiRoute(route, key)}
    onSaveProfile={(nextProfile) => {
      profile = nextProfile;
      void hud.saveCandidateProfile(nextProfile);
    }}
    onResetDefaults={() =>
      void hud.resetSettingsToDefaults().then((boot) => {
        settings = boot.settings;
        stealth = boot.stealth;
        apiKeysConfigured = boot.apiKeysConfigured;
      })}
    onRestartOnboarding={() => void hud.restartOnboarding()}
    onClose={() => void hud.toggleSettings(false)}
    onQuit={() => void hud.quitApp()}
  />
{:else}
  <Onboarding
    {platformOs}
    {macosPermissions}
    {settings}
    {stealth}
    {apiKeysConfigured}
    {githubStats}
    resetTick={onboardingResetTick}
    onRequestMacosPermission={(kind) =>
      void hud.requestMacosPermission(kind).then((p) => (macosPermissions = p)).catch(() => {})}
    onRefreshMacosPermissions={() =>
      void hud.checkMacosPermissions().then((p) => (macosPermissions = p)).catch(() => {})}
    onSaveKey={(provider, key) =>
      void hud.setProviderApiKey(provider, key).then((keys) => (apiKeysConfigured = keys))}
    onVerifyKey={(provider, key) => hud.verifyProviderKey(provider, key)}
    onOpenUrl={(url) => void hud.openExternalUrl(url)}
    onFinish={(next) => void hud.completeOnboarding(next)}
  />
{/if}
