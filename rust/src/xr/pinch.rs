//! Bare-hand menu pointing: a ray from an estimated shoulder out through the hand, and a pinch
//! (thumb tip to index tip) detector with hysteresis so a held pinch doesn't flicker.
//!
//! The ray goes through joints that barely move while pinching (the index knuckle and the
//! base of the thumb), so the ray doesn't jump as the fingers close.

use godot::builtin::{Transform3D, Vector3};

/// Thumb and index tips closer than this (m) start a pinch...
const PINCH_ON: f32 = 0.02;
/// ...and it lasts until they're this far apart again.
const PINCH_OFF: f32 = 0.035;
/// The shoulder, relative to the eyes: this far to the side and down (m).
const SHOULDER_SIDE: f32 = 0.18;
const SHOULDER_DOWN: f32 = 0.2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Pinch state with hysteresis.
pub struct Pinch {
    on: bool,
}

impl Pinch {
    /// Feed the thumb-tip to index-tip distance; returns whether the hand is pinching.
    pub fn update(&mut self, tip_distance: f32) -> bool {
        self.on = if self.on { tip_distance < PINCH_OFF } else { tip_distance < PINCH_ON };
        self.on
    }
}

/// Ray (origin, unit direction) in world space, from the head pose and two hand joints.
/// The ray starts at a point between the index knuckle and thumb base and points away from the shoulder.
pub fn aim_ray(head: Transform3D, is_right: bool, index_knuckle: Vector3, thumb_base: Vector3) -> Option<(Vector3, Vector3)> {
    let right = head.basis.col_a();
    let right = Vector3::new(right.x, 0.0, right.z).try_normalized()?;
    let side = if is_right { SHOULDER_SIDE } else { -SHOULDER_SIDE };
    let shoulder = head.origin + right * side - Vector3::UP * SHOULDER_DOWN;
    // 40% of the way from the index knuckle to the thumb base: roughly where the pinch closes.
    let point = index_knuckle.lerp(thumb_base, 0.4);
    let dir = (point - shoulder).try_normalized()?;
    Some((point, dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use godot::builtin::Basis;

    #[test]
    fn pinch_has_hysteresis() {
        let mut p = Pinch::default();
        assert!(!p.update(0.03));
        assert!(p.update(0.015));
        assert!(p.update(0.03), "still held between the thresholds");
        assert!(!p.update(0.04));
        assert!(!p.update(0.03), "needs to come under the on threshold again");
    }

    #[test]
    fn ray_points_forward_from_a_hand_held_out() {
        let head = Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, 1.7, 0.0));
        // Right hand held out in front at chest height.
        let (o, d) = aim_ray(head, true, Vector3::new(0.2, 1.4, -0.45), Vector3::new(0.17, 1.38, -0.38)).unwrap();
        assert!(o.z < -0.3);
        assert!(d.z < -0.9, "{d:?}");
        assert!(d.x.abs() < 0.2 && d.y.abs() < 0.3, "{d:?}");
    }

    #[test]
    fn follows_head_yaw() {
        let head = Transform3D::new(Basis::from_axis_angle(Vector3::UP, std::f32::consts::FRAC_PI_2), Vector3::new(0.0, 1.7, 0.0));
        // Facing -X now; the right shoulder is towards -Z.
        let (_, d) = aim_ray(head, true, Vector3::new(-0.45, 1.4, -0.2), Vector3::new(-0.38, 1.38, -0.17)).unwrap();
        assert!(d.x < -0.9, "{d:?}");
    }
}
