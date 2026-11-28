//! Turns tracked hand joints into a saber "grip" pose, so you can play with bare hands.
//!
//! Only joint **positions** are used, so the result doesn't depend on runtime-specific
//! joint orientation conventions. The knuckle positions don't move when the fingers
//! curl, so the pose stays stable whether the hand is open or a fist.
//!
//! Output frame (same as a controller grip pose): the blade points along **-Z**, out of
//! the thumb/index side of the fist, and **+Y** points out of the back of the hand.

use godot::builtin::{Basis, Transform3D, Vector3};

#[derive(Clone, Copy, Debug)]
/// World-space positions of the hand joints the grip pose is built from.
pub struct HandJoints {
    pub palm: Vector3,
    pub wrist: Vector3,
    /// Index finger knuckle (proximal phalanx joint).
    pub index_knuckle: Vector3,
    /// Pinky knuckle (proximal phalanx joint).
    pub pinky_knuckle: Vector3,
}

/// Where the virtual handle sits: this far from the palm joint towards the palm side.
const GRIP_DEPTH: f32 = 0.025;

/// Builds the grip pose for one hand; `None` if the joints are degenerate.
/// `tilt` (radians) leans the blade from straight out of the fist towards the fingers.
pub fn grip_from_joints(j: &HandJoints, is_right: bool, tilt: f32) -> Option<Transform3D> {
    let knuckles = (j.index_knuckle + j.pinky_knuckle) * 0.5;
    let forward = (knuckles - j.wrist).try_normalized()?;
    let across = j.index_knuckle - j.pinky_knuckle;
    // Pinky → index, made perpendicular to the fingers.
    let across = (across - forward * across.dot(forward)).try_normalized()?;
    // Out of the back of the hand. (across × forward) flips with handedness.
    let sign = if is_right { -1.0 } else { 1.0 };
    let back = across.cross(forward) * sign;

    let blade = across * tilt.cos() + forward * tilt.sin();
    let z = -blade;
    let y = back; // already perpendicular to both across and forward
    let x = y.cross(z);
    let origin = j.palm - back * GRIP_DEPTH;
    Some(Transform3D::new(Basis::from_cols(x, y, z), origin))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand held palm-down, fingers pointing at -Z, at the origin.
    fn palm_down(is_right: bool) -> HandJoints {
        // Index is on the thumb side: left for the right hand, right for the left hand.
        let s = if is_right { -1.0 } else { 1.0 };
        HandJoints {
            palm: Vector3::new(0.0, 0.0, -0.05),
            wrist: Vector3::new(0.0, 0.0, 0.0),
            index_knuckle: Vector3::new(0.035 * s, 0.0, -0.09),
            pinky_knuckle: Vector3::new(-0.035 * s, 0.0, -0.08),
        }
    }

    /// Vectors equal within 0.1 mm.
    fn approx(a: Vector3, b: Vector3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn left_hand_blade_points_out_of_thumb_side() {
        let t = grip_from_joints(&palm_down(false), false, 0.0).unwrap();
        let [_, y, z] = t.basis.to_cols();
        assert!(approx(-z, Vector3::new(1.0, 0.0, 0.0)), "blade {:?}", -z);
        assert!(approx(y, Vector3::UP), "back of hand {y:?}");
    }

    #[test]
    fn right_hand_blade_points_out_of_thumb_side() {
        let t = grip_from_joints(&palm_down(true), true, 0.0).unwrap();
        let [_, y, z] = t.basis.to_cols();
        assert!(approx(-z, Vector3::new(-1.0, 0.0, 0.0)), "blade {:?}", -z);
        assert!(approx(y, Vector3::UP), "back of hand {y:?}");
        // The handle sits under the palm (palm side is down when palm-down).
        assert!(t.origin.y < 0.0);
    }

    #[test]
    fn tilt_leans_blade_towards_fingers() {
        let t = grip_from_joints(&palm_down(true), true, 30f32.to_radians()).unwrap();
        let blade = -t.basis.col_c();
        assert!(blade.z < -0.49 && blade.x < -0.86, "{blade:?}");
    }

    #[test]
    fn basis_is_orthonormal_right_handed() {
        for right in [false, true] {
            let t = grip_from_joints(&palm_down(right), right, 0.4).unwrap();
            assert!((t.basis.determinant() - 1.0).abs() < 1e-4);
            for c in t.basis.to_cols() {
                assert!((c.length() - 1.0).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn degenerate_joints_rejected() {
        let p = Vector3::new(0.1, 1.0, 0.0);
        let j = HandJoints { palm: p, wrist: p, index_knuckle: p, pinky_knuckle: p };
        assert!(grip_from_joints(&j, true, 0.0).is_none());
    }
}
