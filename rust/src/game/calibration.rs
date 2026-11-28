//! Audio latency calibration (M6): the player taps along to a metronome, and the typical
//! distance of the taps from the clicks is the extra latency to correct for.
//!
//! Tap times are on the latency-compensated audio clock (what the driver reports), so the
//! result is only what the driver doesn't know about: Bluetooth headphones, a TV, and the
//! player's own reaction.

/// Taps kept (the oldest drop out, so the estimate follows the player as they settle in).
const KEEP: usize = 16;
/// Taps needed before there's a result.
pub const MIN_TAPS: usize = 6;

/// Rolling window of tap offsets against a fixed-period metronome.
#[derive(Debug, Clone)]
pub struct Calibration {
    /// Seconds between clicks.
    period: f64,
    offsets: Vec<f64>,
}

impl Calibration {
    /// Empty calibration for clicks every `period` seconds.
    pub fn new(period: f64) -> Self {
        Self { period, offsets: Vec::with_capacity(KEEP) }
    }

    /// A tap at `clock` seconds on the metronome's clock (clicks at whole multiples of the period).
    /// Returns how far it was from the nearest click (s, positive = late).
    pub fn tap(&mut self, clock: f64) -> f64 {
        let p = self.period;
        // Wrap into -p/2..p/2 around the nearest click.
        let off = (clock + p * 0.5).rem_euclid(p) - p * 0.5;
        if self.offsets.len() == KEEP {
            self.offsets.remove(0);
        }
        self.offsets.push(off);
        off
    }

    /// Taps currently kept.
    pub fn taps(&self) -> usize {
        self.offsets.len()
    }

    /// Median offset in milliseconds, once there are enough taps.
    pub fn result_ms(&self) -> Option<f32> {
        if self.offsets.len() < MIN_TAPS {
            return None;
        }
        let mut v = self.offsets.clone();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let median = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) * 0.5 };
        Some((median * 1000.0) as f32)
    }

    /// Spread of the taps (ms, half the middle 50%), to tell the player how steady they were.
    pub fn spread_ms(&self) -> Option<f32> {
        if self.offsets.len() < MIN_TAPS {
            return None;
        }
        let mut v = self.offsets.clone();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        // Interquartile range / 2, in ms (s * 1000 / 2).
        let iqr = v[n * 3 / 4] - v[n / 4];
        Some((iqr * 500.0) as f32)
    }

    /// Forget all taps.
    pub fn clear(&mut self) {
        self.offsets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_wrap_to_the_nearest_click() {
        let mut c = Calibration::new(0.5);
        assert!((c.tap(10.04) - 0.04).abs() < 1e-9);
        assert!((c.tap(9.98) + 0.02).abs() < 1e-9);
        assert!((c.tap(0.26) + 0.24).abs() < 1e-9);
    }

    #[test]
    fn median_ignores_a_stray_tap() {
        let mut c = Calibration::new(0.5);
        for k in 0..5 {
            c.tap(k as f64 * 0.5 + 0.06);
        }
        assert_eq!(c.result_ms(), None);
        c.tap(20.0 + 0.2); // one way off
        c.tap(21.0 + 0.05);
        let ms = c.result_ms().unwrap();
        assert!((ms - 60.0).abs() < 0.5, "{ms}");
        assert!(c.spread_ms().unwrap() < 10.0);
    }

    #[test]
    fn keeps_the_latest_taps() {
        let mut c = Calibration::new(0.5);
        for k in 0..40 {
            c.tap(k as f64 * 0.5 + if k < 20 { 0.1 } else { 0.03 });
        }
        assert_eq!(c.taps(), KEEP);
        assert!((c.result_ms().unwrap() - 30.0).abs() < 0.5);
    }
}
