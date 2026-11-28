//! Split a convex polyhedron by a plane into two convex pieces, each closed with a cap face.
//!
//! M3 cuts the plain note cube with the real saber plane; M8 builds the jelly look on top
//! (interior material on the caps, wobble on the pieces). Pure math, unit-tested.

use godot::builtin::Vector3;

/// Points closer to the plane than this count as on it.
const EPS: f32 = 1e-5;

/// A planar convex polygon, counter-clockwise when seen from outside the solid.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub points: Vec<Vector3>,
    /// True for faces made by a cut.
    pub cap: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Face {
    /// Outward unit normal (Newell's method).
    pub fn normal(&self) -> Vector3 {
        let mut n = Vector3::ZERO;
        for (i, a) in self.points.iter().enumerate() {
            let b = self.points[(i + 1) % self.points.len()];
            // Newell term for edge a -> b.
            n += Vector3::new((a.y - b.y) * (a.z + b.z), (a.z - b.z) * (a.x + b.x), (a.x - b.x) * (a.y + b.y));
        }
        n.normalized_or_zero()
    }

    /// Fan triangles in Godot's front-face winding (clockwise seen from outside).
    pub fn triangles(&self) -> impl Iterator<Item = [Vector3; 3]> + '_ {
        let p = &self.points;
        (1..p.len().saturating_sub(1)).map(move |i| [p[0], p[i + 1], p[i]])
    }
}

/// A closed convex solid as a list of faces.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Polyhedron {
    pub faces: Vec<Face>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Polyhedron {
    /// An axis-aligned box centred on the origin.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cuboid(half: Vector3) -> Self {
        let (x, y, z) = (half.x, half.y, half.z);
        // Builds a non-cap face from four (x, y, z) corners.
        let quad = |pts: [(f32, f32, f32); 4]| Face {
            points: pts.iter().map(|&(a, b, c)| Vector3::new(a, b, c)).collect(),
            cap: false,
        };
        Self {
            faces: vec![
                quad([(x, -y, -z), (x, y, -z), (x, y, z), (x, -y, z)]),     // +X
                quad([(-x, -y, -z), (-x, -y, z), (-x, y, z), (-x, y, -z)]), // -X
                quad([(-x, y, -z), (-x, y, z), (x, y, z), (x, y, -z)]),     // +Y
                quad([(-x, -y, -z), (x, -y, -z), (x, -y, z), (-x, -y, z)]), // -Y
                quad([(-x, -y, z), (x, -y, z), (x, y, z), (-x, y, z)]),     // +Z
                quad([(-x, -y, -z), (-x, y, -z), (x, y, -z), (x, -y, -z)]), // -Z
            ],
        }
    }

    /// Average of all face vertices: inside the solid, good enough as a pivot.
    pub fn centroid(&self) -> Vector3 {
        let mut sum = Vector3::ZERO;
        let mut n = 0;
        for f in &self.faces {
            for &p in &f.points {
                sum = sum + p;
                n += 1;
            }
        }
        if n == 0 { Vector3::ZERO } else { sum / n as f32 }
    }

    /// Enclosed volume (m³); positive for outward (counter-clockwise) faces.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn volume(&self) -> f32 {
        // Divergence theorem over counter-clockwise fans: Σ a·(b×c) / 6.
        self.faces
            .iter()
            .flat_map(|f| {
                let p = &f.points;
                (1..p.len().saturating_sub(1)).map(move |i| p[0].dot(p[i].cross(p[i + 1])))
            })
            .sum::<f32>()
            / 6.0
    }

    /// The same solid moved by `by`.
    pub fn translated(mut self, by: Vector3) -> Self {
        for f in &mut self.faces {
            for p in &mut f.points {
                *p += by;
            }
        }
        self
    }

    /// Split by the plane `normal · p = offset`. Returns `(front, back)`, where `front` is the
    /// side the normal points to, or `None` if the plane misses the solid.
    pub fn split(&self, normal: Vector3, offset: f32) -> Option<(Polyhedron, Polyhedron)> {
        let n = normal.try_normalized()?;
        let mut front = Polyhedron::default();
        let mut back = Polyhedron::default();
        // Points where faces meet the plane; they become the cap. Only the front pass records
        // them, since both passes find the same points.
        let mut cut_points = Vec::new();
        for face in &self.faces {
            let f = clip(&face.points, n, offset, 1.0, &mut cut_points);
            let b = clip(&face.points, n, offset, -1.0, &mut Vec::new());
            if f.len() >= 3 {
                front.faces.push(Face { points: f, cap: face.cap });
            }
            if b.len() >= 3 {
                back.faces.push(Face { points: b, cap: face.cap });
            }
        }
        let mut cap = order_around(dedup(cut_points), n);
        if front.faces.is_empty() || back.faces.is_empty() || cap.len() < 3 {
            return None;
        }
        // The back piece's cap faces +n; the front piece's faces -n.
        back.faces.push(Face { points: cap.clone(), cap: true });
        cap.reverse();
        front.faces.push(Face { points: cap, cap: true });
        Some((front, back))
    }
}

/// Keep the part of `poly` on `sign`'s side of the plane; record where it crosses the plane.
#[cfg_attr(not(test), allow(dead_code))]
fn clip(poly: &[Vector3], n: Vector3, d: f32, sign: f32, cut: &mut Vec<Vector3>) -> Vec<Vector3> {
    // Signed distance, flipped so the kept side is positive.
    let side = |p: Vector3| (n.dot(p) - d) * sign;
    let mut out = Vec::with_capacity(poly.len() + 2);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let sa = side(a);
        let sb = side(b);
        // Keep `a` if it is on the kept side or on the plane (then it is also a cut point).
        if sa >= -EPS {
            out.push(a);
            if sa <= EPS {
                cut.push(a);
            }
        }
        // Edge strictly crosses the plane: add the crossing point.
        let crosses = (sa > EPS && sb < -EPS) || (sa < -EPS && sb > EPS);
        if crosses {
            let p = a.lerp(b, sa / (sa - sb));
            out.push(p);
            cut.push(p);
        }
    }
    out
}

/// Drops points within 10·EPS of one already kept (first one wins).
#[cfg_attr(not(test), allow(dead_code))]
fn dedup(points: Vec<Vector3>) -> Vec<Vector3> {
    let mut out: Vec<Vector3> = Vec::with_capacity(points.len());
    for p in points {
        if !out.iter().any(|q| (*q - p).length_squared() < EPS * EPS * 100.0) {
            out.push(p);
        }
    }
    out
}

/// Sort coplanar points counter-clockwise around `n`.
#[cfg_attr(not(test), allow(dead_code))]
fn order_around(mut points: Vec<Vector3>, n: Vector3) -> Vec<Vector3> {
    if points.len() < 3 {
        return points;
    }
    let c = points.iter().fold(Vector3::ZERO, |s, &p| s + p) / points.len() as f32;
    // In-plane basis (u, v) with u × v along n; any axis not parallel to n seeds it.
    let helper = if n.x.abs() < 0.9 { Vector3::RIGHT } else { Vector3::UP };
    let u = n.cross(helper).normalized();
    let v = n.cross(u);
    let angle = |p: Vector3| (p - c).dot(v).atan2((p - c).dot(u));
    points.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
    points
}

/// A convex polyhedron stored as a flat contiguous list of counter-clockwise triangles.
/// Splitting into [`SplitScratch`] does zero per-face heap allocations.
#[derive(Debug, Clone, Default)]
pub struct TriHull {
    pub tris: Vec<[Vector3; 3]>,
}

/// Reusable buffers for [`TriHull::split`], kept on `NoteField` to avoid heap allocations on cuts.
#[derive(Default)]
pub struct SplitScratch {
    pub front_tris: Vec<[Vector3; 3]>,
    pub back_tris: Vec<[Vector3; 3]>,
    pub cap: Vec<Vector3>,
    cut_raw: Vec<Vector3>,
    cap_angles: Vec<(f32, Vector3)>,
}

impl TriHull {
    /// Split by `normal · p = offset` into `scratch` (`front_tris` on the `+normal` side,
    /// `back_tris` on the `-normal` side, and `cap` ordered CCW around `+normal`, i.e. the
    /// outward cap for the back piece; reverse it for the front piece). Returns the unit plane
    /// normal, or `None` if the plane misses the hull.
    pub fn split(&self, normal: Vector3, offset: f32, scratch: &mut SplitScratch) -> Option<Vector3> {
        let n = normal.try_normalized()?;
        scratch.front_tris.clear();
        scratch.back_tris.clear();
        scratch.cut_raw.clear();
        scratch.cap.clear();

        for &[a, b, c] in &self.tris {
            let da = n.dot(a) - offset;
            let db = n.dot(b) - offset;
            let dc = n.dot(c) - offset;

            let any_pos = da > EPS || db > EPS || dc > EPS;
            let any_neg = da < -EPS || db < -EPS || dc < -EPS;

            // Wholly in front (or flat on the plane): vertices on the plane feed the cap.
            if !any_neg {
                if any_pos {
                    scratch.front_tris.push([a, b, c]);
                }
                if da <= EPS {
                    scratch.cut_raw.push(a);
                }
                if db <= EPS {
                    scratch.cut_raw.push(b);
                }
                if dc <= EPS {
                    scratch.cut_raw.push(c);
                }
                continue;
            }
            // Wholly behind.
            if !any_pos {
                scratch.back_tris.push([a, b, c]);
                if da >= -EPS {
                    scratch.cut_raw.push(a);
                }
                if db >= -EPS {
                    scratch.cut_raw.push(b);
                }
                if dc >= -EPS {
                    scratch.cut_raw.push(c);
                }
                continue;
            }

            // Straddling triangle: clip into stack buffers for both sides. A clipped triangle
            // has at most 4 vertices, fanned into one or two triangles below.
            let pts = [a, b, c];
            let ds = [da, db, dc];
            let mut f_buf = [Vector3::ZERO; 4];
            let mut f_len = 0usize;
            let mut b_buf = [Vector3::ZERO; 4];
            let mut b_len = 0usize;

            for i in 0..3 {
                let j = (i + 1) % 3;
                let pa = pts[i];
                let pb = pts[j];
                let sa = ds[i];
                let sb = ds[j];
                if sa >= -EPS {
                    f_buf[f_len] = pa;
                    f_len += 1;
                    if sa <= EPS {
                        scratch.cut_raw.push(pa);
                    }
                }
                if sa <= EPS {
                    b_buf[b_len] = pa;
                    b_len += 1;
                }
                let crosses = (sa > EPS && sb < -EPS) || (sa < -EPS && sb > EPS);
                if crosses {
                    let p = pa.lerp(pb, sa / (sa - sb));
                    f_buf[f_len] = p;
                    f_len += 1;
                    b_buf[b_len] = p;
                    b_len += 1;
                    scratch.cut_raw.push(p);
                }
            }
            if f_len >= 3 {
                scratch.front_tris.push([f_buf[0], f_buf[1], f_buf[2]]);
                if f_len == 4 {
                    scratch.front_tris.push([f_buf[0], f_buf[2], f_buf[3]]);
                }
            }
            if b_len >= 3 {
                scratch.back_tris.push([b_buf[0], b_buf[1], b_buf[2]]);
                if b_len == 4 {
                    scratch.back_tris.push([b_buf[0], b_buf[2], b_buf[3]]);
                }
            }
        }

        if scratch.front_tris.is_empty() || scratch.back_tris.is_empty() {
            return None;
        }
        // Dedup cut points into scratch.cap.
        let tol2 = EPS * EPS * 100.0;
        for &p in &scratch.cut_raw {
            if !scratch.cap.iter().any(|q| (*q - p).length_squared() < tol2) {
                scratch.cap.push(p);
            }
        }
        if scratch.cap.len() < 3 {
            return None;
        }
        // Sort cap points CCW around +n (same basis as `order_around`).
        let c = scratch.cap.iter().fold(Vector3::ZERO, |s, &p| s + p) / scratch.cap.len() as f32;
        let helper = if n.x.abs() < 0.9 { Vector3::RIGHT } else { Vector3::UP };
        let u = n.cross(helper).normalized();
        let v = n.cross(u);
        scratch.cap_angles.clear();
        for &p in &scratch.cap {
            let d = p - c;
            scratch.cap_angles.push((d.dot(v).atan2(d.dot(u)), p));
        }
        scratch.cap_angles.sort_by(|a, b| a.0.total_cmp(&b.0));
        scratch.cap.clear();
        scratch.cap.extend(scratch.cap_angles.iter().map(|&(_, p)| p));
        Some(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Vector3 = Vector3::new(0.2, 0.2, 0.2);

    /// Asserts every face (and its fan triangles) faces away from the centroid.
    fn assert_outward(p: &Polyhedron) {
        let c = p.centroid();
        for f in &p.faces {
            let fc = f.points.iter().fold(Vector3::ZERO, |s, &q| s + q) / f.points.len() as f32;
            assert!(f.normal().dot(fc - c) > 0.0, "face normal points inward: {f:?}");
            // Godot front faces are clockwise: the raw triangle cross product points inward.
            for [a, b, t] in f.triangles() {
                assert!((b - a).cross(t - a).dot(f.normal()) < 0.0);
            }
        }
    }

    #[test]
    fn cuboid_is_closed_and_outward() {
        let b = Polyhedron::cuboid(HALF);
        assert_outward(&b);
        assert!((b.volume() - 0.064).abs() < 1e-6);
    }

    #[test]
    fn axis_aligned_split() {
        let (front, back) = Polyhedron::cuboid(HALF).split(Vector3::RIGHT, 0.05).unwrap();
        assert!((front.volume() - 0.4 * 0.4 * 0.15).abs() < 1e-5);
        assert!((back.volume() - 0.4 * 0.4 * 0.25).abs() < 1e-5);
        assert_outward(&front);
        assert_outward(&back);
        let cap = front.faces.iter().find(|f| f.cap).unwrap();
        assert_eq!(cap.points.len(), 4);
        assert!((cap.normal() + Vector3::RIGHT).length() < 1e-5);
    }

    #[test]
    fn diagonal_split_conserves_volume() {
        for (n, d) in [
            (Vector3::new(1.0, 1.0, 0.0), 0.0),
            (Vector3::new(1.0, -2.0, 0.3), 0.07),
            (Vector3::new(0.2, 0.9, -0.4), -0.1),
        ] {
            let (f, b) = Polyhedron::cuboid(HALF).split(n, d).unwrap();
            assert!((f.volume() + b.volume() - 0.064).abs() < 1e-5, "{n:?}");
            assert!(f.volume() > 0.0 && b.volume() > 0.0);
            assert_outward(&f);
            assert_outward(&b);
        }
        // Through the corner diagonal: a hexagonal cap.
        let (f, _) = Polyhedron::cuboid(HALF).split(Vector3::ONE, 0.0).unwrap();
        assert_eq!(f.faces.iter().find(|f| f.cap).unwrap().points.len(), 6);
    }

    #[test]
    fn pieces_can_be_split_again() {
        let (f, _) = Polyhedron::cuboid(HALF).split(Vector3::UP, 0.0).unwrap();
        let (a, b) = f.split(Vector3::RIGHT, 0.0).unwrap();
        assert!((a.volume() - 0.016).abs() < 1e-5 && (b.volume() - 0.016).abs() < 1e-5);
        assert_eq!(a.faces.iter().filter(|f| f.cap).count(), 2);
    }

    #[test]
    fn plane_outside_misses() {
        assert!(Polyhedron::cuboid(HALF).split(Vector3::UP, 0.5).is_none());
        assert!(Polyhedron::cuboid(HALF).split(Vector3::ZERO, 0.0).is_none());
    }

    #[test]
    fn translate_moves_pivot() {
        let b = Polyhedron::cuboid(HALF).translated(Vector3::new(1.0, 0.0, 0.0));
        assert!((b.centroid() - Vector3::new(1.0, 0.0, 0.0)).length() < 1e-6);
        assert!((b.volume() - 0.064).abs() < 1e-5);
    }
}
