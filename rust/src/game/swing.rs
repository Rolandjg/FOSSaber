//! Swing rating: how far the blade rotated before a cut (pre-swing) and after it (post-swing).
//!
//! Angles come from the blade's direction (base → tip) over the saber history. A swing keeps
//! counting while the blade rotates the same way as the cut; once it turns back (the rotation
//! axis points away from the cut plane's normal) the swing is over. That is the community
//! scoring model: a full back-swing and follow-through score, a flick of the wrist doesn't.

use godot::builtin::Vector3;

/// Pre-swing angle that earns the full 70 points.
pub const PRE_FULL_DEG: f32 = 100.0;
/// Post-swing angle that earns the full 30 points.
pub const POST_FULL_DEG: f32 = 60.0;
/// Look back at most this far for the pre-swing.
pub const PRE_WINDOW: f64 = 0.4;
/// Stop measuring the follow-through after this long.
pub const POST_WINDOW: f64 = 0.4;
/// Rotation steps smaller than this (degrees) are tracking jitter: they never end a swing.
const JITTER_DEG: f32 = 0.4;

/// Rotation from `from` to `to` (unit vectors): (degrees, axis · `normal` ≥ 0).
fn step(from: Vector3, to: Vector3, normal: Vector3) -> (f32, bool) {
    let deg = from.dot(to).clamp(-1.0, 1.0).acos().to_degrees();
    (deg, from.cross(to).dot(normal) >= 0.0)
}

/// Pre-swing angle (degrees). `samples` are `(blade direction, time)` from newest to oldest,
/// `normal` is the cut plane's normal (blade direction × swing direction) in the same space.
pub fn pre_swing_angle(samples: impl IntoIterator<Item = (Vector3, f64)>, normal: Vector3) -> f32 {
    let mut it = samples.into_iter();
    let Some((mut newer, t0)) = it.next() else { return 0.0 };
    let mut total = 0.0;
    for (older, t) in it {
        if t0 - t > PRE_WINDOW {
            break;
        }
        let (deg, along) = step(older, newer, normal);
        // Turned back by more than jitter: the back-swing started here.
        if !along && deg > JITTER_DEG {
            break;
        }
        if along {
            total += deg;
        }
        if total >= PRE_FULL_DEG {
            break;
        }
        newer = older;
    }
    total
}

/// Follow-through tracker, fed one blade direction per frame after the cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostSwing {
    normal: Vector3,
    last: Vector3,
    elapsed: f64,
    /// Follow-through so far, degrees.
    pub angle: f32,
    pub done: bool,
}

impl PostSwing {
    /// Start tracking from the blade direction at the moment of the cut.
    pub fn new(normal: Vector3, dir_at_cut: Vector3) -> Self {
        Self { normal, last: dir_at_cut, elapsed: 0.0, angle: 0.0, done: false }
    }

    /// Add this frame's blade direction. Returns true once the follow-through is finished.
    pub fn feed(&mut self, dir: Vector3, dt: f64) -> bool {
        if self.done {
            return true;
        }
        let (deg, along) = step(self.last, dir, self.normal);
        self.last = dir;
        self.elapsed += dt;
        if along {
            self.angle += deg;
        } else if deg > JITTER_DEG {
            self.done = true;
        }
        if self.angle >= POST_FULL_DEG || self.elapsed >= POST_WINDOW {
            self.done = true;
        }
        self.done
    }
}

/// The three parts of a cut's score. `post` is final once the follow-through is done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CutScore {
    pub pre: u32,
    pub post: u32,
    pub acc: u32,
}

impl CutScore {
    /// 70 pre + 30 post + 15 accuracy.
    pub const MAX: u32 = 115;

    /// Sum of the three parts.
    pub fn total(&self) -> u32 {
        self.pre + self.post + self.acc
    }
}

/// 0..1 → 0..1, steep at first and flat near 1: most of a part's points come early, so a decent
/// swing scores close to a perfect one and only a short or sloppy one really loses points.
fn forgiving(t: f32, power: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(power)
}

/// Pre-swing points (0..=70) for a back-swing of `angle_deg`.
pub fn pre_points(angle_deg: f32) -> u32 {
    (70.0 * forgiving(angle_deg / PRE_FULL_DEG, 2.0)).round() as u32
}

/// Post-swing points (0..=30) for a follow-through of `angle_deg`.
pub fn post_points(angle_deg: f32) -> u32 {
    (30.0 * forgiving(angle_deg / POST_FULL_DEG, 2.0)).round() as u32
}

/// Distance from the cube centre to the cut plane at which accuracy drops to 0 (m).
/// Scaled from the community 0.3-unit range to our 0.4 m cube.
pub const ACC_RANGE: f32 = 0.24;

/// Accuracy points (0..=15) from the cut plane's distance to the cube centre (m).
/// Accuracy stays near full across the middle of the cube and drops off toward the edge.
pub fn accuracy_points(distance_to_centre: f32) -> u32 {
    let x = (distance_to_centre.abs() / ACC_RANGE).clamp(0.0, 1.0);
    (15.0 * (1.0 - x.powi(3))).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blade swinging down in the YZ plane: direction at `deg` from straight ahead (-Z).
    /// Positive angles point down, so increasing angle = swinging down.
    fn dir(deg: f32) -> Vector3 {
        let r = deg.to_radians();
        Vector3::new(0.0, -r.sin(), -r.cos())
    }

    /// Normal of a downward cut: blade (-Z) × swing (-Y) = -X.
    const DOWN_NORMAL: Vector3 = Vector3::new(-1.0, 0.0, 0.0);

    #[test]
    fn rotation_sense_matches_cut_normal() {
        let blade = Vector3::new(0.0, 0.0, -1.0);
        let swing = Vector3::new(0.0, -1.0, 0.0);
        assert!((blade.cross(swing) - DOWN_NORMAL).length() < 1e-6);
        assert!(step(dir(0.0), dir(10.0), DOWN_NORMAL).1);
        assert!(!step(dir(10.0), dir(0.0), DOWN_NORMAL).1);
    }

    #[test]
    fn full_backswing() {
        // Blade went from -120° (wound up, pointing up and back) to 0° over 0.3 s at 90 Hz.
        let samples: Vec<_> = (0..=27).rev().map(|i| (dir(-120.0 + i as f32 * 120.0 / 27.0), i as f64 / 90.0)).collect();
        let a = pre_swing_angle(samples, DOWN_NORMAL);
        assert!(a >= PRE_FULL_DEG, "{a}");
        assert_eq!(pre_points(a), 70);
    }

    #[test]
    fn backswing_stops_at_reversal() {
        // Up from 0° to -40°, then down to +20° (cut). Only the 60° downswing counts.
        let mut path: Vec<f32> = (0..=8).map(|i| -(i as f32) * 5.0).collect();
        path.extend((1..=12).map(|i| -40.0 + i as f32 * 5.0));
        let samples: Vec<_> = path.iter().enumerate().rev().map(|(i, &d)| (dir(d), i as f64 / 90.0)).collect();
        let a = pre_swing_angle(samples, DOWN_NORMAL);
        assert!((a - 60.0).abs() < 0.1, "{a}");
        assert_eq!(pre_points(a), 59);
    }

    #[test]
    fn backswing_window() {
        // A slow 100° swing over 1 s: only the last 0.4 s count.
        let samples: Vec<_> = (0..=100).rev().map(|i| (dir(i as f32), i as f64 / 100.0)).collect();
        let a = pre_swing_angle(samples, DOWN_NORMAL);
        assert!((a - 40.0).abs() < 1.01, "{a}");
    }

    #[test]
    fn follow_through() {
        let mut p = PostSwing::new(DOWN_NORMAL, dir(0.0));
        for i in 1..=5 {
            assert!(!p.feed(dir(i as f32 * 6.0), 0.011));
        }
        // Reverses: done at 30°.
        assert!(p.feed(dir(25.0), 0.011));
        assert!((p.angle - 30.0).abs() < 0.01);
        assert!((22..=23).contains(&post_points(p.angle)));

        let mut p = PostSwing::new(DOWN_NORMAL, dir(0.0));
        let mut frames = 0;
        while !p.feed(dir((frames + 1) as f32 * 8.0), 0.011) {
            frames += 1;
        }
        assert_eq!(post_points(p.angle), 30);
        assert!(frames < 10);

        // Holding still: times out with nothing.
        let mut p = PostSwing::new(DOWN_NORMAL, dir(0.0));
        let mut n = 0;
        while !p.feed(dir(0.0), 0.011) {
            n += 1;
        }
        assert_eq!(p.angle, 0.0);
        assert!(n >= 35);
    }

    #[test]
    fn jitter_does_not_end_a_swing() {
        let mut p = PostSwing::new(DOWN_NORMAL, dir(0.0));
        p.feed(dir(10.0), 0.011);
        assert!(!p.feed(dir(9.8), 0.011));
        p.feed(dir(30.0), 0.011);
        assert!((p.angle - 30.0).abs() < 0.3);
    }

    #[test]
    fn accuracy() {
        assert_eq!(accuracy_points(0.0), 15);
        assert_eq!(accuracy_points(-0.0), 15);
        assert_eq!(accuracy_points(ACC_RANGE / 2.0), 13);
        assert_eq!(accuracy_points(ACC_RANGE * 0.9), 4);
        assert_eq!(accuracy_points(ACC_RANGE), 0);
        assert_eq!(accuracy_points(1.0), 0);
        assert_eq!(CutScore { pre: 70, post: 30, acc: 15 }.total(), CutScore::MAX);
    }
}
