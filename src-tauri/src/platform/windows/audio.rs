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

const TARGET_SAMPLE_RATE: usize = 16_000;

/// Converts interleaved Float32 or Int16 audio frames from arbitrary channels/rates into 16kHz mono f32.
pub fn normalize_pcm_to_16khz_mono(
    raw_bytes: &[u8],
    channels: usize,
    bits_per_sample: usize,
    is_float: bool,
    src_sample_rate: usize,
) -> Vec<f32> {
    if channels == 0 || src_sample_rate == 0 || raw_bytes.is_empty() {
        return Vec::new();
    }

    let bytes_per_sample = (bits_per_sample / 8).max(1);
    let frame_bytes = bytes_per_sample * channels;
    let total_frames = raw_bytes.len() / frame_bytes;
    if total_frames == 0 {
        return Vec::new();
    }

    let mut mono = Vec::with_capacity(total_frames);
    for frame in raw_bytes.chunks_exact(frame_bytes) {
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let start = ch * bytes_per_sample;
            let sample = match (is_float, bits_per_sample) {
                (true, 32) => f32::from_le_bytes([
                    frame[start],
                    frame[start + 1],
                    frame[start + 2],
                    frame[start + 3],
                ]),
                (false, 16) => {
                    let s = i16::from_le_bytes([frame[start], frame[start + 1]]);
                    f32::from(s) / 32768.0
                }
                (false, 32) => {
                    let s = i32::from_le_bytes([
                        frame[start],
                        frame[start + 1],
                        frame[start + 2],
                        frame[start + 3],
                    ]);
                    (s as f64 / 2_147_483_648.0) as f32
                }
                _ => 0.0,
            };
            sum += sample;
        }
        mono.push((sum / channels as f32).clamp(-1.0, 1.0));
    }

    if src_sample_rate == TARGET_SAMPLE_RATE {
        return mono;
    }

    let out_len =
        ((mono.len() as u64 * TARGET_SAMPLE_RATE as u64) / src_sample_rate as u64) as usize;
    if out_len == 0 {
        return Vec::new();
    }

    let ratio = (mono.len() as f64) / (out_len as f64);
    let mut resampled = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f64) * ratio;
        let idx0 = (pos.floor() as usize).min(mono.len() - 1);
        let idx1 = (idx0 + 1).min(mono.len() - 1);
        let frac = (pos - (idx0 as f64)) as f32;
        resampled.push(mono[idx0] * (1.0 - frac) + mono[idx1] * frac);
    }
    resampled
}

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
        let raw_fmt = mix_fmt.wave_fmt.Format;
        let is_float = raw_fmt.wBitsPerSample == 32;
        (
            raw_fmt.nChannels as usize,
            raw_fmt.wBitsPerSample as usize,
            is_float,
            raw_fmt.nSamplesPerSec as usize,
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
        if event_handle.wait_for_event(250).is_err() {
            continue;
        }
        loop {
            let next_frames = capture_client
                .get_next_packet_size()
                .ok()
                .flatten()
                .unwrap_or(0);
            if next_frames == 0 {
                break;
            }
            if capture_client
                .read_from_device_to_deque(&mut queue)
                .is_err()
            {
                break;
            }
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
    fn normalize_pcm_downmixes_stereo_and_resamples_48k_to_16k() {
        // 48 frames at 48kHz stereo f32 (0.5 left, 0.5 right) -> ~16 frames at 16kHz mono (0.5).
        let mut raw = Vec::new();
        for _ in 0..48 {
            raw.extend_from_slice(&0.5f32.to_le_bytes());
            raw.extend_from_slice(&0.5f32.to_le_bytes());
        }
        let out = normalize_pcm_to_16khz_mono(&raw, 2, 32, true, 48_000);
        assert_eq!(out.len(), 16);
        assert!(out.iter().all(|s| (*s - 0.5).abs() < 0.001));
    }

    #[test]
    fn normalize_pcm_converts_16bit_int_mono() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&16_384i16.to_le_bytes());
        raw.extend_from_slice(&(-16_384i16).to_le_bytes());
        let out = normalize_pcm_to_16khz_mono(&raw, 1, 16, false, 16_000);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 0.001);
        assert!((out[1] + 0.5).abs() < 0.001);
    }
}
