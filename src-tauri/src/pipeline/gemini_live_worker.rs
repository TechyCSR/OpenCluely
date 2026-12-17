//! Voice worker for the Gemini Live engine. It streams each enabled audio source to its own
//! Gemini Live session and turns the results into transcript lines for the HUD.

use super::{NEXT_TRANSCRIPT_TURN, TranscriptEventPayload, now_ms, speaker_label};
use crate::platform::traits::{AudioChunk, AudioSourceKind};
use crate::stt::gemini_live::{self, GeminiLiveConfig, LiveEvent, LiveInput};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::warn;

/// Longest wait for the last Gemini Live words after a stop request.
const GEMINI_LIVE_STOP_WAIT: Duration = Duration::from_secs(5);

/// Output of the Gemini Live voice worker. The caller maps it to HUD events.
#[derive(Debug)]
pub enum VoiceUpdate {
    Line(TranscriptEventPayload),
    Error(String),
    Stopped,
}

type LiveInputs = Vec<(AudioSourceKind, mpsc::UnboundedSender<LiveInput>)>;

/// Session tasks of one worker and the inputs that feed them. A panic stop aborts the worker,
/// and then the sessions must stop at once. Dropping this aborts the tasks before it closes the
/// inputs, because a session whose input closes sends its queued audio.
struct Sessions {
    tasks: Vec<JoinHandle<()>>,
    inputs: LiveInputs,
}

impl Drop for Sessions {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Streams each enabled audio source to its own Gemini Live session, so the speaker label stays
/// correct, and forwards captions and finished turns. A fatal session error (bad key, unknown
/// model, quota) stops the capture at once, so the microphone does not stay open.
pub async fn run_gemini_live_worker<E, S>(
    config: GeminiLiveConfig,
    sources: Vec<AudioSourceKind>,
    mut rx: mpsc::UnboundedReceiver<AudioChunk>,
    mut err_rx: mpsc::UnboundedReceiver<(AudioSourceKind, String)>,
    mut stop_rx: tokio::sync::oneshot::Receiver<()>,
    mut emit: E,
    stop_capture: S,
) where
    E: FnMut(VoiceUpdate) + Send + 'static,
    S: FnOnce() + Send + 'static,
{
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<(AudioSourceKind, LiveEvent)>();
    let mut sessions = Sessions {
        tasks: Vec::with_capacity(sources.len()),
        inputs: Vec::with_capacity(sources.len()),
    };
    for source in sources {
        let (input_tx, input_rx) = mpsc::unbounded_channel::<LiveInput>();
        let events = event_tx.clone();
        sessions.tasks.push(tokio::spawn(gemini_live::run_stream(
            config.clone(),
            input_rx,
            move |event| {
                let _ = events.send((source, event));
            },
        )));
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
                Some((_, LiveEvent::Fatal(message))) => {
                    fatal = Some(message);
                    break;
                }
                Some((source, event)) => emit_live_line(&mut emit, source, event),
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

    // Ask each session for its last words, then forward them until the sessions end.
    for (_, input) in inputs.drain(..) {
        let _ = input.send(LiveInput::Finish);
    }
    let deadline = tokio::time::Instant::now() + GEMINI_LIVE_STOP_WAIT;
    while let Ok(Some((source, event))) = tokio::time::timeout_at(deadline, event_rx.recv()).await {
        match event {
            LiveEvent::Fatal(message) => {
                warn!(error = %message, "Gemini Live session failed while stopping");
            }
            event => emit_live_line(&mut emit, source, event),
        }
    }
    // A session that is still open after the wait stops here.
    drop(sessions);
}

fn emit_live_line<E: FnMut(VoiceUpdate)>(emit: &mut E, source: AudioSourceKind, event: LiveEvent) {
    let (id, text, is_final) = match event {
        LiveEvent::Caption(text) => {
            let next = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
            (
                format!("live-{}-{next}", speaker_label(source)),
                text,
                false,
            )
        }
        LiveEvent::Final(text) => {
            let seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
            (format!("turn-{seq}"), text, true)
        }
        LiveEvent::Fatal(_) => return,
    };
    if text.trim().is_empty() {
        return;
    }
    emit(VoiceUpdate::Line(TranscriptEventPayload {
        id,
        speaker: speaker_label(source),
        text,
        is_final,
        timestamp: now_ms(),
    }));
}

fn send_live_audio(inputs: &LiveInputs, chunk: AudioChunk) {
    if let Some((_, input)) = inputs.iter().find(|(source, _)| *source == chunk.source) {
        let _ = input.send(LiveInput::Audio(chunk.samples));
    }
}

fn finish_live_input(inputs: &mut LiveInputs, source: AudioSourceKind) {
    inputs.retain(|(input_source, input)| {
        if *input_source == source {
            let _ = input.send(LiveInput::Finish);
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
