//! Note jump timing: how long a note is in the air and how far it travels.
//!
//! Uses the community "half-jump duration" (HJD) formula: start at 4 beats, halve while the
//! half-jump distance would exceed ~18 m, add the mapper's offset, floor at 0.25 beats.
//! Notes appear one half jump before their hit time and land on the grid at the hit time.
//!
//! v4.1 maps can change the speed during the song ([`NjsEvent`]). Each object then flies at
//! the speed due on its own beat ([`NoteJumps`]): slower than the difficulty's NJS keeps the
//! jump *distance* (so the notes take longer to arrive), faster keeps the reaction *time*.

use crate::maps::model::{Difficulty, NjsEvent};

/// Half-jump duration before halving, in beats.
const START_HALF_JUMP_BEATS: f64 = 4.0;
/// Metres; just under 18 so exactly-18 m jumps don't get halved by float error.
const MAX_HALF_JUMP_DISTANCE: f64 = 17.999;
/// Floor after applying the mapper's offset, in beats.
const MIN_HALF_JUMP_BEATS: f64 = 0.25;

/// Derived jump timing for one difficulty.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JumpParams {
    /// Note jump speed, m/s.
    pub njs: f64,
    /// Half-jump duration in beats.
    pub half_jump_beats: f64,
    /// Seconds from appearing to being hit.
    pub half_jump_seconds: f64,
    /// Metres from where a note appears to the hit plane.
    pub half_jump_distance: f64,
}

/// NJS used when the map leaves it at 0.
pub fn default_njs(d: Difficulty) -> f64 {
    match d {
        Difficulty::Easy | Difficulty::Normal | Difficulty::Hard => 10.0,
        Difficulty::Expert => 12.0,
        Difficulty::ExpertPlus => 16.0,
    }
}

impl JumpParams {
    /// Compute HJD from base BPM, NJS and the mapper's offset (beats); bad inputs fall back to defaults.
    /// `bpm` is the song's base BPM from Info.dat (tempo changes don't change the jump).
    pub fn new(bpm: f64, njs: f64, offset: f64, difficulty: Difficulty) -> Self {
        let njs = if njs.is_finite() && njs > 0.01 { njs } else { default_njs(difficulty) };
        let bpm = if bpm.is_finite() && bpm > 0.0 { bpm } else { 120.0 };
        let offset = if offset.is_finite() { offset } else { 0.0 };
        let beat_secs = 60.0 / bpm;
        let mut hjd = START_HALF_JUMP_BEATS;
        while njs * beat_secs * hjd > MAX_HALF_JUMP_DISTANCE {
            hjd /= 2.0;
        }
        hjd = (hjd + offset).max(MIN_HALF_JUMP_BEATS);
        let half_jump_seconds = beat_secs * hjd;
        Self { njs, half_jump_beats: hjd, half_jump_seconds, half_jump_distance: njs * half_jump_seconds }
    }
}

/// No object flies slower than this (m/s), whatever the events say.
const MIN_NJS: f64 = 1.0;

/// The speed changes of a map as a function of beat: the NJS offset each event eases to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NjsCurve {
    /// (beat, value it arrives at, easing id), sorted by beat; `extend` events already resolved
    /// to the previous value.
    points: Vec<(f64, f64, i32)>,
}

impl NjsCurve {
    /// From the map's events (sorted by beat).
    pub fn new(events: &[NjsEvent]) -> Self {
        let mut points: Vec<(f64, f64, i32)> = Vec::with_capacity(events.len());
        for e in events {
            let previous = points.last().map_or(0.0, |p| p.1);
            // An extend event holds the value; nothing to ease towards.
            let (value, easing) = if e.extend { (previous, -1) } else { (e.delta, e.easing) };
            points.push((e.beat, if value.is_finite() { value } else { previous }, easing));
        }
        Self { points }
    }

    /// No speed changes at all.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The NJS offset (m/s) at `beat`: 0 before the first event; between two events it eases
    /// from the earlier one's value to the later one's, arriving on its beat.
    pub fn delta_at(&self, beat: f64) -> f64 {
        let i = self.points.partition_point(|p| p.0 <= beat);
        let Some(&(from_beat, from, _)) = i.checked_sub(1).map(|k| &self.points[k]) else { return 0.0 };
        match self.points.get(i) {
            Some(&(to_beat, to, easing)) if easing >= 0 && to_beat > from_beat => {
                let k = ((beat - from_beat) / (to_beat - from_beat)) as f32;
                from + (to - from) * ease(easing, k) as f64
            }
            _ => from,
        }
    }
}

/// Easing `id` (Beat Saber's list: 0 linear, then in/out/in-out triples of quad, sine, cubic,
/// quart, quint, expo and circ) at `x` in 0..1. The springy ones (back, elastic, bounce, and the
/// 100+ specials) fall back to the cubic of the same direction.
pub fn ease(id: i32, x: f32) -> f32 {
    use std::f32::consts::FRAC_PI_2;
    let x = x.clamp(0.0, 1.0);
    if id <= 0 {
        return x;
    }
    // Which curve family (0 = quad ...), and in / out / in-out.
    let (family, kind) = if (1..=21).contains(&id) { ((id - 1) / 3, (id - 1) % 3) } else { (2, (id - 1).rem_euclid(3)) };
    let ease_in = |v: f32| -> f32 {
        match family {
            0 => v * v,
            1 => 1.0 - (v * FRAC_PI_2).cos(),
            2 => v * v * v,
            3 => v.powi(4),
            4 => v.powi(5),
            5 => if v <= 0.0 { 0.0 } else { 2f32.powf(10.0 * v - 10.0) },
            _ => 1.0 - (1.0 - v * v).max(0.0).sqrt(),
        }
    };
    match kind {
        0 => ease_in(x),
        1 => 1.0 - ease_in(1.0 - x),
        _ if x < 0.5 => ease_in(2.0 * x) * 0.5,
        _ => 1.0 - ease_in(2.0 - 2.0 * x) * 0.5,
    }
}

/// Jump timing for every object of a chart: the difficulty's own, changed by its NJS events.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteJumps {
    pub base: JumpParams,
    curve: NjsCurve,
}

impl NoteJumps {
    /// `curve` empty = the same jump for everything (also used when the player fixes the NJS).
    pub fn new(base: JumpParams, curve: NjsCurve) -> Self {
        Self { base, curve }
    }

    /// The map changes speed during the song.
    pub fn varies(&self) -> bool {
        !self.curve.is_empty()
    }

    /// (NJS m/s, half-jump seconds) for an object due on `beat`.
    pub fn at(&self, beat: f64) -> (f64, f64) {
        let base = self.base;
        if self.curve.is_empty() {
            return (base.njs, base.half_jump_seconds);
        }
        let njs = (base.njs + self.curve.delta_at(beat)).max(MIN_NJS);
        if njs < base.njs {
            // Slower: same distance, so it takes longer.
            (njs, base.half_jump_distance / njs)
        } else {
            (njs, base.half_jump_seconds)
        }
    }

    /// The longest half jump any object takes (s), for spawn look-ahead.
    pub fn max_half_jump_seconds(&self) -> f64 {
        if self.curve.is_empty() {
            return self.base.half_jump_seconds;
        }
        let slowest = self.curve.points.iter().map(|p| p.1).fold(0.0, f64::min);
        let njs = (self.base.njs + slowest).max(MIN_NJS);
        (self.base.half_jump_distance / njs).max(self.base.half_jump_seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Float equality within 1e-9.
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn slow_song_keeps_four_beats() {
        // 60 BPM, NJS 4: 4 beats = 4 s, 16 m (< 18).
        let j = JumpParams::new(60.0, 4.0, 0.0, Difficulty::Hard);
        assert!(close(j.half_jump_beats, 4.0));
        assert!(close(j.half_jump_seconds, 4.0));
        assert!(close(j.half_jump_distance, 16.0));
    }

    #[test]
    fn halves_until_under_18m() {
        // 120 BPM, NJS 16: 4 beats → 32 m, 2 beats → 16 m.
        let j = JumpParams::new(120.0, 16.0, 0.0, Difficulty::ExpertPlus);
        assert!(close(j.half_jump_beats, 2.0));
        assert!(close(j.half_jump_seconds, 1.0));
        assert!(close(j.half_jump_distance, 16.0));
    }

    #[test]
    fn offset_and_floor() {
        let j = JumpParams::new(120.0, 16.0, -0.5, Difficulty::ExpertPlus);
        assert!(close(j.half_jump_beats, 1.5));
        let j = JumpParams::new(120.0, 16.0, -5.0, Difficulty::ExpertPlus);
        assert!(close(j.half_jump_beats, 0.25));
    }

    #[test]
    fn zero_njs_uses_difficulty_default() {
        let j = JumpParams::new(120.0, 0.0, 0.0, Difficulty::Expert);
        assert!(close(j.njs, 12.0));
        let j = JumpParams::new(f64::NAN, f64::NAN, f64::NAN, Difficulty::Easy);
        assert!(close(j.njs, 10.0));
        assert!(j.half_jump_distance <= 18.0);
    }

    /// An NJS event.
    fn ev(beat: f64, extend: bool, easing: i32, delta: f64) -> NjsEvent {
        NjsEvent { beat, extend, easing, delta }
    }

    #[test]
    fn njs_curve_eases_into_each_event() {
        let c = NjsCurve::new(&[ev(4.0, false, 0, 2.0), ev(8.0, false, 0, -2.0), ev(10.0, true, 0, 99.0), ev(12.0, false, -1, 4.0)]);
        assert_eq!(c.delta_at(0.0), 0.0); // before the first: the base speed
        assert_eq!(c.delta_at(4.0), 2.0);
        assert!(close(c.delta_at(6.0), 0.0)); // halfway from +2 to -2
        assert_eq!(c.delta_at(8.0), -2.0);
        // Extend holds the previous value; easing -1 jumps on the beat.
        assert_eq!(c.delta_at(9.0), -2.0);
        assert_eq!(c.delta_at(11.9), -2.0);
        assert_eq!(c.delta_at(12.0), 4.0);
        assert_eq!(c.delta_at(100.0), 4.0);
    }

    #[test]
    fn easings_run_from_0_to_1() {
        for id in [0, 1, 2, 3, 4, 5, 6, 9, 16, 17, 18, 19, 20, 21, 22, 30, 100, 102] {
            assert!(ease(id, 0.0).abs() < 1e-3, "{id}");
            assert!((ease(id, 1.0) - 1.0).abs() < 1e-3, "{id}");
            let mid = ease(id, 0.5);
            assert!((0.0..=1.0).contains(&mid), "{id}: {mid}");
        }
        assert!(ease(1, 0.5) < 0.5 && ease(2, 0.5) > 0.5); // in-quad slow start, out-quad fast
    }

    #[test]
    fn slower_keeps_the_distance_faster_keeps_the_time() {
        let base = JumpParams::new(120.0, 16.0, 0.0, Difficulty::ExpertPlus); // 1 s, 16 m
        let j = NoteJumps::new(base, NjsCurve::new(&[ev(0.0, false, -1, 0.0), ev(10.0, false, -1, -8.0), ev(20.0, false, -1, 4.0)]));
        assert!(j.varies());
        assert_eq!(j.at(5.0), (16.0, 1.0));
        let (njs, hjs) = j.at(15.0);
        assert!(close(njs, 8.0) && close(hjs, 2.0) && close(njs * hjs, 16.0));
        assert_eq!(j.at(25.0), (20.0, 1.0));
        assert!(close(j.max_half_jump_seconds(), 2.0));
        // A silly negative speed is floored.
        let j = NoteJumps::new(base, NjsCurve::new(&[ev(0.0, false, -1, -50.0)]));
        assert_eq!(j.at(1.0).0, MIN_NJS);
        // No events: the difficulty's jump.
        let j = NoteJumps::new(base, NjsCurve::default());
        assert_eq!(j.at(3.0), (16.0, 1.0));
        assert_eq!(j.max_half_jump_seconds(), 1.0);
    }
}
