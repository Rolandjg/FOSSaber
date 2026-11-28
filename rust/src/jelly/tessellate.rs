//! Split triangles into smaller ones, so the jelly vertex shader has vertices to bend.
//! A cut half is only a handful of big polygons; without this its faces would stay flat.

use godot::builtin::Vector3;

/// Split `tri` into `n²` triangles on a regular barycentric grid, keeping its winding.
pub fn subdivide(tri: [Vector3; 3], n: usize, out: &mut Vec<[Vector3; 3]>) {
    let n = n.max(1);
    let [a, b, c] = tri;
    // Grid steps along the two edges leaving `a`.
    let u = (b - a) / n as f32;
    let v = (c - a) / n as f32;
    let p = |i: usize, j: usize| a + u * i as f32 + v * j as f32;
    for j in 0..n {
        for i in 0..(n - j) {
            // Upright cell triangle, then the inverted one beside it (absent at the row's end).
            out.push([p(i, j), p(i + 1, j), p(i, j + 1)]);
            if i + j + 1 < n {
                out.push([p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)]);
            }
        }
    }
}

/// How many pieces each edge of `tri` is cut into so no edge is much longer than `max_edge`.
pub fn divisions(tri: [Vector3; 3], max_edge: f32, cap: usize) -> usize {
    let [a, b, c] = tri;
    let ab = (b - a).length();
    let bc = (c - b).length();
    let ca = (a - c).length();
    let longest = ab.max(bc).max(ca);
    ((longest / max_edge).ceil() as usize).clamp(1, cap.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Normal scaled by area (half the edge cross product).
    fn area_normal(t: &[Vector3; 3]) -> Vector3 {
        (t[1] - t[0]).cross(t[2] - t[0]) * 0.5
    }

    #[test]
    fn keeps_area_and_winding() {
        let tri = [Vector3::new(0.0, 0.0, 0.0), Vector3::new(0.4, 0.0, 0.1), Vector3::new(0.1, 0.3, -0.2)];
        let whole = area_normal(&tri);
        for n in 1..=4 {
            let mut out = Vec::new();
            subdivide(tri, n, &mut out);
            assert_eq!(out.len(), n * n);
            let sum = out.iter().fold(Vector3::ZERO, |s, t| s + area_normal(t));
            assert!((sum - whole).length() < 1e-6, "n = {n}");
            for t in &out {
                assert!(area_normal(t).dot(whole) > 0.0, "a flipped triangle at n = {n}");
            }
        }
    }

    #[test]
    fn divisions_follow_the_longest_edge() {
        let tri = [Vector3::ZERO, Vector3::new(0.4, 0.0, 0.0), Vector3::new(0.0, 0.1, 0.0)];
        assert_eq!(divisions(tri, 0.1, 8), 5); // the hypotenuse is 0.41 m
        assert_eq!(divisions(tri, 0.1, 3), 3);
        assert_eq!(divisions(tri, 1.0, 3), 1);
    }
}
