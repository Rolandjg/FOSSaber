//! Forgiving cut detection: does a blade swing through a note this frame, and was it a good cut?
//!
//! Everything here works in the note's local space (origin at the cube centre, +Y = arrow
//! direction, +Z = toward the player). The caller converts last frame's blade with last frame's
//! note pose and this frame's blade with this frame's pose, so the note's own motion is
//! accounted for. The surface the blade sweeps between frames is sampled densely enough that a
//! fast swing can't skip over the hitbox.

use godot::builtin::{Vector2, Vector3};

use super::geom::segment_hits_box;

/// The generous box a good cut has to pass through (local space: x across the swing, y along the
/// arrow, z along the flight). Much bigger than the 0.48 m cube, widest across the swing, where
/// players most often miss by a hair, and deep along the flight so an early or late swing still
/// connects. Dots don't know the swing's direction, so theirs is square.
pub const HITBOX_HALF: Vector3 = Vector3::new(0.4, 0.3, 0.5);
/// Square variant of [`HITBOX_HALF`] for dot notes.
pub const DOT_HITBOX_HALF: Vector3 = Vector3::new(0.36, 0.36, 0.5);
/// The box a *bad* cut has to touch: a wrong saber or a wrong-way swing only counts if it really
/// hits the cube (a little inside its 0.24 m skin). Grazing the generous zone with the other
/// saber, or with the wind-up before the real swing, does nothing.
pub const BAD_HITBOX_HALF: Vector3 = Vector3::new(0.21, 0.21, 0.3);
/// A good cut swings within this many degrees of the arrow.
pub const MAX_ANGLE_DEG: f32 = 70.0;
/// Slower than this (m/s across the note face) the blade just rests against the cube: no cut.
pub const MIN_CUT_SPEED: f32 = 0.8;
/// Spacing of the sampled blade positions across the swept surface (m of tip travel).
const SWEEP_STEP: f32 = 0.06;
/// Cap on sweep samples per frame, whatever the tip travel.
const MAX_SWEEP_SAMPLES: usize = 16;

/// A saber blade as a segment from hilt end (`base`) to `tip`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blade {
    pub base: Vector3,
    pub tip: Vector3,
}

impl Blade {
    /// Blade interpolated between `self` (f = 0) and `other` (f = 1), endpoint by endpoint.
    pub fn lerp(self, other: Blade, f: f32) -> Blade {
        Blade { base: self.base.lerp(other.base, f), tip: self.tip.lerp(other.tip, f) }
    }

    /// Point `s` along the blade (0 base, 1 tip).
    pub fn at(self, s: f32) -> Vector3 {
        self.base.lerp(self.tip, s)
    }

    /// Parameter of the blade point closest to the cube centre.
    fn closest_to_origin(self) -> f32 {
        let d = self.tip - self.base;
        let len2 = d.length_squared();
        if len2 < 1e-12 { 0.0 } else { (-self.base.dot(d) / len2).clamp(0.0, 1.0) }
    }
}

/// Where and how a sweeping blade first touched a note's hitbox.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// How far through the frame (0 = last frame, 1 = now) the blade first touched.
    pub frame_fraction: f32,
    /// The blade point nearest the cube centre at contact (local space).
    pub point: Vector3,
    /// Velocity of that blade point relative to the note, across the note face (m/s).
    pub swing: Vector2,
    /// Unit normal of the cut plane (blade direction × swing direction).
    pub plane_normal: Vector3,
    /// Signed distance from the cube centre to the cut plane (for accuracy scoring and slicing).
    pub plane_offset: f32,
    /// Where along the blade (0 base, 1 tip) `point` is.
    pub blade_s: f32,
}

/// Sweep the blade from `prev` to `cur` (both in note-local space, `dt` seconds apart).
/// Returns the first sampled contact with the box of half extents `half`, if any.
pub fn sweep(prev: Blade, cur: Blade, dt: f32, half: Vector3) -> Option<Contact> {
    // Sample count from whichever end moved further.
    let tip_travel = (cur.tip - prev.tip).length();
    let base_travel = (cur.base - prev.base).length();
    let travel = tip_travel.max(base_travel);
    let n = ((travel / SWEEP_STEP).ceil() as usize).clamp(1, MAX_SWEEP_SAMPLES);

    // First sample (0..=1 through the frame) where the blade is inside the box.
    let hits_at = |f: f32| {
        let b = prev.lerp(cur, f);
        segment_hits_box(b.base, b.tip, half).is_some()
    };
    let f = (0..=n).map(|i| i as f32 / n as f32).find(|&f| hits_at(f))?;

    let at = prev.lerp(cur, f);
    let s = at.closest_to_origin();
    // Velocity of the same blade point between frames; z is dropped for the swing direction.
    let velocity = if dt > 1e-6 { (cur.at(s) - prev.at(s)) / dt } else { Vector3::ZERO };
    let blade_dir = (at.tip - at.base).normalized_or_zero();
    let swing_dir = Vector3::new(velocity.x, velocity.y, 0.0).normalized_or_zero();
    let mut normal = blade_dir.cross(swing_dir);
    if normal.length_squared() < 1e-6 {
        // Swinging along the blade (a stab): split across the swing instead.
        normal = Vector3::new(-swing_dir.y, swing_dir.x, 0.0);
        if normal.length_squared() < 1e-6 {
            normal = Vector3::RIGHT;
        }
    }
    let normal = normal.normalized();
    let point = at.at(s);
    Some(Contact {
        frame_fraction: f,
        point,
        swing: Vector2::new(velocity.x, velocity.y),
        plane_normal: normal,
        plane_offset: normal.dot(point),
        blade_s: s,
    })
}

/// Outcome of a cut that was fast enough to count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Good { angle_deg: f32 },
    WrongColor,
    WrongDirection { angle_deg: f32 },
}

impl Verdict {
    /// True for [`Verdict::Good`].
    pub fn is_good(self) -> bool {
        matches!(self, Verdict::Good { .. })
    }
}

/// Judge a contact. `None` means the blade moved too slowly to cut (the note carries on).
/// `swing` is in note-local space, where the arrow points along +Y.
#[cfg(test)]
pub fn judge(swing: Vector2, right_color: bool, dot: bool) -> Option<Verdict> {
    judge_any(&[swing], right_color, dot)
}

/// Like [`judge`], but with several estimates of the same swing (this frame's motion, and the
/// motion over the last few frames): the best one counts. Tracking jitter or a curving swing
/// can tilt a single frame's direction well off what the player meant.
pub fn judge_any(swings: &[Vector2], right_color: bool, dot: bool) -> Option<Verdict> {
    // Angle (deg) between a swing and the arrow (+Y).
    let angle = |s: &Vector2| (s.y / s.length()).clamp(-1.0, 1.0).acos().to_degrees();
    // Smallest angle among the fast-enough estimates; none fast enough means no cut.
    let fast_swings = swings.iter().filter(|s| s.length() >= MIN_CUT_SPEED);
    let angle_deg = fast_swings.map(angle).reduce(f32::min)?;
    Some(if !right_color {
        Verdict::WrongColor
    } else if dot || angle_deg <= MAX_ANGLE_DEG {
        Verdict::Good { angle_deg: if dot { 0.0 } else { angle_deg } }
    } else {
        Verdict::WrongDirection { angle_deg }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shorthand for `Vector3::new`.
    fn v(x: f32, y: f32, z: f32) -> Vector3 {
        Vector3::new(x, y, z)
    }

    /// A blade pointing away from the player (-Z), its middle at (x, y).
    fn blade_at(x: f32, y: f32) -> Blade {
        Blade { base: v(x, y, 0.5), tip: v(x, y, -0.5) }
    }

    #[test]
    fn downward_swing_through_the_cube() {
        let c = sweep(blade_at(0.0, 0.6), blade_at(0.0, -0.6), 1.0 / 90.0, HITBOX_HALF).expect("hit");
        assert!(c.frame_fraction > 0.2 && c.frame_fraction < 0.5, "{c:?}");
        assert!(c.swing.y < -50.0 && c.swing.x.abs() < 1e-3);
        // Blade along -Z, swing along -Y → plane normal along ±X, through the centre.
        assert!(c.plane_normal.x.abs() > 0.99, "{c:?}");
        assert!(c.plane_offset.abs() < 1e-4);
        let verdict = judge(Vector2::new(c.swing.x, c.swing.y), true, false).unwrap();
        // The arrow points +Y, so a downward swing on an "up" note is wrong.
        assert!(matches!(verdict, Verdict::WrongDirection { angle_deg } if angle_deg > 179.0));
    }

    #[test]
    fn fast_swing_cannot_tunnel() {
        // The blade jumps 3 m across the cube in one frame: never inside it at either end.
        let prev = blade_at(-1.5, 0.1);
        let cur = blade_at(1.5, 0.1);
        assert!(segment_hits_box(prev.base, prev.tip, HITBOX_HALF).is_none());
        assert!(segment_hits_box(cur.base, cur.tip, HITBOX_HALF).is_none());
        let c = sweep(prev, cur, 1.0 / 72.0, HITBOX_HALF).expect("swept hit");
        assert!(c.swing.x > 100.0);
        assert!((c.plane_offset.abs() - 0.1).abs() < 0.02, "{c:?}");
    }

    #[test]
    fn swing_past_the_cube_misses() {
        assert!(sweep(blade_at(-1.0, 0.5), blade_at(1.0, 0.5), 0.01, HITBOX_HALF).is_none());
        // Blade fully in front of the cube (closer to the player than its back face).
        let near = |x| Blade { base: v(x, 0.0, 1.6), tip: v(x, 0.0, 0.6) };
        assert!(sweep(near(-1.0), near(1.0), 0.01, HITBOX_HALF).is_none());
    }

    #[test]
    fn note_motion_counts_as_relative_motion() {
        // The blade holds still in the world at the cube's height, the cube flies into it:
        // in note space the blade moves toward -Z, which is a stab, not a cut across the face.
        let prev = Blade { base: v(0.0, 0.0, -0.2), tip: v(0.0, 0.3, -1.2) };
        let cur = Blade { base: v(0.0, 0.0, -0.4), tip: v(0.0, 0.3, -1.4) };
        let c = sweep(prev, cur, 0.011, HITBOX_HALF).expect("touch");
        assert!(judge(c.swing, true, false).is_none(), "resting blade must not cut: {c:?}");
    }

    #[test]
    fn direction_tolerance() {
        let at = |deg: f32| {
            let r = deg.to_radians();
            Vector2::new(r.sin(), r.cos()) * 3.0
        };
        assert!(judge(at(0.0), true, false).unwrap().is_good());
        assert!(judge(at(69.0), true, false).unwrap().is_good());
        assert!(judge(at(-69.0), true, false).unwrap().is_good());
        assert!(matches!(judge(at(71.0), true, false), Some(Verdict::WrongDirection { .. })));
        // The smoothed estimate rescues a frame that tracking threw off.
        assert!(judge_any(&[at(95.0), at(30.0)], true, false).unwrap().is_good());
        // A slow estimate doesn't count, however well it's aimed.
        assert!(judge_any(&[at(95.0), Vector2::new(0.0, 0.5)], true, false).is_some_and(|v| !v.is_good()));
        assert!(judge(at(180.0), true, true).unwrap().is_good(), "dots take any direction");
        assert_eq!(judge(at(0.0), false, false), Some(Verdict::WrongColor));
        assert_eq!(judge(Vector2::new(0.0, 0.5), true, false), None);
    }
}
