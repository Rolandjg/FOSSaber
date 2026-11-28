//! Beats ↔ seconds, handling tempo changes.
//!
//! A map is a list of segments, each starting at a beat and a song time and running at one BPM.
//! v2/v3 maps describe tempo as BPM changes (each beat after a change advances at the new BPM);
//! v4 maps describe it as audio regions (sample range ↔ beat range). Both become segments.

/// A tempo change: from `beat` on, beats advance at `bpm`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BpmChange {
    pub beat: f64,
    pub bpm: f64,
}

/// A constant-tempo stretch starting at `beat`, which plays at song time `time` (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    beat: f64,
    time: f64,
    bpm: f64,
}

/// One v4 audio-data region: samples `start_sample..end_sample` play beats `start_beat..end_beat`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioRegion {
    pub start_sample: f64,
    pub end_sample: f64,
    pub start_beat: f64,
    pub end_beat: f64,
}

/// Piecewise-constant tempo map for converting between beats and seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct BpmMap {
    /// Sorted by beat (and therefore by time). Never empty.
    segments: Vec<Segment>,
}

const MIN_BPM: f64 = 1.0;
const MAX_BPM: f64 = 10_000.0;

/// `Some(bpm)` if it is finite and within `MIN_BPM..=MAX_BPM`.
fn sane_bpm(bpm: f64) -> Option<f64> {
    (bpm.is_finite() && (MIN_BPM..=MAX_BPM).contains(&bpm)).then_some(bpm)
}

impl BpmMap {
    /// Single tempo for the whole song; a nonsense BPM falls back to 120.
    pub fn constant(bpm: f64) -> Self {
        let bpm = sane_bpm(bpm).unwrap_or(120.0);
        Self { segments: vec![Segment { beat: 0.0, time: 0.0, bpm }] }
    }

    /// `base_bpm` (from Info.dat) applies until the first change. Changes with a nonsense BPM are skipped.
    pub fn from_changes(base_bpm: f64, changes: &[BpmChange]) -> Self {
        let mut map = Self::constant(base_bpm);
        let mut changes: Vec<BpmChange> = changes
            .iter()
            .filter(|c| c.beat.is_finite() && sane_bpm(c.bpm).is_some())
            .copied()
            .collect();
        changes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for c in changes {
            let beat = c.beat.max(0.0);
            let last = *map.segments.last().unwrap();
            if beat <= last.beat {
                // A change at (or before) the current segment's start replaces its tempo.
                map.segments.last_mut().unwrap().bpm = c.bpm;
            } else {
                let time = last.time + (beat - last.beat) * 60.0 / last.bpm;
                map.segments.push(Segment { beat, time, bpm: c.bpm });
            }
        }
        map
    }

    /// Build from v4 audio regions. Falls back to `base_bpm` when there are no usable regions.
    pub fn from_regions(base_bpm: f64, sample_rate: f64, regions: &[AudioRegion]) -> Self {
        let mut segments: Vec<Segment> = regions
            .iter()
            .filter_map(|r| {
                let secs = (r.end_sample - r.start_sample) / sample_rate;
                let beats = r.end_beat - r.start_beat;
                let bpm = sane_bpm(beats / secs * 60.0)?;
                if !r.start_beat.is_finite() {
                    return None;
                }
                Some(Segment { beat: r.start_beat, time: r.start_sample / sample_rate, bpm })
            })
            .collect();
        if segments.is_empty() || !(sample_rate > 0.0) {
            return Self::constant(base_bpm);
        }
        segments.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        // Drop regions starting at the same beat as the one before (keeps the first).
        segments.dedup_by(|b, a| b.beat <= a.beat);
        Self { segments }
    }

    /// Last segment starting at or before `beat` (the first one if `beat` precedes all).
    fn segment_for_beat(&self, beat: f64) -> &Segment {
        let i = self.segments.partition_point(|s| s.beat <= beat);
        &self.segments[i.saturating_sub(1)]
    }

    /// Last segment starting at or before `time` (the first one if `time` precedes all).
    fn segment_for_time(&self, time: f64) -> &Segment {
        let i = self.segments.partition_point(|s| s.time <= time);
        &self.segments[i.saturating_sub(1)]
    }

    /// Song time in seconds of `beat`. Beats before the first segment extrapolate its tempo.
    pub fn beat_to_seconds(&self, beat: f64) -> f64 {
        let s = self.segment_for_beat(beat);
        s.time + (beat - s.beat) * 60.0 / s.bpm
    }

    /// Beat at song time `time` (seconds); inverse of `beat_to_seconds`.
    pub fn seconds_to_beat(&self, time: f64) -> f64 {
        let s = self.segment_for_time(time);
        s.beat + (time - s.time) * s.bpm / 60.0
    }

    /// Tempo in effect at `beat`.
    pub fn bpm_at(&self, beat: f64) -> f64 {
        self.segment_for_beat(beat).bpm
    }

    /// Convert a duration in beats starting at `beat` into seconds (walls, arcs).
    pub fn beats_to_seconds_span(&self, beat: f64, duration: f64) -> f64 {
        self.beat_to_seconds(beat + duration) - self.beat_to_seconds(beat)
    }

    /// Number of constant-tempo segments.
    pub fn segment_count(&self) -> usize {
        self.segments.len()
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
    fn constant_tempo() {
        let m = BpmMap::constant(120.0);
        assert!(close(m.beat_to_seconds(0.0), 0.0));
        assert!(close(m.beat_to_seconds(4.0), 2.0));
        assert!(close(m.seconds_to_beat(2.0), 4.0));
        assert!(close(m.beat_to_seconds(-2.0), -1.0));
    }

    #[test]
    fn tempo_change_is_cumulative() {
        // 120 BPM for 32 beats (16 s), then 150 BPM (0.4 s per beat).
        let m = BpmMap::from_changes(120.0, &[BpmChange { beat: 32.0, bpm: 150.0 }]);
        assert!(close(m.beat_to_seconds(32.0), 16.0));
        assert!(close(m.beat_to_seconds(42.0), 20.0));
        assert!(close(m.seconds_to_beat(20.0), 42.0));
        assert!(close(m.bpm_at(31.9), 120.0));
        assert!(close(m.bpm_at(32.0), 150.0));
        assert!(close(m.beats_to_seconds_span(30.0, 4.0), 1.0 + 0.8));
    }

    #[test]
    fn change_at_zero_overrides_info_bpm() {
        let m = BpmMap::from_changes(100.0, &[BpmChange { beat: 0.0, bpm: 60.0 }]);
        assert_eq!(m.segment_count(), 1);
        assert!(close(m.beat_to_seconds(3.0), 3.0));
    }

    #[test]
    fn unsorted_and_bogus_changes() {
        let m = BpmMap::from_changes(
            60.0,
            &[
                BpmChange { beat: 8.0, bpm: 120.0 },
                BpmChange { beat: 4.0, bpm: 0.0 }, // ignored
                BpmChange { beat: 2.0, bpm: 30.0 },
                BpmChange { beat: f64::NAN, bpm: 90.0 }, // ignored
            ],
        );
        // 0..2 @60 = 2 s, 2..8 @30 = 12 s, then @120.
        assert!(close(m.beat_to_seconds(8.0), 14.0));
        assert!(close(m.beat_to_seconds(10.0), 15.0));
        for t in [0.0, 1.3, 5.0, 14.0, 20.0] {
            assert!(close(m.beat_to_seconds(m.seconds_to_beat(t)), t));
        }
    }

    #[test]
    fn audio_regions() {
        // 44.1 kHz: first 10 s hold 20 beats (120 BPM), next 10 s hold 10 beats (60 BPM).
        let f = 44_100.0;
        let m = BpmMap::from_regions(
            999.0,
            f,
            &[
                AudioRegion { start_sample: 0.0, end_sample: 10.0 * f, start_beat: 0.0, end_beat: 20.0 },
                AudioRegion { start_sample: 10.0 * f, end_sample: 20.0 * f, start_beat: 20.0, end_beat: 30.0 },
            ],
        );
        assert!(close(m.beat_to_seconds(10.0), 5.0));
        assert!(close(m.beat_to_seconds(25.0), 15.0));
        assert!(close(m.bpm_at(25.0), 60.0));
        // Past the last region: keep its tempo.
        assert!(close(m.beat_to_seconds(40.0), 30.0));
    }

    #[test]
    fn regions_fallback() {
        let m = BpmMap::from_regions(90.0, 44_100.0, &[]);
        assert!(close(m.bpm_at(0.0), 90.0));
        let m = BpmMap::constant(f64::NAN);
        assert!(close(m.bpm_at(0.0), 120.0));
    }
}
