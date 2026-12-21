pub const TARGET_SAMPLE_RATE: usize = 16_000;

/// Downmixes planar or interleaved `f32` audio samples and linearly resamples to 16 kHz mono.
pub fn resample_mono_to_16khz(mono: Vec<f32>, src_sample_rate: usize) -> Vec<f32> {
    if mono.is_empty() || src_sample_rate == 0 {
        return Vec::new();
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

/// Converts interleaved `f32` samples from arbitrary channels/rates into 16 kHz mono `f32`.
pub fn normalize_f32_to_16khz_mono(
    samples: &[f32],
    channels: usize,
    src_sample_rate: usize,
) -> Vec<f32> {
    if channels == 0 || src_sample_rate == 0 || samples.is_empty() {
        return Vec::new();
    }
    let total_frames = samples.len() / channels;
    if total_frames == 0 {
        return Vec::new();
    }
    let mut mono = Vec::with_capacity(total_frames);
    for frame in samples.chunks_exact(channels) {
        let sum: f32 = frame.iter().copied().sum();
        mono.push((sum / channels as f32).clamp(-1.0, 1.0));
    }
    resample_mono_to_16khz(mono, src_sample_rate)
}

/// Converts interleaved Float32 or Int16/Int32 PCM bytes from arbitrary channels/rates into 16 kHz mono `f32`.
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

    resample_mono_to_16khz(mono, src_sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_pcm_downmixes_stereo_and_resamples_48k_to_16k() {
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

    #[test]
    fn normalize_pcm_converts_32bit_int_mono() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&(i32::MAX / 2).to_le_bytes());
        raw.extend_from_slice(&(i32::MIN / 2).to_le_bytes());
        let out = normalize_pcm_to_16khz_mono(&raw, 1, 32, false, 16_000);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 0.001);
        assert!((out[1] + 0.5).abs() < 0.001);
    }

    #[test]
    fn normalize_f32_handles_stereo_48k() {
        let samples = vec![0.25f32; 96];
        let out = normalize_f32_to_16khz_mono(&samples, 2, 48_000);
        assert_eq!(out.len(), 16);
        assert!(out.iter().all(|s| (*s - 0.25).abs() < 0.001));
    }
}
