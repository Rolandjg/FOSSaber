//! The Jell-O soft-body (M8, plan §4 phase C): two springs per object, played back by the
//! jelly vertex shader (`res://assets/shaders/jelly.gdshaderinc`).
//!
//! - **Sway** (a [`Spring3`]): how far the outer parts of the jelly lag behind its core, in the
//!   object's own space (m). Accelerating the object pushes it (inertia), and so do kicks. The
//!   shader moves each vertex by `sway × (r / 0.3 m)²`, so the middle stays put and the corners
//!   swing.
//! - **Dent** (a [`Spring1`]): a push into the surface around one impact point (m, positive =
//!   in), such as the blade's exit on a cut face. The shader moves the vertices within ~15 cm
//!   of the point along the radial direction.
//!
//! Both also drive a small surface ripple in the shader, scaled by how much is going on.
//! Everything is CPU-side state of a few floats per object, so it costs nothing to pool.

use godot::builtin::{Vector3, Vector4};

use crate::gameplay::spring::{Spring1, Spring3, SpringParams};

/// The largest sway the shader is given (m), so a frame hitch can't tear a cube apart.
pub const MAX_SWAY: f32 = 0.07;
/// The deepest dent the shader is given (m).
pub const MAX_DENT: f32 = 0.06;

/// How a kind of jelly moves.
#[derive(Clone, Copy, Debug)]
pub struct JellyTune {
    pub sway: SpringParams,
    pub dent: SpringParams,
    /// How strongly the object's acceleration pushes the sway (1 = like a free mass).
    pub inertia: f32,
}

/// Whole cubes in flight: firm, so they read clearly, but they jiggle as they land on their row.
pub const NOTE_JELLY: JellyTune = JellyTune {
    sway: SpringParams { frequency_hz: 4.5, damping_ratio: 0.18 },
    dent: SpringParams { frequency_hz: 7.0, damping_ratio: 0.2 },
    inertia: 3.0,
};

/// Cut halves: softer and slower to settle, the main show.
pub const HALF_JELLY: JellyTune = JellyTune {
    sway: SpringParams { frequency_hz: 5.5, damping_ratio: 0.12 },
    dent: SpringParams { frequency_hz: 8.0, damping_ratio: 0.15 },
    inertia: 1.0,
};

/// Per-object wobble state: sway spring, dent spring and the dent's centre.
#[derive(Clone, Copy, Debug, Default)]
pub struct JellyBody {
    sway: Spring3,
    dent: Spring1,
    /// Where the dent is centred (object space).
    impact: Vector3,
}

impl JellyBody {
    /// Back to rest, dent centre at the origin.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Fling the outer parts with velocity `dv` (m/s, object space).
    pub fn kick(&mut self, dv: Vector3) {
        self.sway.kick(dv);
    }

    /// Hit the surface at `at` (object space) moving inward at `speed` (m/s; negative pulls out).
    pub fn poke(&mut self, at: Vector3, speed: f32) {
        self.impact = at;
        self.dent.kick(speed);
    }

    /// Advance by `dt` while the object accelerates at `accel` (object space, m/s²).
    pub fn step(&mut self, dt: f32, accel: Vector3, tune: &JellyTune) {
        if dt <= 0.0 {
            return;
        }
        // Outer parts lag behind, so they feel the opposite of the object's acceleration.
        let force = -accel * tune.inertia;
        // Skip stepping settled springs with nothing pushing them.
        if force != Vector3::ZERO || !self.sway.is_settled() {
            self.sway.step_driven(dt, tune.sway, force);
        }
        if !self.dent.is_settled() {
            self.dent.step(dt, tune.dent);
        }
    }

    /// True once both springs are at rest (the shader parameters can stay at zero).
    pub fn is_settled(&self) -> bool {
        self.sway.is_settled() && self.dent.is_settled()
    }

    /// `jelly_sway`, clamped.
    pub fn sway(&self) -> Vector3 {
        let s = self.sway.x;
        let len = s.length();
        if len > MAX_SWAY { s * (MAX_SWAY / len) } else { s }
    }

    /// `jelly_dent`: the impact point and the dent depth, clamped.
    pub fn dent(&self) -> Vector4 {
        let p = self.impact;
        Vector4::new(p.x, p.y, p.z, self.dent.x.clamp(-MAX_DENT, MAX_DENT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps `b` at 90 Hz for `secs` seconds.
    fn run(b: &mut JellyBody, secs: f32, accel: Vector3, tune: &JellyTune) {
        for _ in 0..(secs * 90.0) as usize {
            b.step(1.0 / 90.0, accel, tune);
        }
    }

    #[test]
    fn starts_and_ends_at_rest() {
        let mut b = JellyBody::default();
        assert!(b.is_settled());
        assert_eq!(b.sway(), Vector3::ZERO);
        b.kick(Vector3::new(0.3, -0.2, 0.0));
        b.poke(Vector3::new(0.0, 0.0, 0.1), 0.4);
        assert!(!b.is_settled());
        run(&mut b, 0.03, Vector3::ZERO, &HALF_JELLY);
        // A quarter swing in: pushed the way it was kicked.
        assert!(b.sway().x > 0.001 && b.sway().y < -0.001, "{:?}", b.sway());
        assert!(b.dent().w > 0.001, "{:?}", b.dent());
        run(&mut b, 6.0, Vector3::ZERO, &HALF_JELLY);
        assert!(b.is_settled(), "{b:?}");
        assert_eq!(b.dent().z, 0.1, "the impact point stays where it was");
    }

    #[test]
    fn jelly_lags_behind_acceleration() {
        // Braking while flying up (the rise to a higher row): the top keeps going up.
        let mut b = JellyBody::default();
        run(&mut b, 3.0, Vector3::new(0.0, -6.0, 0.0), &NOTE_JELLY);
        assert!(b.sway().y > 0.005, "{:?}", b.sway());
        assert!(b.sway().y < MAX_SWAY);
        // Once the push stops it swings back past the middle before settling.
        let mut crossed = false;
        for _ in 0..90 {
            b.step(1.0 / 90.0, Vector3::ZERO, &NOTE_JELLY);
            crossed |= b.sway().y < 0.0;
        }
        assert!(crossed);
    }

    #[test]
    fn output_is_clamped() {
        let mut b = JellyBody::default();
        b.kick(Vector3::new(50.0, 0.0, 0.0));
        b.poke(Vector3::ZERO, -50.0);
        b.step(1.0 / 72.0, Vector3::ZERO, &HALF_JELLY);
        assert!((b.sway().length() - MAX_SWAY).abs() < 1e-6);
        assert_eq!(b.dent().w, -MAX_DENT);
    }

    #[test]
    fn paused_time_changes_nothing() {
        let mut b = JellyBody::default();
        b.kick(Vector3::UP);
        b.step(0.0, Vector3::new(0.0, 100.0, 0.0), &NOTE_JELLY);
        assert_eq!(b.sway(), Vector3::ZERO);
    }
}
