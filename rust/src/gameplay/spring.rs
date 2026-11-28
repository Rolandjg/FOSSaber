//! Damped springs: the state behind the jelly wobble ([`crate::jelly::body`]).

use godot::builtin::Vector3;

/// Spring tuning: natural frequency (Hz) and damping ratio (0 = forever, 1 = critical).
#[derive(Clone, Copy, Debug)]
pub struct SpringParams {
    pub frequency_hz: f32,
    pub damping_ratio: f32,
}

impl SpringParams {
    /// Stiffness k = w² and damping c = 2ζw, per unit mass.
    fn k_c(self) -> (f32, f32) {
        let w = std::f32::consts::TAU * self.frequency_hz;
        (w * w, 2.0 * self.damping_ratio * w)
    }
}

/// Max sub-step so stiff springs stay stable at 72 Hz or after a frame hitch.
const MAX_STEP: f32 = 1.0 / 240.0;

/// A unit-mass 3D spring: offset `x` from rest and velocity `v`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring3 {
    pub x: Vector3,
    pub v: Vector3,
}

impl Spring3 {
    /// Adds an instant velocity change.
    pub fn kick(&mut self, dv: Vector3) {
        self.v += dv;
    }

    /// Semi-implicit Euler towards rest (0), with an outside acceleration `force` pushing the mass.
    pub fn step_driven(&mut self, dt: f32, p: SpringParams, force: Vector3) {
        let (k, c) = p.k_c();
        // Equal sub-steps no longer than MAX_STEP.
        let n = (dt / MAX_STEP).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            self.v += (force - self.x * k - self.v * c) * h;
            self.x += self.v * h;
        }
    }

    /// True once both offset and velocity are negligible.
    pub fn is_settled(&self) -> bool {
        self.x.length_squared() < 1e-8 && self.v.length_squared() < 1e-6
    }
}

/// A one-dimensional [`Spring3`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring1 {
    pub x: f32,
    pub v: f32,
}

impl Spring1 {
    /// Adds an instant velocity change.
    pub fn kick(&mut self, dv: f32) {
        self.v += dv;
    }

    /// Semi-implicit Euler towards rest (0), sub-stepped like [`Spring3::step_driven`].
    pub fn step(&mut self, dt: f32, p: SpringParams) {
        let (k, c) = p.k_c();
        let n = (dt / MAX_STEP).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            self.v += (-self.x * k - self.v * c) * h;
            self.x += self.v * h;
        }
    }

    /// True once both offset and velocity are negligible.
    pub fn is_settled(&self) -> bool {
        self.x * self.x < 1e-8 && self.v * self.v < 1e-6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: SpringParams = SpringParams { frequency_hz: 5.0, damping_ratio: 0.2 };

    #[test]
    fn kicked_spring_oscillates_then_settles() {
        let mut s = Spring3::default();
        s.kick(Vector3::new(1.0, 0.0, 0.0));
        let mut crossed_negative = false;
        for _ in 0..90 {
            s.step_driven(1.0 / 90.0, P, Vector3::ZERO);
            crossed_negative |= s.x.x < 0.0;
        }
        assert!(crossed_negative, "under-damped spring should overshoot");
        for _ in 0..(90 * 4) {
            s.step_driven(1.0 / 90.0, P, Vector3::ZERO);
        }
        assert!(s.is_settled(), "{s:?}");
    }

    #[test]
    fn constant_force_holds_an_offset() {
        // A steady push settles where the spring balances it: x = F / k.
        let mut s = Spring3::default();
        let f = Vector3::new(0.0, 3.0, 0.0);
        for _ in 0..(90 * 6) {
            s.step_driven(1.0 / 90.0, P, f);
        }
        let k = (std::f32::consts::TAU * 5.0).powi(2);
        assert!((s.x.y - 3.0 / k).abs() < 1e-5, "{s:?}");
    }

    #[test]
    fn scalar_spring_matches_vector_spring() {
        let (mut a, mut b) = (Spring1::default(), Spring3::default());
        a.kick(0.7);
        b.kick(Vector3::new(0.7, 0.0, 0.0));
        for _ in 0..50 {
            a.step(1.0 / 72.0, P);
            b.step_driven(1.0 / 72.0, P, Vector3::ZERO);
            assert!((a.x - b.x.x).abs() < 1e-6);
        }
    }

    #[test]
    fn large_dt_stays_stable() {
        let mut s = Spring3 { x: Vector3::new(0.1, 0.0, 0.0), v: Vector3::ZERO };
        let stiff = SpringParams { frequency_hz: 12.0, damping_ratio: 0.3 };
        for _ in 0..20 {
            s.step_driven(0.25, stiff, Vector3::ZERO); // terrible frame times
            assert!(s.x.length() < 0.2, "{s:?}");
        }
    }
}
