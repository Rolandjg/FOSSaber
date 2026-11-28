//! Rolling history of a saber blade's base and tip positions.
//!
//! Feeds the trail now and swing/cut-plane estimation later (M3/M4).
//! Fixed capacity: no allocation after construction.

use std::collections::VecDeque;

use godot::builtin::Vector3;

/// Blade endpoints at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BladeSample {
    pub base: Vector3,
    pub tip: Vector3,
    /// Seconds, monotonic.
    pub time: f64,
}

/// Ring buffer of the most recent [`BladeSample`]s, oldest first.
pub struct BladeHistory {
    samples: VecDeque<BladeSample>,
    capacity: usize,
}

impl BladeHistory {
    /// Empty history holding up to `capacity` (>= 2) samples.
    pub fn new(capacity: usize) -> Self {
        assert!(capacity >= 2);
        Self { samples: VecDeque::with_capacity(capacity), capacity }
    }

    /// Appends a sample, dropping the oldest when full.
    pub fn push(&mut self, s: BladeSample) {
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(s);
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn latest(&self) -> Option<&BladeSample> {
        self.samples.back()
    }

    /// The sample before the latest one.
    pub fn previous(&self) -> Option<&BladeSample> {
        let i = self.samples.len().checked_sub(2)?;
        Some(&self.samples[i])
    }

    /// The newest sample at least `window` seconds older than the latest one (or the oldest).
    pub fn sample_before(&self, window: f64) -> Option<&BladeSample> {
        let newest = self.latest()?;
        let old_enough = self.samples.iter().rev().skip(1).find(|s| newest.time - s.time >= window);
        old_enough.or_else(|| self.samples.front())
    }

    /// Oldest → newest.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &BladeSample> + ExactSizeIterator {
        self.samples.iter()
    }

    /// Tip velocity (m/s) averaged over roughly the last `window` seconds.
    pub fn tip_velocity(&self, window: f64) -> Vector3 {
        let Some(newest) = self.latest() else { return Vector3::ZERO };
        // Never None: there is at least the newest sample.
        let oldest = self.sample_before(window).unwrap();
        let dt = (newest.time - oldest.time) as f32;
        if dt <= 1e-6 { Vector3::ZERO } else { (newest.tip - oldest.tip) / dt }
    }

    /// Builds a smoothed ribbon for the trail into `out` as `(inner, outer, age_fraction)`
    /// tuples, oldest first. `inner_frac` picks where along the blade the ribbon starts
    /// (0 = base, 1 = tip). Samples older than `max_age` seconds are dropped, and each
    /// gap is subdivided `subdiv` times with Catmull–Rom so fast swings stay smooth.
    pub fn trail_ribbon(
        &self,
        now: f64,
        max_age: f64,
        inner_frac: f32,
        subdiv: usize,
        out: &mut Vec<(Vector3, Vector3, f32)>,
    ) {
        out.clear();
        let start = self.samples.iter().position(|s| now - s.time <= max_age);
        let Some(start) = start else { return };
        let n = self.samples.len() - start;
        if n < 2 {
            return;
        }
        // Sample `i` of the kept range (indices clamped, so the ends repeat for Catmull-Rom),
        // as (ribbon inner point, tip, time).
        let get = |i: isize| {
            let i = i.clamp(0, n as isize - 1) as usize;
            let s = &self.samples[start + i];
            (s.base.lerp(s.tip, inner_frac), s.tip, s.time)
        };
        // 0 = now, 1 = `max_age` old.
        let age = |t: f64| ((now - t) / max_age).clamp(0.0, 1.0) as f32;
        let steps = subdiv + 1;
        for i in 0..(n as isize - 1) {
            let (a0, b0, _) = get(i - 1);
            let (a1, b1, t1) = get(i);
            let (a2, b2, t2) = get(i + 1);
            let (a3, b3, _) = get(i + 2);
            for k in 0..steps {
                let u = k as f32 / steps as f32;
                let t = t1 + (t2 - t1) * u as f64;
                let inner = catmull_rom(a0, a1, a2, a3, u);
                let outer = catmull_rom(b0, b1, b2, b3, u);
                out.push((inner, outer, age(t)));
            }
        }
        // The loop stops short of the last sample; add it.
        let (a, b, t) = get(n as isize - 1);
        out.push((a, b, age(t)));
    }
}

/// Uniform Catmull–Rom between `p1` and `p2`.
pub fn catmull_rom(p0: Vector3, p1: Vector3, p2: Vector3, p3: Vector3, t: f32) -> Vector3 {
    let t2 = t * t;
    let t3 = t2 * t;
    let c0 = p1 * 2.0;
    let c1 = (p2 - p0) * t;
    let c2 = (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2;
    let c3 = (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3;
    (c0 + c1 + c2 + c3) * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vertical blade at x, base y=0, tip y=1.
    fn sample(x: f32, time: f64) -> BladeSample {
        BladeSample { base: Vector3::new(x, 0.0, 0.0), tip: Vector3::new(x, 1.0, 0.0), time }
    }

    #[test]
    fn ring_buffer_drops_oldest() {
        let mut h = BladeHistory::new(3);
        for i in 0..5 {
            h.push(sample(i as f32, i as f64));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.iter().next().unwrap().time, 2.0);
        assert_eq!(h.latest().unwrap().time, 4.0);
        assert_eq!(h.previous().unwrap().time, 3.0);
    }

    #[test]
    fn tip_velocity_constant_motion() {
        let mut h = BladeHistory::new(20);
        for i in 0..10 {
            h.push(sample(i as f32 * 0.1, i as f64 * 0.01)); // 10 m/s along x
        }
        let v = h.tip_velocity(0.03);
        assert!((v.x - 10.0).abs() < 1e-3, "{v:?}");
        assert!(v.y.abs() < 1e-6);
    }

    #[test]
    fn tip_velocity_needs_two_samples() {
        let mut h = BladeHistory::new(4);
        assert_eq!(h.tip_velocity(0.05), Vector3::ZERO);
        h.push(sample(1.0, 0.0));
        assert_eq!(h.tip_velocity(0.05), Vector3::ZERO);
    }

    #[test]
    fn catmull_rom_hits_endpoints() {
        let p = [Vector3::new(0., 0., 0.), Vector3::new(1., 2., 0.), Vector3::new(3., 1., 0.), Vector3::new(4., 4., 0.)];
        assert!((catmull_rom(p[0], p[1], p[2], p[3], 0.0) - p[1]).length() < 1e-5);
        assert!((catmull_rom(p[0], p[1], p[2], p[3], 1.0) - p[2]).length() < 1e-5);
    }

    #[test]
    fn ribbon_respects_age_and_subdivision() {
        let mut h = BladeHistory::new(20);
        for i in 0..10 {
            h.push(sample(i as f32, i as f64 * 0.01));
        }
        let mut out = Vec::new();
        // now = 0.09, max_age 0.035 → samples at 0.06, 0.07, 0.08, 0.09 (4 samples).
        h.trail_ribbon(0.09, 0.035, 0.0, 2, &mut out);
        assert_eq!(out.len(), 3 * 3 + 1);
        let (first, last) = (out.first().unwrap(), out.last().unwrap());
        assert!((first.1.x - 6.0).abs() < 1e-5);
        assert!((last.1.x - 9.0).abs() < 1e-5);
        assert_eq!(last.2, 0.0);
        assert!(first.2 > 0.8);
        // inner_frac 0 → inner edge is the base (y = 0), outer is the tip (y = 1).
        assert!(out.iter().all(|(a, b, _)| a.y.abs() < 1e-5 && (b.y - 1.0).abs() < 1e-5));
    }

    #[test]
    fn ribbon_empty_when_stale() {
        let mut h = BladeHistory::new(4);
        h.push(sample(0.0, 0.0));
        h.push(sample(1.0, 0.01));
        let mut out = vec![(Vector3::ZERO, Vector3::ZERO, 0.0)];
        h.trail_ribbon(5.0, 0.1, 0.2, 2, &mut out);
        assert!(out.is_empty());
    }
}
