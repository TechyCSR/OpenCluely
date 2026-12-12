//! Human gesture timing for the auto-typer.
//!
//! A fixed delay, or uniform jitter around a fixed delay, separates synthetic
//! typing from a person in one sample. Human keystrokes have a log-normal
//! inter-key interval, a visible key dwell (30-110 ms), bursts that end in a
//! pause, longer gaps after a newline, and corrected mistakes. This module
//! produces that shape without external crates or a syscall per sample.

use std::time::Duration;

/// Small deterministic PRNG (xorshift64*). Seeded from the clock by default.
pub struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Self::new()
    }
}

impl Rng {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self::seeded(seed)
    }

    /// Fixed seed constructor for tests and replays.
    pub fn seeded(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform integer in `[lo, hi]`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            return lo;
        }
        lo + self.next_u64() % (hi - lo + 1)
    }

    /// Log-normal sample in milliseconds. Human timing clusters on a median
    /// with a long right tail, not on a uniform band.
    pub fn lognormal_ms(&mut self, median: f64, sigma: f64) -> u64 {
        let u1 = self.unit().max(1e-12);
        let u2 = self.unit();
        let z = (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos();
        (median * (sigma * z).exp()).round().max(1.0) as u64
    }
}

/// Timing for one character: how long the key stays down, and the wait before
/// the next key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub dwell: Duration,
    pub gap: Duration,
}

const SYMBOLS: &str = "(){}[]<>\"':;,.=+-*/!&|`~_%^$#@\\";

/// Plans dwell and inter-key gap for one character. `base_gap_ms` comes from
/// the user's WPM setting and acts as the median human speed.
pub fn plan_stroke(rng: &mut Rng, ch: char, base_gap_ms: u64) -> Stroke {
    let dwell = rng.lognormal_ms(62.0, 0.34).clamp(30, 135);
    let mut median = base_gap_ms.max(8) as f64;
    if SYMBOLS.contains(ch) {
        median *= 1.30;
    }
    if ch.is_ascii_uppercase() {
        median *= 1.12;
    }
    if ch == '\t' {
        median *= 0.80;
    }
    let ceiling = base_gap_ms.saturating_mul(4).max(320);
    let gap = rng.lognormal_ms(median, 0.44).clamp(35, ceiling);
    Stroke {
        dwell: Duration::from_millis(dwell),
        gap: Duration::from_millis(gap),
    }
}

/// Pause after Enter. The hand returns to the home row and the eye reads the
/// next line before typing starts again.
pub fn plan_newline_pause(rng: &mut Rng, base_gap_ms: u64) -> Duration {
    let base = base_gap_ms.max(8);
    let mut pause = rng.range(base.saturating_mul(2), base.saturating_mul(6) + 250);
    if rng.unit() < 0.16 {
        pause = pause.saturating_add(rng.range(1_200, 2_600));
    }
    Duration::from_millis(pause.clamp(120, 4_000))
}

/// True when the character should be mistyped and corrected. Only letters and
/// digits are candidates, so the correction always has a plausible neighbour.
pub fn should_typo(rng: &mut Rng, ch: char) -> bool {
    ch.is_ascii_alphanumeric() && rng.unit() < 0.008
}

/// A plausible wrong neighbour on a US QWERTY layout.
pub fn neighbour(ch: char) -> char {
    const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
    let lower = ch.to_ascii_lowercase();
    for row in ROWS {
        if let Some(pos) = row.find(lower) {
            let next = if pos + 1 < row.len() {
                pos + 1
            } else {
                pos.saturating_sub(1)
            };
            let mut out = row.as_bytes()[next] as char;
            if ch.is_ascii_uppercase() {
                out = out.to_ascii_uppercase();
            }
            return out;
        }
    }
    if let Some(digit) = ch.to_digit(10) {
        return char::from_digit((digit + 1) % 10, 10).unwrap_or(ch);
    }
    ch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_timing_stays_inside_human_bounds() {
        let mut rng = Rng::seeded(42);
        for _ in 0..10_000 {
            let stroke = plan_stroke(&mut rng, 'a', 136);
            let dwell = stroke.dwell.as_millis();
            let gap = stroke.gap.as_millis();
            assert!((30..=135).contains(&dwell), "dwell {dwell}");
            assert!((35..=544).contains(&gap), "gap {gap}");
        }
    }

    #[test]
    fn timing_varies_between_samples() {
        let mut rng = Rng::seeded(7);
        let first = plan_stroke(&mut rng, 'a', 136).gap;
        let mut different = false;
        for _ in 0..64 {
            if plan_stroke(&mut rng, 'a', 136).gap != first {
                different = true;
                break;
            }
        }
        assert!(different, "gap must not repeat deterministically");
    }

    #[test]
    fn lognormal_median_is_near_the_requested_median() {
        let mut rng = Rng::seeded(99);
        let mut samples: Vec<u64> = (0..20_000).map(|_| rng.lognormal_ms(100.0, 0.4)).collect();
        samples.sort_unstable();
        let median = samples[samples.len() / 2];
        assert!((85..=115).contains(&median), "median {median}");
    }

    #[test]
    fn newline_pause_respects_bounds_and_occasionally_reads_ahead() {
        let mut rng = Rng::seeded(3);
        let mut long_pauses = 0;
        for _ in 0..2_000 {
            let pause = plan_newline_pause(&mut rng, 100).as_millis();
            assert!((120..=4_000).contains(&pause), "pause {pause}");
            if pause > 1_400 {
                long_pauses += 1;
            }
        }
        assert!(long_pauses > 0, "read-ahead pauses must occur");
    }

    #[test]
    fn neighbours_are_adjacent_keys() {
        assert_eq!(neighbour('a'), 's');
        assert_eq!(neighbour('Q'), 'W');
        assert_eq!(neighbour('m'), 'n');
        assert_eq!(neighbour('7'), '8');
    }
}
