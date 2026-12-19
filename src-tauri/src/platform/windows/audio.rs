pub use crate::platform::audio_common::{TARGET_SAMPLE_RATE, normalize_pcm_to_16khz_mono};
use crate::platform::traits::{AudioCapture, AudioChunk, AudioSourceKind};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};
use wasapi::{
    DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat, deinitialize, initialize_mta,
};

struct RunningWorkers {
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

/// Real Win32 WASAPI dual-channel capture (`You` microphone + `Interviewer` system loopback).
pub struct WindowsAudioCapture {
    tx: UnboundedSender<AudioChunk>,
    err_tx: Option<UnboundedSender<(AudioSourceKind, String)>>,
    workers: Mutex<Option<RunningWorkers>>,
}

impl WindowsAudioCapture {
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

    fn spawn_stream(
        source: AudioSourceKind,
        stop: Arc<AtomicBool>,
        tx: UnboundedSender<AudioChunk>,
        err_tx: Option<UnboundedSender<(AudioSourceKind, String)>>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            let _ = initialize_mta();
            if let Err(err) = run_wasapi_loop(source, &stop, &tx) {
                warn!(?source, error = %err, "WASAPI audio stream stopped");
                if let Some(ref etx) = err_tx {
                    let _ = etx.send((source, err));
                }
            }
            deinitialize();
        })
    }
}

fn wave_format_is_float(fmt: &WaveFormat) -> bool {
    matches!(fmt.get_subformat(), Ok(SampleType::Float))
}

fn run_wasapi_loop(
    source: AudioSourceKind,
    stop: &AtomicBool,
    tx: &UnboundedSender<AudioChunk>,
) -> Result<(), String> {
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let device_dir = match source {
        AudioSourceKind::Microphone => Direction::Capture,
        AudioSourceKind::Loopback => Direction::Render,
    };

    let device = enumerator
        .get_default_device(device_dir)
        .map_err(|e| format!("no default {device_dir} audio endpoint: {e}"))?;
    let mut audio_client = device.get_iaudioclient().map_err(|e| e.to_string())?;
    let (def_period, _min_period) = audio_client
        .get_device_period()
        .map_err(|e| e.to_string())?;

    let desired_16k = WaveFormat::new(32, 32, SampleType::Float, TARGET_SAMPLE_RATE, 1, None);
    let mix_fmt = audio_client.get_mixformat().map_err(|e| e.to_string())?;

    let (active_channels, active_bits, active_is_float, active_rate) = if audio_client
        .initialize_client(
            &desired_16k,
            Direction::Capture,
            StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: def_period.max(200_000),
            },
            None,
        )
        .is_ok()
    {
        (1usize, 32usize, true, TARGET_SAMPLE_RATE)
    } else {
        // Fallback to native endpoint format and linear resample in Rust.
        audio_client = device.get_iaudioclient().map_err(|e| e.to_string())?;
        audio_client
            .initialize_client(
                &mix_fmt,
                Direction::Capture,
                StreamMode::EventsShared {
                    autoconvert: false,
                    buffer_duration_hns: def_period.max(200_000),
                },
                None,
            )
            .map_err(|e| format!("WASAPI fallback init failed: {e}"))?;
        let is_float = wave_format_is_float(&mix_fmt);
        (
            mix_fmt.get_nchannels() as usize,
            mix_fmt.get_bitspersample() as usize,
            is_float,
            mix_fmt.get_samplespersec() as usize,
        )
    };

    let event_handle = audio_client
        .set_get_eventhandle()
        .map_err(|e| e.to_string())?;
    let capture_client = audio_client
        .get_audiocaptureclient()
        .map_err(|e| e.to_string())?;
    audio_client.start_stream().map_err(|e| e.to_string())?;
    info!(
        ?source,
        rate = active_rate,
        channels = active_channels,
        "WASAPI stream started"
    );

    let mut queue = VecDeque::<u8>::with_capacity(16_384);
    while !stop.load(Ordering::Acquire) {
        // A timeout is normal (loopback sends no events while nothing plays), but a lost device
        // also sends none, so check the stream after every wake-up, timeout or not.
        let _ = event_handle.wait_for_event(250);
        if let Err(err) = read_waiting_packets(
            || {
                capture_client
                    .get_next_packet_size()
                    .map(|frames| frames.unwrap_or(0))
                    .map_err(|e| e.to_string())
            },
            || {
                capture_client
                    .read_from_device_to_deque(&mut queue)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
        ) {
            let _ = audio_client.stop_stream();
            return Err(format!("audio device stopped ({err})"));
        }
        if !queue.is_empty() {
            let raw: Vec<u8> = queue.drain(..).collect();
            let samples = normalize_pcm_to_16khz_mono(
                &raw,
                active_channels,
                active_bits,
                active_is_float,
                active_rate,
            );
            if !samples.is_empty() {
                let _ = tx.send(AudioChunk {
                    source,
                    sample_rate: TARGET_SAMPLE_RATE as u32,
                    samples,
                });
            }
        }
    }

    let _ = audio_client.stop_stream();
    Ok(())
}

/// Reads every packet that waits in the capture buffer. Any capture error is fatal: Windows
/// returns one (AUDCLNT_E_DEVICE_INVALIDATED) when the device is unplugged, disabled or
/// changed, and the stream then delivers no more audio. Before, these errors read as "no
/// packets", so a lost device looked like silence and no error reached the UI.
fn read_waiting_packets(
    mut next_packet_frames: impl FnMut() -> Result<u32, String>,
    mut read_packet: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    while next_packet_frames()? > 0 {
        read_packet()?;
    }
    Ok(())
}

impl AudioCapture for WindowsAudioCapture {
    fn start(&self, enable_mic: bool, enable_loopback: bool) -> Result<(), String> {
        self.stop()?;
        if !enable_mic && !enable_loopback {
            return Ok(());
        }

        let stop = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();
        if enable_mic {
            handles.push(Self::spawn_stream(
                AudioSourceKind::Microphone,
                Arc::clone(&stop),
                self.tx.clone(),
                self.err_tx.clone(),
            ));
        }
        if enable_loopback {
            handles.push(Self::spawn_stream(
                AudioSourceKind::Loopback,
                Arc::clone(&stop),
                self.tx.clone(),
                self.err_tx.clone(),
            ));
        }

        let mut guard = self
            .workers
            .lock()
            .map_err(|_| "audio workers lock poisoned".to_string())?;
        *guard = Some(RunningWorkers { stop, handles });
        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        let taken = self
            .workers
            .lock()
            .map_err(|_| "audio workers lock poisoned".to_string())?
            .take();
        if let Some(workers) = taken {
            workers.stop.store(true, Ordering::SeqCst);
            for handle in workers.handles {
                let _ = handle.join();
            }
        }
        Ok(())
    }
}

impl Drop for WindowsAudioCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_device_ends_the_stream_with_an_error() {
        let invalidated = "AUDCLNT_E_DEVICE_INVALIDATED (0x88890004)".to_string();

        // Packet size fails after the device is unplugged.
        let err = read_waiting_packets(|| Err(invalidated.clone()), || Ok(()))
            .expect_err("a packet size error must stop the stream");
        assert!(err.contains("DEVICE_INVALIDATED"));

        // A read that fails part way also stops it.
        let mut waiting = vec![0u32, 160, 160];
        let mut reads = 0;
        let err = read_waiting_packets(
            || Ok(waiting.pop().unwrap_or(0)),
            || {
                reads += 1;
                if reads == 2 {
                    Err(invalidated.clone())
                } else {
                    Ok(())
                }
            },
        )
        .expect_err("a read error must stop the stream");
        assert!(err.contains("DEVICE_INVALIDATED"));
    }

    #[test]
    fn waiting_packets_are_all_read() {
        let mut waiting = vec![0u32, 160, 160, 160];
        let mut reads = 0;
        read_waiting_packets(
            || Ok(waiting.pop().unwrap_or(0)),
            || {
                reads += 1;
                Ok(())
            },
        )
        .expect("healthy stream");
        assert_eq!(reads, 3);
    }

    #[test]
    fn fallback_format_distinguishes_32bit_float_from_32bit_int_pcm() {
        let float_32 = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
        let int_32 = WaveFormat::new(32, 32, SampleType::Int, 48_000, 2, None);
        let int_24_in_32 = WaveFormat::new(32, 24, SampleType::Int, 48_000, 2, None);
        let int_16 = WaveFormat::new(16, 16, SampleType::Int, 48_000, 2, None);

        assert!(wave_format_is_float(&float_32));
        assert!(!wave_format_is_float(&int_32));
        assert!(!wave_format_is_float(&int_24_in_32));
        assert!(!wave_format_is_float(&int_16));
    }
}
