//! Where notes live: the 4×3 grid, the hit plane, and each note's flight path.
//!
//! World layout: the player stands at the origin facing -Z; notes fly toward +Z.
//! A note crosses the hit plane (`HIT_Z`) exactly at its hit time.

use godot::builtin::Vector3;

use crate::maps::model::CutDirection;

/// Distance between lane centres (m).
pub const LANE_SPACING: f32 = 0.6;
/// Height of each layer's centre (m). Player-height scaling comes in M6.
pub const LAYER_Y: [f32; 3] = [0.85, 1.4, 1.9];
/// Notes reach this plane at their hit time: about where the middle of a blade meets them.
pub const HIT_Z: f32 = -0.6;
/// A note that gets this far (just past the player's front) without being cut is a miss.
pub const MISS_Z: f32 = 0.35;
/// Before its jump starts, everything flies in from this much further down the track (m), fast,
/// braking to the jump's own speed exactly as the jump begins, and rising out of the dark a
/// little below its starting height. It's the classic arrival: objects streak in out of the
/// distance and settle, they never fade or scale in where you can see them.
pub const FLY_IN_DISTANCE: f32 = 55.0;
/// …from this far below.
const FLY_IN_DROP: f32 = 0.55;
/// A cube arrives this much smaller and grows to full size by the time it lands on its track
/// (not much smaller: far down the track it should still read as a cube).
const FLY_IN_START_SCALE: f32 = 0.75;
/// A cube arrives turned a little off its final angle and settles by this far into its jump.
const SETTLE_AT: f32 = 0.42;

/// How long the fly-in takes for a jump of `half_jump_seconds`: long enough that the player sees
/// what's coming well before the jump starts.
pub fn fly_in_seconds(half_jump_seconds: f64) -> f64 {
    (half_jump_seconds * 0.8).clamp(0.4, 0.8)
}

/// During a fly-in of `secs` seconds, `u` (0..1) of the way through, for something that then
/// moves at `njs`: the distance (m) still to go before the jump's start, and how far along (0..1)
/// the fly-in is by distance. Fast at first, braking hard, and arriving at exactly `njs` so
/// there's no kink where the jump takes over.
pub fn fly_in(u: f32, njs: f32, secs: f32) -> (f32, f32) {
    let u = u.clamp(0.0, 1.0);
    // Blend of a cubic ease-out and a linear ramp, weighted so the end speed is exactly `njs`.
    let r = (njs * secs / FLY_IN_DISTANCE).clamp(0.0, 1.0);
    let f = (1.0 - r) * (1.0 - (1.0 - u).powi(3)) + r * u;
    (FLY_IN_DISTANCE * (1.0 - f), f)
}

/// Ease out with a small overshoot (0 → 1, briefly past 1 near the end).
fn ease_out_back(x: f32) -> f32 {
    const C1: f32 = 1.1;
    const C3: f32 = C1 + 1.0;
    let x = x.clamp(0.0, 1.0) - 1.0;
    1.0 + C3 * x * x * x + C1 * x * x
}

/// Lane centre x (m); lanes 0..3 are symmetric about 0.
pub fn lane_x(lane: i32) -> f32 {
    (lane as f32 - 1.5) * LANE_SPACING
}

/// Layer centre height (m); out-of-range layers clamp to the grid.
pub fn layer_y(layer: i32) -> f32 {
    LAYER_Y[layer.clamp(0, 2) as usize]
}

/// Roll (radians, counter-clockwise as the player sees it) that turns a note's local +Y
/// into its cut direction. Dot notes only use the angle offset.
pub fn note_roll(direction: CutDirection, angle_offset_deg: f32) -> f32 {
    let base = match direction.vector() {
        Some((x, y)) => (-x).atan2(y),
        None => 0.0,
    };
    base + angle_offset_deg.to_radians()
}

/// The world-space cut direction for a roll (local +Y rotated about +Z).
pub fn roll_to_direction(roll: f32) -> (f32, f32) {
    (-roll.sin(), roll.cos())
}

/// One note's flight: it flies in out of the distance ([`fly_in`]), then appears to "jump" one
/// half jump before its hit time: it rises from the bottom layer to its own while moving at NJS
/// straight toward the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotePath {
    pub hit_time: f64,
    pub half_jump_seconds: f64,
    pub njs: f32,
    pub x: f32,
    pub y: f32,
    pub start_y: f32,
    pub fly_seconds: f64,
}

impl NotePath {
    /// A path that lands at (`x`, `y`) on the hit plane: [`lane_x`]/[`layer_y`] for grid
    /// objects, anything in between for chain links and points along an arc.
    pub fn at(hit_time: f64, x: f32, y: f32, njs: f64, half_jump_seconds: f64) -> Self {
        Self {
            hit_time,
            half_jump_seconds,
            njs: njs as f32,
            x,
            y,
            start_y: LAYER_Y[0],
            fly_seconds: fly_in_seconds(half_jump_seconds),
        }
    }

    /// When it starts flying in (it's on screen from here).
    pub fn spawn_time(&self) -> f64 {
        self.jump_time() - self.fly_seconds
    }

    /// When the jump starts (the fly-in is over).
    pub fn jump_time(&self) -> f64 {
        self.hit_time - self.half_jump_seconds
    }

    /// 0 until the jump starts, 1 at the hit time (clamped).
    pub fn progress(&self, t: f64) -> f32 {
        if self.half_jump_seconds <= 0.0 {
            return 1.0;
        }
        ((t - self.jump_time()) / self.half_jump_seconds).clamp(0.0, 1.0) as f32
    }

    /// The fly-in's distance still to go and fraction done (0, 1 once it's over).
    fn fly(&self, t: f64) -> (f32, f32) {
        if t >= self.jump_time() || self.fly_seconds <= 0.0 {
            return (0.0, 1.0);
        }
        let u = ((t - self.spawn_time()) / self.fly_seconds) as f32;
        fly_in(u, self.njs, self.fly_seconds as f32)
    }

    /// Field-space position at song time `t`, fly-in included.
    pub fn position(&self, t: f64) -> Vector3 {
        let (back, f) = self.fly(t);
        if back <= 0.0 {
            return self.jump_position(t);
        }
        // Still flying in: sit `back` metres behind the jump start, dropped by a fading amount.
        let start = self.jump_position(self.jump_time());
        let drop = FLY_IN_DROP * (1.0 - f) * (1.0 - f);
        Vector3::new(start.x, start.y - drop, start.z - back)
    }

    /// Where the jump alone puts it (straight on at NJS, no fly-in): for things like arcs that
    /// are drawn as one long shape.
    pub fn jump_position(&self, t: f64) -> Vector3 {
        let z = HIT_Z + self.njs * (t - self.hit_time) as f32;
        let p = self.progress(t);
        // Quadratic ease-out from the bottom layer to the note's own.
        let rise = 1.0 - (1.0 - p) * (1.0 - p);
        Vector3::new(self.x, self.start_y + (self.y - self.start_y) * rise, z)
    }

    /// Visual scale: arriving a little small, full size by the time the jump starts.
    pub fn appear_scale(&self, t: f64) -> f32 {
        let (_, f) = self.fly(t);
        let smooth = f * f * (3.0 - 2.0 * f); // smoothstep
        FLY_IN_START_SCALE + (1.0 - FLY_IN_START_SCALE) * smooth
    }

    /// How much of the arrival tilt is left: 1 as it flies in, easing to 0 (with a small
    /// overshoot past it, so it settles rather than stops) by [`SETTLE_AT`] of the jump.
    pub fn settle(&self, t: f64) -> f32 {
        let span = self.fly_seconds + self.half_jump_seconds * SETTLE_AT as f64;
        if span <= 0.0 {
            return 0.0;
        }
        let x = ((t - self.spawn_time()) / span) as f32;
        1.0 - ease_out_back(x)
    }

    /// True once the note has flown past [`MISS_Z`].
    pub fn is_missed(&self, t: f64) -> bool {
        self.position(t).z > MISS_Z
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_layout() {
        assert!((lane_x(0) + 0.9).abs() < 1e-6);
        assert!((lane_x(3) - 0.9).abs() < 1e-6);
        assert_eq!(layer_y(-3), LAYER_Y[0]);
        assert_eq!(layer_y(9), LAYER_Y[2]);
    }

    #[test]
    fn roll_points_local_up_along_the_cut() {
        for d in [
            CutDirection::Up,
            CutDirection::Down,
            CutDirection::Left,
            CutDirection::Right,
            CutDirection::UpLeft,
            CutDirection::DownRight,
        ] {
            let (x, y) = d.vector().unwrap();
            let (rx, ry) = roll_to_direction(note_roll(d, 0.0));
            assert!((rx - x).abs() < 1e-5 && (ry - y).abs() < 1e-5, "{d:?}");
        }
        // Rotating Down 45° counter-clockwise points it down-right.
        let (x, y) = roll_to_direction(note_roll(CutDirection::Down, 45.0));
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert!((x - d).abs() < 1e-5 && (y + d).abs() < 1e-5);
    }

    #[test]
    fn path_lands_on_grid_at_hit_time() {
        let p = NotePath::at(10.0, lane_x(3), layer_y(2), 16.0, 1.0);
        assert_eq!(p.jump_time(), 9.0);
        assert!((p.spawn_time() - (9.0 - fly_in_seconds(1.0))).abs() < 1e-9);
        let at_jump = p.position(9.0);
        assert!((at_jump.z - (HIT_Z - 16.0)).abs() < 1e-4);
        assert!((at_jump.y - LAYER_Y[0]).abs() < 1e-6);
        let at_hit = p.position(10.0);
        assert!((at_hit - Vector3::new(0.9, LAYER_Y[2], HIT_Z)).length() < 1e-5);
        assert!(!p.is_missed(10.0));
        assert!(p.is_missed(10.1));
        assert!((p.appear_scale(p.spawn_time()) - FLY_IN_START_SCALE).abs() < 1e-6);
        assert_eq!(p.appear_scale(9.0), 1.0);
        assert!(p.settle(p.spawn_time()) > 0.99);
        assert!(p.settle(9.6).abs() < 1e-6);
    }

    #[test]
    fn fly_in_comes_from_far_and_hands_over_smoothly() {
        let p = NotePath::at(10.0, 0.3, layer_y(1), 14.0, 1.0);
        let start = p.position(p.spawn_time());
        assert!((start.z - (HIT_Z - 14.0 - FLY_IN_DISTANCE)).abs() < 1e-3, "{start:?}");
        assert!(start.y < LAYER_Y[0]);
        // Always moving toward the player, never jumping backwards.
        let mut last = start.z;
        let mut t = p.spawn_time();
        while t < 9.5 {
            t += 0.005;
            let z = p.position(t).z;
            assert!(z >= last, "{t}: {z} < {last}");
            last = z;
        }
        // The speed just before and after the jump starts matches (no kink).
        let h = 1e-3;
        let v_before = (p.position(9.0).z - p.position(9.0 - h).z) / h as f32;
        let v_after = (p.position(9.0 + h).z - p.position(9.0).z) / h as f32;
        assert!((v_before - v_after).abs() < 0.5, "{v_before} vs {v_after}");
    }
}
