//! Small geometry helpers for saber contact tests.

use godot::builtin::Vector3;

/// Closest points between segments `p1→q1` and `p2→q2`.
/// Returns `(s, t, distance²)` where `s`, `t` ∈ [0, 1] are the parameters on each segment.
/// (Ericson, *Real-Time Collision Detection*, §5.1.9.)
pub fn closest_segments(p1: Vector3, q1: Vector3, p2: Vector3, q2: Vector3) -> (f32, f32, f32) {
    const EPS: f32 = 1e-9;
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);

    let (s, t) = if a <= EPS && e <= EPS {
        // Both segments are points.
        (0.0, 0.0)
    } else if a <= EPS {
        // First segment is a point.
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= EPS {
            // Second segment is a point.
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            // General case; denom == 0 means parallel, so any s works and 0 is picked.
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom > EPS { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let mut t = (b * s + f) / e;
            // If t fell outside the second segment, clamp it and recompute s.
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let c1 = p1 + d1 * s;
    let c2 = p2 + d2 * t;
    (s, t, (c1 - c2).length_squared())
}

/// Does segment `p0→p1` (in the box's local space) intersect the box centred at the
/// origin with the given half extents? Returns the entry parameter `t` ∈ [0, 1].
pub fn segment_hits_box(p0: Vector3, p1: Vector3, half: Vector3) -> Option<f32> {
    // Slab test: intersect the segment's parameter range with each axis slab.
    let d = p1 - p0;
    let (mut t_min, mut t_max) = (0.0_f32, 1.0_f32);
    for (o, dir, h) in [(p0.x, d.x, half.x), (p0.y, d.y, half.y), (p0.z, d.z, half.z)] {
        if dir.abs() < 1e-9 {
            // Parallel to this slab: must already be inside it.
            if o < -h || o > h {
                return None;
            }
        } else {
            let inv = 1.0 / dir;
            let (mut t0, mut t1) = ((-h - o) * inv, (h - o) * inv);
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some(t_min)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shorthand for `Vector3::new`.
    fn v(x: f32, y: f32, z: f32) -> Vector3 {
        Vector3::new(x, y, z)
    }

    #[test]
    fn crossing_segments_touch() {
        let (s, t, d2) = closest_segments(v(-1., 0., 0.), v(1., 0., 0.), v(0., -1., 0.), v(0., 1., 0.));
        assert!((s - 0.5).abs() < 1e-6 && (t - 0.5).abs() < 1e-6);
        assert!(d2 < 1e-9);
    }

    #[test]
    fn skew_segments_distance() {
        let (_, _, d2) = closest_segments(v(-1., 0., 0.), v(1., 0., 0.), v(0., -1., 0.3), v(0., 1., 0.3));
        assert!((d2.sqrt() - 0.3).abs() < 1e-5);
    }

    #[test]
    fn parallel_segments_distance() {
        let (_, _, d2) = closest_segments(v(0., 0., 0.), v(1., 0., 0.), v(0.5, 0.2, 0.), v(2., 0.2, 0.));
        assert!((d2.sqrt() - 0.2).abs() < 1e-5);
    }

    #[test]
    fn endpoint_clamping() {
        // Second segment lies beyond the end of the first.
        let (s, _, d2) = closest_segments(v(0., 0., 0.), v(1., 0., 0.), v(2., -1., 0.), v(2., 1., 0.));
        assert_eq!(s, 1.0);
        assert!((d2.sqrt() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn degenerate_points() {
        let (_, _, d2) = closest_segments(v(0., 0., 0.), v(0., 0., 0.), v(3., 4., 0.), v(3., 4., 0.));
        assert!((d2 - 25.0).abs() < 1e-4);
    }

    #[test]
    fn segment_through_box() {
        let half = v(0.25, 0.25, 0.25);
        let t = segment_hits_box(v(-1., 0., 0.), v(1., 0., 0.), half).unwrap();
        assert!((t - 0.375).abs() < 1e-6);
    }

    #[test]
    fn segment_starting_inside_box() {
        let half = v(0.25, 0.25, 0.25);
        assert_eq!(segment_hits_box(v(0., 0., 0.), v(0., 2., 0.), half), Some(0.0));
    }

    #[test]
    fn segment_missing_box() {
        let half = v(0.25, 0.25, 0.25);
        assert_eq!(segment_hits_box(v(-1., 0.5, 0.), v(1., 0.5, 0.), half), None);
        assert_eq!(segment_hits_box(v(-1., 0., 0.), v(-0.5, 0., 0.), half), None);
        // Axis-parallel, outside on another axis.
        assert_eq!(segment_hits_box(v(0.3, -1., 0.), v(0.3, 1., 0.), half), None);
    }
}
