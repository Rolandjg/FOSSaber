//! Walls (obstacles): boxes that fly in like notes. The player's head must stay out of them.
//!
//! Across the lanes a wall covers `width` lanes from its lane's left edge. Up and down it covers
//! `height` wall units from its layer, where unit 0 is the floor and each unit is [`WALL_UNIT`]
//! high, so a full-height wall (layer 0, height 5) runs from the floor to 3.25 m and a crouch
//! wall (layer 2, height 3) starts at 1.3 m. Along the flight axis its front edge reaches the
//! hit plane at its beat and its back edge `duration` later.

use godot::builtin::Vector3;

use super::grid::{fly_in, fly_in_seconds, lane_x, HIT_Z, LANE_SPACING};
use crate::maps::model::Wall;

/// Height of one wall layer unit (m). Player-height scaling comes with the M6 settings.
pub const WALL_UNIT: f32 = 0.65;
/// A wall is gone once its back edge is this far behind the player.
pub const DESPAWN_Z: f32 = 1.0;

/// A wall's fixed cross-section (m) plus the timing that moves it along z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallBox {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    /// Seconds when the front and back edges reach the hit plane.
    pub start: f64,
    pub end: f64,
    pub njs: f32,
    pub half_jump_seconds: f64,
}

impl WallBox {
    /// Box for map wall `w`, with its front and back edges due at `start` and `end` (s).
    pub fn new(w: &Wall, start: f64, end: f64, njs: f64, half_jump_seconds: f64) -> Self {
        let x0 = lane_x(w.lane) - LANE_SPACING * 0.5;
        Self {
            x0,
            x1: x0 + w.width as f32 * LANE_SPACING,
            y0: w.layer as f32 * WALL_UNIT,
            y1: (w.layer + w.height) as f32 * WALL_UNIT,
            start,
            end,
            njs: njs as f32,
            half_jump_seconds,
        }
    }

    /// Appears (front edge at the far end of the jump) at this time.
    pub fn spawn_time(&self) -> f64 {
        self.start - self.half_jump_seconds
    }

    /// On screen from here: it flies in out of the distance like a note ([`fly_in`]).
    pub fn appear_time(&self) -> f64 {
        self.spawn_time() - fly_in_seconds(self.half_jump_seconds)
    }

    /// Where it's drawn at `t`, as a shift (m) from [`Self::bounds`]: back down the track and a
    /// little low while it flies in, zero from its spawn time on. (Only the look: it's far beyond
    /// reach until then anyway.)
    pub fn fly_offset(&self, t: f64) -> Vector3 {
        let secs = fly_in_seconds(self.half_jump_seconds);
        if t >= self.spawn_time() || secs <= 0.0 {
            return Vector3::ZERO;
        }
        let u = ((t - self.appear_time()) / secs) as f32;
        let (back, f) = fly_in(u, self.njs, secs as f32);
        let drop = 0.4 * (1.0 - f) * (1.0 - f); // m below its track, fading out
        Vector3::new(0.0, -drop, -back)
    }

    /// (back, front) z of the box at time `t`; the front is the edge nearer the player.
    pub fn z_range(&self, t: f64) -> (f32, f32) {
        // Each edge moves at NJS and is at HIT_Z at its own time.
        let z = |edge: f64| HIT_Z + self.njs * (t - edge) as f32;
        (z(self.end), z(self.start))
    }

    /// On screen: flying in or later, and its back edge not yet past [`DESPAWN_Z`].
    pub fn is_visible(&self, t: f64) -> bool {
        t >= self.appear_time() && self.z_range(t).0 < DESPAWN_Z
    }

    /// Centre and size of the box at time `t`.
    pub fn bounds(&self, t: f64) -> (Vector3, Vector3) {
        let (z0, z1) = self.z_range(t);
        let lo = Vector3::new(self.x0, self.y0, z0);
        let hi = Vector3::new(self.x1, self.y1, z1);
        ((lo + hi) * 0.5, hi - lo)
    }

    /// Is a sphere of `radius` around `p` inside the box at time `t`?
    pub fn contains(&self, p: Vector3, radius: f32, t: f64) -> bool {
        let (z0, z1) = self.z_range(t);
        let in_x = p.x > self.x0 - radius && p.x < self.x1 + radius;
        let in_y = p.y > self.y0 - radius && p.y < self.y1 + radius;
        let in_z = p.z > z0 - radius && p.z < z1 + radius;
        in_x && in_y && in_z
    }

    /// Does the box cover point (`x`, `y`) of the plane at depth `z`, at any moment in [`t0`, `t1`]?
    pub fn covers_during(&self, x: f32, y: f32, z: f32, radius: f32, t0: f64, t1: f64) -> bool {
        // The box passes depth z between the front edge arriving and the back edge leaving.
        let arrive = self.start + ((z - radius - HIT_Z) / self.njs.max(0.1)) as f64;
        let leave = self.end + ((z + radius - HIT_Z) / self.njs.max(0.1)) as f64;
        let overlaps_window = arrive <= t1 && leave >= t0;
        let in_x = x > self.x0 - radius && x < self.x1 + radius;
        let in_y = y > self.y0 - radius && y < self.y1 + radius;
        overlaps_window && in_x && in_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wall due 10.0-10.5 s at NJS 10 with a 1 s half jump.
    fn wall(lane: i32, layer: i32, width: i32, height: i32) -> WallBox {
        let w = Wall { beat: 0.0, duration: 1.0, lane, layer, width, height };
        WallBox::new(&w, 10.0, 10.5, 10.0, 1.0)
    }

    #[test]
    fn full_and_crouch_walls() {
        let full = wall(0, 0, 1, 5);
        assert!((full.x0 + 1.2).abs() < 1e-5 && (full.x1 + 0.6).abs() < 1e-5);
        assert_eq!((full.y0, full.y1), (0.0, 5.0 * WALL_UNIT));
        let duck = wall(0, 2, 4, 3);
        assert!((duck.x1 - 1.2).abs() < 1e-5);
        assert!(duck.y0 > 1.2 && duck.y0 < 1.45, "crouch walls start above the shoulders");
    }

    #[test]
    fn head_inside_while_the_wall_passes() {
        let duck = wall(0, 2, 4, 3);
        let standing = Vector3::new(0.0, 1.7, 0.0);
        let crouched = Vector3::new(0.0, 1.0, 0.0);
        // Front edge reaches the head (0.6 m past the hit plane at 10 m/s) at 10.06 s.
        assert!(!duck.contains(standing, 0.05, 10.0));
        assert!(duck.contains(standing, 0.05, 10.1));
        assert!(duck.contains(standing, 0.05, 10.5));
        assert!(!duck.contains(standing, 0.05, 10.6));
        assert!(!duck.contains(crouched, 0.05, 10.3));
        assert!(duck.covers_during(0.0, 1.7, 0.0, 0.05, 9.9, 10.1));
        assert!(!duck.covers_during(0.0, 1.7, 0.0, 0.05, 10.7, 11.0));
        assert!(!duck.covers_during(0.0, 1.0, 0.0, 0.05, 10.0, 11.0));
    }

    #[test]
    fn side_wall_misses_a_centred_head() {
        let left = wall(0, 0, 1, 5);
        assert!(!left.contains(Vector3::new(0.0, 1.7, 0.0), 0.05, 10.2));
        assert!(left.contains(Vector3::new(-0.8, 1.7, 0.0), 0.05, 10.2));
    }

    #[test]
    fn visible_from_spawn_until_behind_the_player() {
        let w = wall(1, 0, 1, 5);
        let appear = w.appear_time();
        assert!(appear < 9.0);
        assert!(!w.is_visible(appear - 0.01));
        assert!(w.is_visible(appear));
        // Flying in: drawn further back, then exactly on its path from the spawn time.
        assert!(w.fly_offset(appear).z < -30.0);
        assert_eq!(w.fly_offset(9.0), Vector3::ZERO);
        assert!(w.is_visible(10.6));
        // Back edge passes DESPAWN_Z at 10.5 + 1.6 / 10 s.
        assert!(!w.is_visible(10.67));
        let (c, size) = w.bounds(10.0);
        assert!((size.z - 5.0).abs() < 1e-4 && (c.z - (HIT_Z - 2.5)).abs() < 1e-4);
    }
}
