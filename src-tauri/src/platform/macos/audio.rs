pub use crate::platform::audio_common::{
    TARGET_SAMPLE_RATE, normalize_f32_to_16khz_mono, normalize_pcm_to_16khz_mono,
    resample_mono_to_16khz,
};
use crate::platform::macos::permissions::{
    has_screen_recording_access, microphone_authorization_status, request_microphone_access,
};
use crate::platform::traits::{AudioCapture, AudioChunk, AudioSourceKind};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use screencapturekit::cm::CMSampleBuffer;
use screencapturekit::shareable_content::SCShareableContent;
use screencapturekit::stream::SCStream;
use screencapturekit::stream::configuration::SCStreamConfiguration;
use screencapturekit::stream::content_filter::SCContentFilter;
use screencapturekit::stream::output_trait::SCStreamOutputTrait;
use screencapturekit::stream::output_type::SCStreamOutputType;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

const VIRTUAL_LOOPBACK_HINTS: &[&str] = &["blackhole", "loopback", "soundflower", "vb-cable"];
const SC_REQUESTED_RATE: usize = 48_000;

struct RunningWorkers {
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

/// Dual-channel CoreAudio (`cpal`) mic + ScreenCaptureKit (`SCStream`) system audio capture for macOS.
pub struct MacosAudioCapture {
    tx: UnboundedSender<AudioChunk>,
    err_tx: Option<UnboundedSender<(AudioSourceKind, String)>>,
    workers: Mutex<Option<RunningWorkers>>,
}

impl MacosAudioCapture {
    pub fn new(tx: UnboundedSender<AudioChunk>) -> Self {
        Self {
            tx,
            err_tx: None,
            workers: Mutex::new(None),
        }
    }

    pub fn with_error_channel(
        tx: UnboundedSender<AudioChunk>,
        err_tx: UnboundedSender<(AudioSourceKind, String)>,
    ) -> Self {
        Self {
            tx,
            err_tx: Some(err_tx),
            workers: Mutex::new(None),
        }
    }
}

fn spawn_cpal_input_worker(
    device: cpal::Device,
    source_kind: AudioSourceKind,
    stop: Arc<AtomicBool>,
    tx: UnboundedSender<AudioChunk>,
    err_tx: Option<UnboundedSender<(AudioSourceKind, String)>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let default_cfg = match device.default_input_config() {
            Ok(cfg) => cfg,
            Err(err) => {
                if let Some(etx) = err_tx {
                    let _ = etx.send((source_kind, format!("input config error: {err}")));
                }
                return;
            }
        };

        let sample_rate = default_cfg.sample_rate().0 as usize;
        let channels = default_cfg.channels() as usize;
        let sample_format = default_cfg.sample_format();
        let stream_cfg: StreamConfig = default_cfg.into();

        let err_tx_stream = err_tx.clone();
        let stop_stream = Arc::clone(&stop);
        let err_fn = move |err: cpal::StreamError| {
            warn!(?source_kind, error = %err, "cpal input stream error");
            if !stop_stream.load(Ordering::Acquire)
                && let Some(etx) = &err_tx_stream
            {
                let _ = etx.send((source_kind, format!("audio stream error: {err}")));
            }
        };

        let tx_data = tx.clone();
        let build_result = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &stream_cfg,
                move |data: &[f32], _| {
                    let normalized = normalize_f32_to_16khz_mono(data, channels, sample_rate);
                    if !normalized.is_empty() {
                        let _ = tx_data.send(AudioChunk {
                            source: source_kind,
                            sample_rate: TARGET_SAMPLE_RATE as u32,
                            samples: normalized,
                        });
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::F64 => device.build_input_stream(
                &stream_cfg,
                move |data: &[f64], _| {
                    let floats: Vec<f32> = data.iter().map(|&s| s as f32).collect();
                    let normalized = normalize_f32_to_16khz_mono(&floats, channels, sample_rate);
                    if !normalized.is_empty() {
                        let _ = tx_data.send(AudioChunk {
                            source: source_kind,
                            sample_rate: TARGET_SAMPLE_RATE as u32,
                            samples: normalized,
                        });
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                &stream_cfg,
                move |data: &[i16], _| {
                    let floats: Vec<f32> = data.iter().map(|&s| f32::from(s) / 32768.0).collect();
                    let normalized = normalize_f32_to_16khz_mono(&floats, channels, sample_rate);
                    if !normalized.is_empty() {
                        let _ = tx_data.send(AudioChunk {
                            source: source_kind,
                            sample_rate: TARGET_SAMPLE_RATE as u32,
                            samples: normalized,
                        });
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::I32 => device.build_input_stream(
                &stream_cfg,
                move |data: &[i32], _| {
                    let floats: Vec<f32> = data
                        .iter()
                        .map(|&s| (f64::from(s) / 2_147_483_648.0) as f32)
                        .collect();
                    let normalized = normalize_f32_to_16khz_mono(&floats, channels, sample_rate);
                    if !normalized.is_empty() {
                        let _ = tx_data.send(AudioChunk {
                            source: source_kind,
                            sample_rate: TARGET_SAMPLE_RATE as u32,
                            samples: normalized,
                        });
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                &stream_cfg,
                move |data: &[u16], _| {
                    let floats: Vec<f32> = data
                        .iter()
                        .map(|&s| (f32::from(s) - 32768.0) / 32768.0)
                        .collect();
                    let normalized = normalize_f32_to_16khz_mono(&floats, channels, sample_rate);
                    if !normalized.is_empty() {
                        let _ = tx_data.send(AudioChunk {
                            source: source_kind,
                            sample_rate: TARGET_SAMPLE_RATE as u32,
                            samples: normalized,
                        });
                    }
                },
                err_fn,
                None,
            ),
            other => {
                if let Some(etx) = err_tx {
                    let _ =
                        etx.send((source_kind, format!("unsupported sample format: {other:?}")));
                }
                return;
            }
        };

        let stream = match build_result {
            Ok(s) => s,
            Err(err) => {
                if let Some(etx) = err_tx {
                    let _ = etx.send((source_kind, format!("failed opening audio stream: {err}")));
                }
                return;
            }
        };

        if let Err(err) = stream.play() {
            if let Some(etx) = err_tx {
                let _ = etx.send((source_kind, format!("failed starting audio stream: {err}")));
            }
            return;
        }

        info!(
            ?source_kind,
            sample_rate, channels, "macOS cpal capture started"
        );
        while !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(60));
        }
        drop(stream);
    })
}

struct ScAudioHandler {
    tx: UnboundedSender<AudioChunk>,
}

impl SCStreamOutputTrait for ScAudioHandler {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, of_type: SCStreamOutputType) {
        if of_type != SCStreamOutputType::Audio {
            return;
        }
        let Ok(buffer_list) = sample.audio_buffer_list() else {
            return;
        };

        let mut channel_slices: Vec<(u32, &[u8])> = Vec::new();
        for buf in buffer_list.iter() {
            let bytes = buf.data();
            if !bytes.is_empty() {
                channel_slices.push((buf.number_channels, bytes));
            }
        }
        if channel_slices.is_empty() {
            return;
        }

        // We explicitly request 48kHz (Apple's native ScreenCaptureKit hardware rate) and resample
        // cleanly to 16kHz mono so macOS never delivers unexpected non-rescaled pitch.
        let samples = if channel_slices.len() == 1 {
            let (ch_count, bytes) = channel_slices[0];
            normalize_pcm_to_16khz_mono(
                bytes,
                usize::try_from(ch_count).unwrap_or(1).max(1),
                32,
                true,
                SC_REQUESTED_RATE,
            )
        } else {
            let ch_count = channel_slices.len();
            let frame_count = channel_slices
                .iter()
                .map(|(_, s)| s.len() / 4)
                .min()
                .unwrap_or(0);
            let mut mono = Vec::with_capacity(frame_count);
            for frame_idx in 0..frame_count {
                let off = frame_idx * 4;
                let mut sum = 0.0f32;
                for (_, slice) in &channel_slices {
                    sum += f32::from_le_bytes([
                        slice[off],
                        slice[off + 1],
                        slice[off + 2],
                        slice[off + 3],
                    ]);
                }
                mono.push((sum / ch_count as f32).clamp(-1.0, 1.0));
            }
            resample_mono_to_16khz(mono, SC_REQUESTED_RATE)
        };

        if !samples.is_empty() {
            let _ = self.tx.send(AudioChunk {
                source: AudioSourceKind::Loopback,
                sample_rate: TARGET_SAMPLE_RATE as u32,
                samples,
            });
        }
    }
}

fn find_virtual_loopback_device() -> Option<cpal::Device> {
    let host = cpal::default_host();
    let devices = host.input_devices().ok()?;
    for dev in devices {
        if let Ok(name) = dev.name() {
            let lower = name.to_ascii_lowercase();
            if VIRTUAL_LOOPBACK_HINTS
                .iter()
                .any(|hint| lower.contains(hint))
            {
                return Some(dev);
            }
        }
    }
    None
}

fn spawn_system_audio_worker(
    stop: Arc<AtomicBool>,
    tx: UnboundedSender<AudioChunk>,
    err_tx: Option<UnboundedSender<(AudioSourceKind, String)>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        if !has_screen_recording_access() {
            if let Some(virtual_dev) = find_virtual_loopback_device() {
                let handle = spawn_cpal_input_worker(
                    virtual_dev,
                    AudioSourceKind::Loopback,
                    stop,
                    tx,
                    err_tx,
                );
                let _ = handle.join();
                return;
            }
            if let Some(etx) = err_tx {
                let _ = etx.send((
                    AudioSourceKind::Loopback,
                    "Enable Screen & System Audio Recording permission (or BlackHole) to capture speaker audio on macOS."
                        .to_string(),
                ));
            }
            return;
        }

        let content = match SCShareableContent::get() {
            Ok(c) => c,
            Err(err) => {
                if let Some(etx) = err_tx {
                    let _ = etx.send((
                        AudioSourceKind::Loopback,
                        format!("SCShareableContent failed: {err:?}"),
                    ));
                }
                return;
            }
        };
        let displays = content.displays();
        let Some(display) = displays.first() else {
            if let Some(etx) = err_tx {
                let _ = etx.send((
                    AudioSourceKind::Loopback,
                    "No macOS displays found for system audio capture".to_string(),
                ));
            }
            return;
        };

        let filter = match SCContentFilter::create()
            .with_display(display)
            .with_excluding_windows(&[])
            .build()
        {
            Ok(f) => f,
            Err(err) => {
                if let Some(etx) = err_tx {
                    let _ = etx.send((
                        AudioSourceKind::Loopback,
                        format!("SCContentFilter build failed: {err:?}"),
                    ));
                }
                return;
            }
        };

        let mut config = SCStreamConfiguration::new();
        config.set_captures_audio(true);
        config.set_excludes_current_process_audio(true);
        config.set_sample_rate(SC_REQUESTED_RATE as i32);
        config.set_channel_count(1);
        config.set_width(2);
        config.set_height(2);

        let mut stream = match SCStream::new(&filter, &config) {
            Ok(s) => s,
            Err(err) => {
                if let Some(etx) = err_tx {
                    let _ = etx.send((
                        AudioSourceKind::Loopback,
                        format!("ScreenCaptureKit stream init failed: {err:?}"),
                    ));
                }
                return;
            }
        };
        if let Err(err) =
            stream.add_output_handler(ScAudioHandler { tx }, SCStreamOutputType::Audio)
        {
            if let Some(etx) = err_tx {
                let _ = etx.send((
                    AudioSourceKind::Loopback,
                    format!("ScreenCaptureKit output handler attach failed: {err:?}"),
                ));
            }
            return;
        }
        if let Err(err) = stream.start_capture() {
            if let Some(etx) = err_tx {
                let _ = etx.send((
                    AudioSourceKind::Loopback,
                    format!("ScreenCaptureKit audio start failed: {err:?}"),
                ));
            }
            return;
        }

        info!("macOS ScreenCaptureKit loopback audio started (48kHz -> 16kHz mono)");
        while !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(60));
        }
        let _ = stream.stop_capture();
    })
}

/// Handles microphone initialization failures: fails hard in mic-only mode, or emits a non-fatal
/// warning/notice when system loopback capture can continue alone (for example on headless Macs).
fn handle_mic_setup_failure(
    mic_err: String,
    enable_loopback: bool,
    err_tx: Option<&UnboundedSender<(AudioSourceKind, String)>>,
) -> Result<(), String> {
    if !enable_loopback {
        return Err(mic_err);
    }
    warn!(
        error = %mic_err,
        "macOS microphone unavailable; continuing with system audio capture only"
    );
    if let Some(etx) = err_tx {
        let _ = etx.send((AudioSourceKind::Microphone, mic_err));
    }
    Ok(())
}

impl AudioCapture for MacosAudioCapture {
    fn start(&self, enable_mic: bool, enable_loopback: bool) -> Result<(), String> {
        let _ = self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();

        if enable_mic {
            let mic_setup = (|| -> Result<cpal::Device, String> {
                let status = microphone_authorization_status();
                if status == "not_determined" && !request_microphone_access() {
                    return Err(
                        "macOS Microphone permission denied. Allow OpenCluely in System Settings > Privacy & Security > Microphone."
                            .to_string(),
                    );
                }
                if status == "denied" {
                    return Err(
                        "macOS Microphone permission denied. Enable OpenCluely in System Settings > Privacy & Security > Microphone."
                            .to_string(),
                    );
                }

                let host = cpal::default_host();
                host.default_input_device().ok_or_else(|| {
                    "No macOS microphone input device available; check System Settings > Sound & Privacy."
                        .to_string()
                })
            })();

            match mic_setup {
                Ok(device) => handles.push(spawn_cpal_input_worker(
                    device,
                    AudioSourceKind::Microphone,
                    Arc::clone(&stop),
                    self.tx.clone(),
                    self.err_tx.clone(),
                )),
                Err(mic_err) => {
                    handle_mic_setup_failure(mic_err, enable_loopback, self.err_tx.as_ref())?;
                }
            }
        }

        if enable_loopback {
            handles.push(spawn_system_audio_worker(
                Arc::clone(&stop),
                self.tx.clone(),
                self.err_tx.clone(),
            ));
        }

        if let Ok(mut guard) = self.workers.lock() {
            *guard = Some(RunningWorkers { stop, handles });
        }
        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        let taken = self
            .workers
            .lock()
            .map_err(|_| "macOS audio worker lock poisoned".to_string())?
            .take();
        if let Some(workers) = taken {
            workers.stop.store(true, Ordering::Release);
            for handle in workers.handles {
                let _ = handle.join();
            }
        }
        Ok(())
    }
}

impl Drop for MacosAudioCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn mic_failure_aborts_when_loopback_disabled() {
        let (err_tx, mut err_rx) = unbounded_channel();
        let res = handle_mic_setup_failure("no mic device".to_string(), false, Some(&err_tx));
        assert_eq!(res.unwrap_err(), "no mic device");
        assert!(err_rx.try_recv().is_err());
    }

    #[test]
    fn mic_failure_notifies_and_continues_when_loopback_enabled() {
        let (err_tx, mut err_rx) = unbounded_channel();
        let res = handle_mic_setup_failure("no mic device".to_string(), true, Some(&err_tx));
        assert!(res.is_ok());
        assert_eq!(
            err_rx.try_recv().expect("expected non-fatal mic error"),
            (AudioSourceKind::Microphone, "no mic device".to_string())
        );
    }

    #[test]
    fn start_noop_when_both_channels_disabled() {
        let (tx, _rx) = unbounded_channel();
        let capture = MacosAudioCapture::new(tx);
        assert!(capture.start(false, false).is_ok());
        assert!(capture.stop().is_ok());
    }
}
