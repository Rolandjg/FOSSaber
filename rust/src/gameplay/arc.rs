//! Arcs ("sliders"): a guide line from one note to a later one that shows where the saber goes.
//! They score nothing; they only show the flow.
//!
//! The line is a cubic Bézier across the note face. It leaves the head along the head's cut
//! direction and reaches the tail moving along the tail's cut direction, so it traces the swing
//! that cuts the head and then the tail. Each control point sits `multiplier × ARC_CONTROL`
//! out from its end. The mid-anchor mode (which way an S-shaped arc twists) is not drawn yet.
//!
//! Along the flight axis, each point of the curve sits where a note due at that point's time
//! would be, so the arc stretches out between its notes and moves with them.

use godot::builtin::{Vector2, Vector3};

use super::grid::{lane_x, layer_y, NotePath};
use crate::maps::model::{Arc, ArcPoint};

/// Control-point distance (m) for a multiplier of 1.
pub const ARC_CONTROL: f32 = 0.6;

/// One arc's curve plus the hit times of its two ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcCurve {
    /// Bézier control points across the note face (x right, y up).
    pub points: [Vector2; 4],
    /// Hit times of the head and tail (s).
    pub head_time: f64,
    pub tail_time: f64,
}

/// Cell centre of an arc end on the note face (m).
fn grid_point(p: &ArcPoint) -> Vector2 {
    Vector2::new(lane_x(p.lane), layer_y(p.layer))
}

/// Offset from an arc end to its Bézier control point; zero for dot (any-direction) ends.
fn handle(p: &ArcPoint) -> Vector2 {
    let Some((x, y)) = p.direction.vector() else { return Vector2::ZERO };
    Vector2::new(x, y) * (p.multiplier * ARC_CONTROL)
}

impl ArcCurve {
    /// Builds the curve: head control point pushed out along the head's swing, tail's pulled back.
    pub fn new(arc: &Arc, head_time: f64, tail_time: f64) -> Self {
        let h = grid_point(&arc.head);
        let t = grid_point(&arc.tail);
        Self { points: [h, h + handle(&arc.head), t - handle(&arc.tail), t], head_time, tail_time }
    }

    /// Point `u` (0 = head, 1 = tail) across the note face.
    pub fn face_point(&self, u: f32) -> Vector2 {
        let [p0, p1, p2, p3] = self.points;
        let s = 1.0 - u;
        // Cubic Bernstein basis.
        p0 * (s * s * s) + p1 * (3.0 * s * s * u) + p2 * (3.0 * s * u * u) + p3 * (u * u * u)
    }

    /// Song time (s) at which point `u` is due, linear between head and tail.
    pub fn time_at(&self, u: f32) -> f64 {
        self.head_time + (self.tail_time - self.head_time) * u as f64
    }

    /// Parameter of the point due at `time` (unclamped).
    pub fn u_at(&self, time: f64) -> f32 {
        let span = self.tail_time - self.head_time;
        if span <= 1e-6 { 0.0 } else { ((time - self.head_time) / span) as f32 }
    }

    /// Field-space position of point `u` at song time `now`: where a note due then would be.
    pub fn position(&self, u: f32, now: f64, njs: f64, half_jump_seconds: f64) -> Vector3 {
        let p = self.face_point(u);
        NotePath::at(self.time_at(u), p.x, p.y, njs, half_jump_seconds).jump_position(now)
    }

    /// The part of the curve on screen at `now`: from the point at `near_z` (it disappears as it
    /// reaches the player) out to the point that has only just appeared. `None` when none of it is.
    pub fn visible_range(&self, now: f64, njs: f64, half_jump_seconds: f64, near_z: f32) -> Option<(f32, f32)> {
        // Points due before this have already flown past `near_z`.
        let eaten_until = now - (near_z - super::grid::HIT_Z) as f64 / njs.max(0.1);
        let a = self.u_at(eaten_until).max(0.0);
        // Notes spawn half a jump before they are due.
        let b = self.u_at(now + half_jump_seconds).min(1.0);
        (b > a + 1e-4).then_some((a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay::grid::HIT_Z;
    use crate::maps::model::{CutDirection, Hand};

    /// Arc end with multiplier 1.
    fn point(beat: f64, lane: i32, layer: i32, direction: CutDirection) -> ArcPoint {
        ArcPoint { beat, lane, layer, direction, multiplier: 1.0 }
    }

    /// Down at the top left to up at the bottom right.
    fn down_up() -> ArcCurve {
        let arc = Arc {
            hand: Hand::Left,
            head: point(0.0, 1, 2, CutDirection::Down),
            tail: point(2.0, 2, 0, CutDirection::Up),
            mid_anchor: 0,
        };
        ArcCurve::new(&arc, 10.0, 11.0)
    }

    #[test]
    fn ends_on_the_notes_with_the_swing_tangents() {
        let c = down_up();
        assert!((c.face_point(0.0) - Vector2::new(lane_x(1), layer_y(2))).length() < 1e-5);
        assert!((c.face_point(1.0) - Vector2::new(lane_x(2), layer_y(0))).length() < 1e-5);
        // Leaves the head going down...
        let d0 = c.face_point(0.01) - c.face_point(0.0);
        assert!(d0.y < 0.0 && d0.y.abs() > d0.x.abs() * 2.0, "{d0:?}");
        // ...dips below the tail and comes up into it.
        let d1 = c.face_point(1.0) - c.face_point(0.99);
        assert!(d1.y > 0.0, "{d1:?}");
        assert!(c.face_point(0.85).y < layer_y(0));
    }

    #[test]
    fn points_ride_with_the_notes() {
        let c = down_up();
        let (njs, hjs) = (12.0, 1.0);
        // At the head's hit time the head is on the hit plane and the tail 1 s (12 m) out.
        let head = c.position(0.0, 10.0, njs, hjs);
        let tail = c.position(1.0, 10.0, njs, hjs);
        assert!((head.z - HIT_Z).abs() < 1e-4);
        assert!((tail.z - (HIT_Z - 12.0)).abs() < 1e-3);
        // The tail has only just appeared, so it is still low (rising like a note).
        assert!(tail.y <= layer_y(0) + 1e-4);
    }

    #[test]
    fn visible_range_grows_then_gets_eaten() {
        let c = down_up();
        let (njs, hjs, near) = (12.0, 1.0, HIT_Z);
        assert_eq!(c.visible_range(8.9, njs, hjs, near), None, "head not spawned yet");
        let (a, b) = c.visible_range(9.5, njs, hjs, near).unwrap();
        assert!(a == 0.0 && (b - 0.5).abs() < 1e-4, "the first half is out: {a} {b}");
        let (a, b) = c.visible_range(10.5, njs, hjs, near).unwrap();
        assert!((a - 0.5).abs() < 1e-4 && b == 1.0, "{a} {b}");
        assert_eq!(c.visible_range(11.01, njs, hjs, near), None, "all eaten");
    }
}
