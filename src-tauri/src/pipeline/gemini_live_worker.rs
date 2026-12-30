//! Voice worker for the Gemini Live engine. It streams each enabled audio source to its own
//! Gemini Live session and turns the results into transcript lines for the HUD.

use super::{NEXT_TRANSCRIPT_TURN, TranscriptEventPayload, now_ms, speaker_label};
use crate::platform::traits::{AudioChunk, AudioSourceKind};
use crate::stt::deepgram_live::{self, DeepgramEvent, DeepgramInput, DeepgramLiveConfig};
use crate::stt::gemini_live::{self, GeminiLiveConfig, LiveEvent, LiveInput};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::warn;

/// Longest wait for the last live words after a stop request.
const LIVE_STOP_WAIT: Duration = Duration::from_secs(5);

/// Output of a streaming voice worker. The caller maps it to HUD events.
#[derive(Debug)]
pub enum VoiceUpdate {
    Line(TranscriptEventPayload),
    EagerQuestion(TranscriptEventPayload),
    TurnResumed(&'static str),
    Error(String),
    Stopped,
}

type LiveInputs<I> = Vec<(AudioSourceKind, mpsc::UnboundedSender<I>)>;

trait StreamInputMsg: Send + 'static {
    fn from_audio(samples: Vec<f32>) -> Self;
    fn finish_msg() -> Self;
}

impl StreamInputMsg for LiveInput {
    fn from_audio(samples: Vec<f32>) -> Self {
        Self::Audio(samples)
    }
    fn finish_msg() -> Self {
        Self::Finish
    }
}

impl StreamInputMsg for DeepgramInput {
    fn from_audio(samples: Vec<f32>) -> Self {
        Self::Audio(samples)
    }
    fn finish_msg() -> Self {
        Self::Finish
    }
}

/// Session tasks of one worker and the inputs that feed them. Dropping aborts tasks cleanly.
struct Sessions<I: StreamInputMsg> {
    tasks: Vec<JoinHandle<()>>,
    inputs: LiveInputs<I>,
}

impl<I: StreamInputMsg> Drop for Sessions<I> {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

enum StreamWorkerEvent {
    Caption(String),
    EagerQuestion(String),
    TurnResumed,
    Final(String),
    Fatal(String),
}

async fn run_multi_source_live_worker<I, F, E, S>(
    sources: Vec<AudioSourceKind>,
    mut rx: mpsc::UnboundedReceiver<AudioChunk>,
    mut err_rx: mpsc::UnboundedReceiver<(AudioSourceKind, String)>,
    mut stop_rx: tokio::sync::oneshot::Receiver<()>,
    spawn_stream: F,
    mut emit: E,
    stop_capture: S,
) where
    I: StreamInputMsg,
    F: Fn(
        AudioSourceKind,
        mpsc::UnboundedReceiver<I>,
        mpsc::UnboundedSender<(AudioSourceKind, StreamWorkerEvent)>,
    ) -> JoinHandle<()>,
    E: FnMut(VoiceUpdate) + Send + 'static,
    S: FnOnce() + Send + 'static,
{
    let (event_tx, mut event_rx) =
        mpsc::unbounded_channel::<(AudioSourceKind, StreamWorkerEvent)>();
    let mut sessions = Sessions {
        tasks: Vec::with_capacity(sources.len()),
        inputs: Vec::with_capacity(sources.len()),
    };
    for source in sources {
        let (input_tx, input_rx) = mpsc::unbounded_channel::<I>();
        sessions
            .tasks
            .push(spawn_stream(source, input_rx, event_tx.clone()));
        sessions.inputs.push((source, input_tx));
    }
    drop(event_tx);
    let inputs = &mut sessions.inputs;

    let mut open_sources = inputs.len();
    let mut errors_open = true;
    let mut fatal = None;
    loop {
        tokio::select! {
            chunk = rx.recv() => match chunk {
                Some(chunk) => send_live_audio(inputs, chunk),
                None => break,
            },
            failure = err_rx.recv(), if errors_open => match failure {
                Some((source, err)) => {
                    emit(VoiceUpdate::Error(format!("{}: {err}", source_error_label(source))));
                    finish_live_input(inputs, source);
                    open_sources = open_sources.saturating_sub(1);
                    if open_sources == 0 {
                        emit(VoiceUpdate::Stopped);
                        break;
                    }
                }
                None => errors_open = false,
            },
            event = event_rx.recv() => match event {
                Some((_, StreamWorkerEvent::Fatal(message))) => {
                    fatal = Some(message);
                    break;
                }
                Some((source, event)) => emit_stream_event(&mut emit, source, event),
                None => break,
            },
            _ = &mut stop_rx => {
                while let Ok(chunk) = rx.try_recv() {
                    send_live_audio(inputs, chunk);
                }
                break;
            }
        }
    }

    if let Some(message) = fatal {
        stop_capture();
        emit(VoiceUpdate::Error(message));
        emit(VoiceUpdate::Stopped);
    }

    for (_, input) in inputs.drain(..) {
        let _ = input.send(I::finish_msg());
    }
    let deadline = tokio::time::Instant::now() + LIVE_STOP_WAIT;
    while let Ok(Some((source, event))) = tokio::time::timeout_at(deadline, event_rx.recv()).await {
        match event {
            StreamWorkerEvent::Fatal(message) => {
                warn!(error = %message, "Live voice session failed while stopping");
            }
            event => emit_stream_event(&mut emit, source, event),
        }
    }
    drop(sessions);
}

/// Streams each enabled audio source to its own Gemini Live session.
pub async fn run_gemini_live_worker<E, S>(
    config: GeminiLiveConfig,
    sources: Vec<AudioSourceKind>,
    rx: mpsc::UnboundedReceiver<AudioChunk>,
    err_rx: mpsc::UnboundedReceiver<(AudioSourceKind, String)>,
    stop_rx: tokio::sync::oneshot::Receiver<()>,
    emit: E,
    stop_capture: S,
) where
    E: FnMut(VoiceUpdate) + Send + 'static,
    S: FnOnce() + Send + 'static,
{
    run_multi_source_live_worker(
        sources,
        rx,
        err_rx,
        stop_rx,
        move |source, input_rx, events| {
            let cfg = config.clone();
            tokio::spawn(gemini_live::run_stream(cfg, input_rx, move |ev| {
                let mapped = match ev {
                    LiveEvent::Caption(t) => StreamWorkerEvent::Caption(t),
                    LiveEvent::Final(t) => StreamWorkerEvent::Final(t),
                    LiveEvent::Fatal(m) => StreamWorkerEvent::Fatal(m),
                };
                let _ = events.send((source, mapped));
            }))
        },
        emit,
        stop_capture,
    )
    .await;
}

/// Streams each enabled audio source to its own Deepgram WebSocket (Flux v2 or Nova-3 v1) session.
pub async fn run_deepgram_live_worker<E, S>(
    config: DeepgramLiveConfig,
    sources: Vec<AudioSourceKind>,
    rx: mpsc::UnboundedReceiver<AudioChunk>,
    err_rx: mpsc::UnboundedReceiver<(AudioSourceKind, String)>,
    stop_rx: tokio::sync::oneshot::Receiver<()>,
    emit: E,
    stop_capture: S,
) where
    E: FnMut(VoiceUpdate) + Send + 'static,
    S: FnOnce() + Send + 'static,
{
    run_multi_source_live_worker(
        sources,
        rx,
        err_rx,
        stop_rx,
        move |source, input_rx, events| {
            let cfg = config.clone();
            tokio::spawn(deepgram_live::run_deepgram_stream(
                cfg,
                input_rx,
                move |ev| {
                    let mapped = match ev {
                        DeepgramEvent::Caption(t) => StreamWorkerEvent::Caption(t),
                        DeepgramEvent::EagerTurn(t) => StreamWorkerEvent::EagerQuestion(t),
                        DeepgramEvent::TurnResumed => StreamWorkerEvent::TurnResumed,
                        DeepgramEvent::Final(t) => StreamWorkerEvent::Final(t),
                        DeepgramEvent::Fatal(m) => StreamWorkerEvent::Fatal(m),
                    };
                    let _ = events.send((source, mapped));
                },
            ))
        },
        emit,
        stop_capture,
    )
    .await;
}

fn emit_stream_event<E: FnMut(VoiceUpdate)>(
    emit: &mut E,
    source: AudioSourceKind,
    event: StreamWorkerEvent,
) {
    let speaker = speaker_label(source);
    let (is_eager, id, text, is_final) = match event {
        StreamWorkerEvent::Caption(text) => {
            let next = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
            (false, format!("live-{speaker}-{next}"), text, false)
        }
        StreamWorkerEvent::EagerQuestion(text) => {
            let next = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
            (true, format!("live-{speaker}-{next}"), text, false)
        }
        StreamWorkerEvent::TurnResumed => {
            emit(VoiceUpdate::TurnResumed(speaker));
            return;
        }
        StreamWorkerEvent::Final(text) => {
            let seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
            (false, format!("turn-{seq}"), text, true)
        }
        StreamWorkerEvent::Fatal(_) => return,
    };
    if text.trim().is_empty() {
        return;
    }
    let payload = TranscriptEventPayload {
        id,
        speaker,
        text,
        is_final,
        timestamp: now_ms(),
    };
    if is_eager {
        emit(VoiceUpdate::EagerQuestion(payload));
    } else {
        emit(VoiceUpdate::Line(payload));
    }
}

fn send_live_audio<I: StreamInputMsg>(inputs: &LiveInputs<I>, chunk: AudioChunk) {
    if let Some((_, input)) = inputs.iter().find(|(source, _)| *source == chunk.source) {
        let _ = input.send(I::from_audio(chunk.samples));
    }
}

fn finish_live_input<I: StreamInputMsg>(inputs: &mut LiveInputs<I>, source: AudioSourceKind) {
    inputs.retain(|(input_source, input)| {
        if *input_source == source {
            let _ = input.send(I::finish_msg());
            false
        } else {
            true
        }
    });
}

fn source_error_label(source: AudioSourceKind) -> &'static str {
    match source {
        AudioSourceKind::Microphone => "Microphone audio disconnected/unavailable",
        AudioSourceKind::Loopback => "Speaker loopback audio unavailable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::gemini_live::testing::{
        MockStep, final_piece, interim, mock_server, setup_complete, test_config,
    };
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    fn loopback_chunk() -> AudioChunk {
        AudioChunk {
            source: AudioSourceKind::Loopback,
            sample_rate: 16_000,
            samples: vec![0.1; 1_600],
        }
    }

    type WorkerProbe = (
        tokio::task::JoinHandle<()>,
        mpsc::UnboundedSender<AudioChunk>,
        mpsc::UnboundedSender<(AudioSourceKind, String)>,
        tokio::sync::oneshot::Sender<()>,
        Arc<Mutex<Vec<VoiceUpdate>>>,
        Arc<AtomicBool>,
    );

    fn spawn_loopback_worker(endpoint: String) -> WorkerProbe {
        let (audio_tx, audio_rx) = mpsc::unbounded_channel();
        let (err_tx, err_rx) = mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let updates = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&updates);
        let capture_stopped = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&capture_stopped);
        let worker = tokio::spawn(run_gemini_live_worker(
            test_config(endpoint),
            vec![AudioSourceKind::Loopback],
            audio_rx,
            err_rx,
            stop_rx,
            move |update| sink.lock().unwrap().push(update),
            move || stop_flag.store(true, Ordering::SeqCst),
        ));
        (worker, audio_tx, err_tx, stop_tx, updates, capture_stopped)
    }

    #[tokio::test]
    async fn gemini_live_worker_forwards_speaker_captions_and_one_final_turn() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(1),
            interim("Explain a hash"),
            final_piece("Explain a hash map."),
            MockStep::ExpectStreamEnd,
            MockStep::WaitForClose,
        ])
        .await;
        let (worker, audio_tx, _err_tx, stop_tx, updates, capture_stopped) =
            spawn_loopback_worker(endpoint);
        for _ in 0..3 {
            audio_tx.send(loopback_chunk()).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
        stop_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), worker)
            .await
            .expect("worker must stop")
            .unwrap();
        assert_eq!(server.await.unwrap().stream_ends, 1);

        let updates = updates.lock().unwrap();
        let lines: Vec<&TranscriptEventPayload> = updates
            .iter()
            .filter_map(|update| match update {
                VoiceUpdate::Line(line) => Some(line),
                _ => None,
            })
            .collect();
        assert!(lines.iter().any(|line| !line.is_final
            && line.speaker == "interviewer"
            && line.text == "Explain a hash"));
        let finals: Vec<_> = lines.iter().filter(|line| line.is_final).collect();
        assert_eq!(finals.len(), 1);
        assert_eq!(finals[0].text, "Explain a hash map.");
        assert!(finals[0].id.starts_with("turn-"));
        assert!(
            !updates
                .iter()
                .any(|update| matches!(update, VoiceUpdate::Error(_) | VoiceUpdate::Stopped))
        );
        assert!(!capture_stopped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn gemini_live_worker_stops_the_capture_when_the_key_is_rejected() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            MockStep::Close(1007, "API key not valid. Please pass a valid API key."),
        ])
        .await;
        let (worker, audio_tx, _err_tx, _stop_tx, updates, capture_stopped) =
            spawn_loopback_worker(endpoint);
        audio_tx.send(loopback_chunk()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), worker)
            .await
            .expect("worker must stop by itself")
            .unwrap();
        assert_eq!(server.await.unwrap().connections, 1);

        let updates = updates.lock().unwrap();
        assert!(matches!(
            updates.as_slice(),
            [VoiceUpdate::Error(message), VoiceUpdate::Stopped]
                if message.contains("API key not valid")
                    && message.contains("Settings -> AI Models")
        ));
        assert!(capture_stopped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn gemini_live_worker_abort_sends_no_queued_audio() {
        let (endpoint, server) = mock_server(vec![
            MockStep::ExpectSetup,
            setup_complete(),
            MockStep::ExpectAudio(1),
            MockStep::WaitForClose,
        ])
        .await;
        let (worker, audio_tx, _err_tx, _stop_tx, _updates, _capture_stopped) =
            spawn_loopback_worker(endpoint);
        // A full 100 ms chunk goes out at once. Half a chunk waits in the session buffer.
        audio_tx.send(loopback_chunk()).unwrap();
        audio_tx
            .send(AudioChunk {
                samples: vec![0.1; 800],
                ..loopback_chunk()
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(600)).await;
        // A panic stop aborts the worker task.
        worker.abort();
        let report = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("the session must end")
            .unwrap();
        assert_eq!(report.audio_messages, 1);
        assert_eq!(report.stream_ends, 0);
        assert_eq!(report.client_closes, 0);
    }
}
