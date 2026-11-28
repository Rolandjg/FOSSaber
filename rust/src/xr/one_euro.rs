//! One Euro filter (Casiez et al., 2012): smooths jitter when still and stays
//! responsive when moving fast. Used on hand-tracked saber poses, whose jitter would
//! otherwise be amplified a metre out at the blade tip.

use godot::builtin::{Quaternion, Transform3D, Vector3, Basis};

#[derive(Clone, Copy, Debug)]
/// Tuning for one One Euro filter.
pub struct OneEuroParams {
    /// Cutoff (Hz) at rest: lower = smoother but laggier when slow.
    pub min_cutoff: f32,
    /// How fast the cutoff rises with speed: higher = less lag on fast swings.
    pub beta: f32,
    /// Cutoff for the derivative estimate.
    pub d_cutoff: f32,
}

/// Exponential smoothing factor for a low-pass at `cutoff` Hz over a `dt` s step.
fn alpha(cutoff: f32, dt: f32) -> f32 {
    let tau = 1.0 / (std::f32::consts::TAU * cutoff);
    1.0 / (1.0 + tau / dt)
}

/// One Euro filter over an N-component vector; speed is the vector norm of its derivative.
#[derive(Clone, Debug)]
pub struct OneEuro<const N: usize> {
    pub params: OneEuroParams,
    x: Option<[f32; N]>,
    dx: [f32; N],
}

impl<const N: usize> OneEuro<N> {
    /// Empty filter; the first sample passes straight through.
    pub fn new(params: OneEuroParams) -> Self {
        Self { params, x: None, dx: [0.0; N] }
    }

    pub fn reset(&mut self) {
        self.x = None;
        self.dx = [0.0; N];
    }

    /// Last filtered value, if any sample has been seen.
    pub fn last(&self) -> Option<[f32; N]> {
        self.x
    }

    /// Filters one sample taken `dt` s after the previous one. A non-positive `dt` restarts from `value`.
    pub fn filter(&mut self, value: [f32; N], dt: f32) -> [f32; N] {
        let Some(prev) = self.x.filter(|_| dt > 0.0) else {
            self.x = Some(value);
            return value;
        };
        let a_d = alpha(self.params.d_cutoff, dt);
        let mut speed2 = 0.0;
        for i in 0..N {
            let raw = (value[i] - prev[i]) / dt;
            self.dx[i] += a_d * (raw - self.dx[i]);
            speed2 += self.dx[i] * self.dx[i];
        }
        let cutoff = self.params.min_cutoff + self.params.beta * speed2.sqrt();
        let a = alpha(cutoff, dt);
        let mut out = prev;
        for i in 0..N {
            out[i] += a * (value[i] - prev[i]);
        }
        self.x = Some(out);
        out
    }
}

/// Filters a full rigid pose (position + rotation) with separate tuning for each.
#[derive(Clone, Debug)]
pub struct PoseFilter {
    pos: OneEuro<3>,
    rot: OneEuro<4>,
}

impl PoseFilter {
    /// Separate tuning for position and rotation.
    pub fn new(pos: OneEuroParams, rot: OneEuroParams) -> Self {
        Self { pos: OneEuro::new(pos), rot: OneEuro::new(rot) }
    }

    pub fn reset(&mut self) {
        self.pos.reset();
        self.rot.reset();
    }

    /// Filters one pose sample; rotation is filtered as a quaternion and renormalised.
    pub fn filter(&mut self, t: Transform3D, dt: f32) -> Transform3D {
        let o = t.origin;
        let p = self.pos.filter([o.x, o.y, o.z], dt);

        let mut q = t.basis.get_quaternion();
        // q and -q are the same rotation: stay in the previous hemisphere so the
        // component-wise filter never averages across the flip.
        if let Some([x, y, z, w]) = self.rot.last() {
            if Quaternion::new(x, y, z, w).dot(q) < 0.0 {
                q = -q;
            }
        }
        let [x, y, z, w] = self.rot.filter([q.x, q.y, q.z, q.w], dt);
        let q = Quaternion::new(x, y, z, w).normalized();
        Transform3D::new(Basis::from_quaternion(q), Vector3::new(p[0], p[1], p[2]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: OneEuroParams = OneEuroParams { min_cutoff: 1.0, beta: 1.0, d_cutoff: 1.0 };

    #[test]
    fn first_sample_passes_through() {
        let mut f = OneEuro::<1>::new(P);
        assert_eq!(f.filter([3.0], 0.01), [3.0]);
    }

    #[test]
    fn jitter_is_reduced_at_rest() {
        let mut f = OneEuro::<1>::new(P);
        let mut max_dev: f32 = 0.0;
        for i in 0..200 {
            let noisy = if i % 2 == 0 { 0.005 } else { -0.005 };
            let out = f.filter([noisy], 1.0 / 90.0)[0];
            if i > 20 {
                max_dev = max_dev.max(out.abs());
            }
        }
        assert!(max_dev < 0.002, "max deviation {max_dev}");
    }

    #[test]
    fn follows_fast_motion_with_little_lag() {
        let params = OneEuroParams { min_cutoff: 1.0, beta: 2.0, d_cutoff: 1.0 };
        let mut f = OneEuro::<1>::new(params);
        let dt = 1.0 / 90.0;
        let mut out = 0.0;
        let mut x = 0.0;
        for _ in 0..30 {
            x += 5.0 * dt; // 5 m/s swing
            out = f.filter([x], dt)[0];
        }
        assert!(x - out < 0.05, "lag {} m", x - out);
    }

    #[test]
    fn pose_filter_handles_quaternion_sign_flip() {
        let mut f = PoseFilter::new(P, P);
        let q = Quaternion::new(0.0, 0.7071068, 0.0, 0.7071068);
        let t = Transform3D::new(Basis::from_quaternion(q), Vector3::ZERO);
        let a = f.filter(t, 0.01);
        // Same rotation expressed with the opposite sign.
        let t2 = Transform3D::new(Basis::from_quaternion(-q), Vector3::ZERO);
        let b = f.filter(t2, 0.01);
        assert!(a.basis.get_quaternion().angle_to(b.basis.get_quaternion()) < 1e-3);
    }
}
