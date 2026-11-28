//! The song clock: smooth, drift-free song time taken from the audio playback position.
//!
//! The audio position only moves when the mixer runs (every ~10–20 ms) and the output adds latency,
//! so the raw value is steppy. Each frame we advance by the frame delta, then nudge toward the
//! raw audio time. A large error (seek, stall, audio restart) snaps straight to it. Being a
//! little *ahead* of the audio (a late mix) is blended out instead of snapping back, so time
//! never visibly jumps backwards from audio jitter.

/// Falling behind the audio by more than this (seconds) snaps forward instead of blending.
const SNAP_THRESHOLD: f64 = 0.06;
/// Running ahead of the audio by more than this snaps back.
const SNAP_BACK_THRESHOLD: f64 = 0.25;
/// Fraction of the remaining error corrected each frame.
const CORRECTION: f64 = 0.12;

/// Smoothed song time in seconds; `running` is false until the first audio sync.
#[derive(Debug, Clone, Default)]
pub struct SongClock {
    time: f64,
    running: bool,
}

impl SongClock {
    /// Start counting from `time` (negative = lead-in before the audio starts).
    pub fn reset(&mut self, time: f64) {
        self.time = time;
        self.running = false;
    }

    /// Current song time in seconds.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Advance without audio (lead-in, or while the audio hasn't produced a position yet).
    pub fn advance(&mut self, delta: f64) -> f64 {
        self.time += delta.max(0.0);
        self.time
    }

    /// Advance by `delta` and follow `audio_time`, the latency-compensated playback position:
    /// `playback_position + time_since_last_mix - output_latency`.
    pub fn sync(&mut self, audio_time: f64, delta: f64) -> f64 {
        let predicted = self.time + delta.max(0.0);
        // Positive: we are behind the audio.
        let err = audio_time - predicted;
        if !self.running || err > SNAP_THRESHOLD || err < -SNAP_BACK_THRESHOLD {
            self.time = audio_time;
            self.running = true;
        } else {
            // Never run backwards from small jitter.
            self.time = (predicted + err * CORRECTION).max(self.time);
        }
        self.time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_steppy_audio_smoothly() {
        let mut c = SongClock::default();
        c.reset(0.0);
        let dt = 1.0 / 90.0;
        let mix = 0.02; // audio position updates every 20 ms
        let mut prev = f64::NEG_INFINITY;
        for frame in 1..2000 {
            let real = frame as f64 * dt;
            // Steppy audio time with a small jitter.
            let jitter = if frame % 7 == 0 { 0.004 } else { -0.002 };
            let audio = (real / mix).floor() * mix + jitter;
            let t = c.sync(audio, dt);
            assert!(t >= prev, "clock went backwards at frame {frame}");
            if frame > 50 {
                assert!((t - real).abs() < 0.02, "drifted: {t} vs {real}");
            }
            prev = t;
        }
    }

    #[test]
    fn late_mix_does_not_jump_back() {
        let mut c = SongClock::default();
        c.sync(1.0, 0.0);
        let mut prev = c.time();
        // The audio position stalls for 80 ms, then catches up.
        for frame in 1..=200 {
            let real = 1.0 + frame as f64 * 0.011;
            let audio = if (10..18).contains(&frame) { 1.0 + 9.0 * 0.011 } else { real };
            let t = c.sync(audio, 0.011);
            assert!(t >= prev, "jumped back at frame {frame}");
            prev = t;
        }
        assert!((prev - (1.0 + 200.0 * 0.011)).abs() < 0.005);
    }

    #[test]
    fn snaps_on_seek() {
        let mut c = SongClock::default();
        c.sync(1.0, 0.0);
        c.sync(1.011, 0.011);
        assert!((c.sync(30.0, 0.011) - 30.0).abs() < 1e-9);
        // Seeking backwards also snaps.
        assert!((c.sync(5.0, 0.011) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn lead_in_then_audio() {
        let mut c = SongClock::default();
        c.reset(-2.0);
        for _ in 0..180 {
            c.advance(1.0 / 90.0);
        }
        assert!(c.time().abs() < 1e-9);
        assert!((c.sync(0.005, 0.011) - 0.005).abs() < 1e-9);
    }
}
