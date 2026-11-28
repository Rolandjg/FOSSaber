//! Rounded jelly cubes: a box whose edges and corners are rounded off with radius `r`.
//!
//! Built from a grid on each face of the plain box: every grid point `p` is pulled onto the
//! rounded surface around the inner box `[-(half - r), half - r]` (`c` = `p` clamped to the
//! inner box, the surface point is `c + r·normalize(p - c)`). The grid lines in the bevels are
//! spaced so the rounded edge is cut into equal angles, and the flat middle of each face gets
//! a few lines of its own so the wobble shader has vertices to bend.
//!
//! The same surface comes out two ways:
//! - [`RoundedBox::mesh`]: an indexed grid with smooth normals, for drawing whole cubes;
//! - [`RoundedBox::polyhedron`]: the same shape as flat facets (a big quad per face, a strip
//!   per bevel step, triangles at the corners), for the slicer, so a cut half has exactly the
//!   rounded edges of the cube it came from. [`RoundedBox::normal_at`] gives its smooth
//!   normals back.
//!
//! **Squircle** ([`RoundedBox::with_power`]): the same grid pushed along the ray from the centre
//! onto the superellipsoid `Σ |p_i / half_i|^power = 1`. Its edges bow out and its faces dome
//! a little, so no line on it is quite straight (power 2 is a sphere, ∞ the plain box). The
//! rounded box only lays out the grid then, packing it toward the edges where the surface bends.
//! The slicer's version is all triangles, each quad split along the diagonal that folds outward,
//! so it stays convex.

use godot::builtin::Vector3;

use super::slicer::{Face, Polyhedron};

/// Shape parameters of a rounded box or squircle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedBox {
    /// Half extents of the plain box (m).
    pub half: Vector3,
    /// Edge rounding radius (m).
    pub radius: f32,
    /// Grid steps around each half of a rounded edge (45°).
    pub bevel_steps: usize,
    /// Squircle exponent (0: a plain rounded box).
    pub power: f32,
}

/// Grid steps across each face's middle in the squircle's slicer facets (its faces are domed).
#[cfg_attr(not(test), allow(dead_code))]
const SQUIRCLE_POLY_MIDDLE: usize = 4;

/// One face of the box: the outward axis and two tangent axes with `u × v = n`.
const FACES: [(Vector3, Vector3, Vector3); 6] = [
    (Vector3::RIGHT, Vector3::UP, Vector3::BACK),
    (Vector3::LEFT, Vector3::BACK, Vector3::UP),
    (Vector3::UP, Vector3::BACK, Vector3::RIGHT),
    (Vector3::DOWN, Vector3::RIGHT, Vector3::BACK),
    (Vector3::BACK, Vector3::RIGHT, Vector3::UP),
    (Vector3::FORWARD, Vector3::UP, Vector3::RIGHT),
];

/// Vertices, normals and triangle indices (Godot's clockwise front faces).
#[derive(Debug, Default)]
pub struct GridMesh {
    pub vertices: Vec<Vector3>,
    pub normals: Vec<Vector3>,
    pub indices: Vec<i32>,
}

impl RoundedBox {
    /// `radius` is capped so every face keeps a flat middle.
    pub fn new(half: Vector3, radius: f32, bevel_steps: usize) -> Self {
        let smallest = half.x.min(half.y).min(half.z);
        let radius = radius.clamp(0.0, smallest * 0.8);
        Self { half, radius, bevel_steps: bevel_steps.max(1), power: 0.0 }
    }

    /// Make it a squircle with this exponent (about 4–8; higher is boxier). 0 turns it off.
    pub fn with_power(mut self, power: f32) -> Self {
        self.power = if power > 0.0 { power.max(2.0) } else { 0.0 };
        self
    }

    /// True when [`Self::with_power`] turned the squircle on.
    fn is_squircle(&self) -> bool {
        self.power > 0.0
    }

    /// `p` moved along the ray from the centre onto the squircle.
    fn project(&self, p: Vector3) -> Vector3 {
        let q = p / self.half;
        let e = self.power;
        let sum = q.x.abs().powf(e) + q.y.abs().powf(e) + q.z.abs().powf(e);
        if sum < 1e-12 {
            return p;
        }
        p * sum.powf(-1.0 / self.power)
    }

    /// The squircle's outward normal at (or near) `p`: the gradient of `Σ |p_i / half_i|^power`.
    fn squircle_normal(&self, p: Vector3) -> Vector3 {
        let k = self.power - 1.0;
        // Per-axis gradient term sign(p)·|p/h|^k / h; k == 4 (power 5) gets a powf-free path.
        let n = if (k - 4.0).abs() < 1e-6 {
            let g4 = |p: f32, h: f32| {
                let u = p.abs() / h;
                let u2 = u * u;
                p.signum() * (u2 * u2) / h
            };
            Vector3::new(g4(p.x, self.half.x), g4(p.y, self.half.y), g4(p.z, self.half.z))
        } else {
            let g = |p: f32, h: f32| p.signum() * (p.abs() / h).powf(k) / h;
            Vector3::new(g(p.x, self.half.x), g(p.y, self.half.y), g(p.z, self.half.z))
        };
        n.try_normalized().unwrap_or(Vector3::BACK)
    }

    /// How far out the +Z face is at (`x`, `y`): where the marks sit.
    pub fn front_height(&self, x: f32, y: f32) -> f32 {
        let h = self.half;
        if self.is_squircle() {
            let rest = 1.0 - (x / h.x).abs().powf(self.power) - (y / h.y).abs().powf(self.power);
            return h.z * rest.max(0.0).powf(1.0 / self.power);
        }
        // Distance into the bevel along x and y, then the height of the rounding sphere/cylinder.
        let f = self.inner();
        let dx = (x.abs() - f.x).max(0.0);
        let dy = (y.abs() - f.y).max(0.0);
        let r2 = self.radius * self.radius;
        f.z + (r2 - dx * dx - dy * dy).max(0.0).sqrt()
    }

    /// Half extents of the inner box the rounding wraps around.
    fn inner(&self) -> Vector3 {
        self.half - Vector3::splat(self.radius)
    }

    /// Grid coordinates along an axis of half size `h`, from `-h` to `h`: bevel steps of equal
    /// angle, then `middle` equal steps across the flat part, then the bevel again.
    fn coords(&self, h: f32, middle: usize) -> Vec<f32> {
        let r = self.radius;
        let f = h - self.radius; // half width of the flat part
        let k = self.bevel_steps;
        let mut out = Vec::with_capacity(2 * k + middle + 1);
        for i in 0..k {
            // From 45° (the box edge, -h) down to 0° (where the flat part starts).
            let angle = std::f32::consts::FRAC_PI_4 * (k - i) as f32 / k as f32;
            out.push(-(f + r * angle.tan()));
        }
        let middle = middle.max(1);
        for i in 0..=middle {
            out.push(-f + 2.0 * f * i as f32 / middle as f32);
        }
        for i in (0..k).rev() {
            // Mirror of the first loop: 0° back up to 45° at +h.
            let angle = std::f32::consts::FRAC_PI_4 * (k - i) as f32 / k as f32;
            out.push(f + r * angle.tan());
        }
        out
    }

    /// A point on the plain box's surface, moved onto the rounded one, and its normal there.
    pub fn round(&self, p: Vector3) -> (Vector3, Vector3) {
        let n = self.rounded_normal(p);
        let f = self.inner();
        let on = p.clamp(-f, f) + n * self.radius;
        if self.is_squircle() {
            let q = self.project(on);
            return (q, self.squircle_normal(q));
        }
        (on, n)
    }

    /// The surface's normal nearest to `p` (any point on the surface or one of its facets; for
    /// the plain rounded box, any point outside the inner box).
    pub fn normal_at(&self, p: Vector3) -> Vector3 {
        if self.is_squircle() {
            return self.squircle_normal(p);
        }
        self.rounded_normal(p)
    }

    /// Plain rounded box normal: direction from the inner box to `p`.
    fn rounded_normal(&self, p: Vector3) -> Vector3 {
        let f = self.inner();
        let d = p - p.clamp(-f, f);
        if d.length_squared() > 1e-12 {
            return d.normalized();
        }
        // Inside the inner box (only on a cut face): the nearest face's normal.
        let q = (p.abs() - f) / self.half;
        if q.x >= q.y && q.x >= q.z {
            Vector3::new(p.x.signum(), 0.0, 0.0)
        } else if q.y >= q.z {
            Vector3::new(0.0, p.y.signum(), 0.0)
        } else {
            Vector3::new(0.0, 0.0, p.z.signum())
        }
    }

    /// Grid points of one face, row by row (`v` outer, `u` inner), still on the plain box.
    fn face_grid(&self, face: usize, middle: usize) -> (Vec<Vector3>, usize) {
        let (n, u, v) = FACES[face];
        // Half size of the box along an axis vector.
        let size = |a: Vector3| a.abs().dot(self.half);
        let us = self.coords(size(u), middle);
        let vs = self.coords(size(v), middle);
        let out = n * size(n);
        let mut grid = Vec::with_capacity(us.len() * vs.len());
        for &b in &vs {
            for &a in &us {
                grid.push(out + u * a + v * b);
            }
        }
        (grid, us.len())
    }

    /// The whole surface as one indexed mesh. `middle`: grid steps across each flat part.
    pub fn mesh(&self, middle: usize) -> GridMesh {
        let mut m = GridMesh::default();
        for face in 0..FACES.len() {
            let (grid, w) = self.face_grid(face, middle);
            let first = m.vertices.len() as i32;
            for p in grid.iter() {
                let (pos, n) = self.round(*p);
                m.vertices.push(pos);
                m.normals.push(n);
            }
            let rows = grid.len() / w;
            for j in 0..rows - 1 {
                for i in 0..w - 1 {
                    let at = |i: usize, j: usize| first + (j * w + i) as i32;
                    let a = at(i, j);
                    let b = at(i + 1, j);
                    let c = at(i + 1, j + 1);
                    let d = at(i, j + 1);
                    // a b c d run counter-clockwise from outside; Godot wants clockwise.
                    m.indices.extend_from_slice(&[a, c, b, a, d, c]);
                }
            }
        }
        m
    }

    /// The surface as flat facets for the slicer (counter-clockwise from outside).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn polyhedron(&self) -> Polyhedron {
        let mut faces = Vec::new();
        let squircle = self.is_squircle();
        for face in 0..FACES.len() {
            let middle = if squircle { SQUIRCLE_POLY_MIDDLE } else { 1 };
            let (grid, w) = self.face_grid(face, middle);
            let pts: Vec<Vector3> = grid.iter().map(|p| self.round(*p).0).collect();
            let rows = pts.len() / w;
            if squircle {
                for j in 0..rows - 1 {
                    for i in 0..w - 1 {
                        let at = |i: usize, j: usize| pts[j * w + i];
                        let quad = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                        for t in convex_split(quad) {
                            if !is_degenerate(&t) {
                                faces.push(Face { points: t.to_vec(), cap: false });
                            }
                        }
                    }
                }
                continue;
            }
            let k = self.bevel_steps;
            // Columns/rows k .. k+1 are the flat middle; the rest are bevel steps.
            let flat = |i: usize| i == k;
            for j in 0..rows - 1 {
                for i in 0..w - 1 {
                    let at = |i: usize, j: usize| pts[j * w + i];
                    let quad = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    if flat(i) || flat(j) {
                        // The flat middle, or a strip along one edge: planar.
                        faces.push(Face { points: quad.to_vec(), cap: false });
                    } else {
                        // A corner patch bends both ways: two triangles, split toward the corner.
                        let toward_corner = (i < k) == (j < k);
                        let [a, b, c, d] = quad;
                        let tris = if toward_corner { [[a, b, c], [a, c, d]] } else { [[a, b, d], [b, c, d]] };
                        for t in tris {
                            faces.push(Face { points: t.to_vec(), cap: false });
                        }
                    }
                }
            }
        }
        Polyhedron { faces }
    }

    /// Flat contiguous triangle hull (counter-clockwise from outside) for fast zero-allocation
    /// runtime slicing. Uses `middle` steps across each face's centre.
    pub fn tri_hull(&self, middle: usize) -> super::slicer::TriHull {
        let mut tris = Vec::new();
        for face in 0..FACES.len() {
            let (grid, w) = self.face_grid(face, middle.max(1));
            let pts: Vec<Vector3> = grid.iter().map(|p| self.round(*p).0).collect();
            let rows = pts.len() / w;
            for j in 0..rows - 1 {
                for i in 0..w - 1 {
                    let at = |i: usize, j: usize| pts[j * w + i];
                    let quad = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    for t in convex_split(quad) {
                        if !is_degenerate(&t) {
                            tris.push(t);
                        }
                    }
                }
            }
        }
        super::slicer::TriHull { tris }
    }
}

/// Splits quad `a b c d` into two triangles along whichever diagonal folds outward, so the
/// result stays convex: along a-c if d lies behind the plane of a b c, else along b-d.
fn convex_split([a, b, c, d]: [Vector3; 4]) -> [[Vector3; 3]; 2] {
    let n = (b - a).cross(c - a);
    if n.dot(d - a) <= 0.0 { [[a, b, c], [a, c, d]] } else { [[a, b, d], [b, c, d]] }
}

/// True for a (near) zero-area triangle, e.g. where grid points meet at a squircle corner.
fn is_degenerate(t: &[Vector3; 3]) -> bool {
    (t[1] - t[0]).cross(t[2] - t[0]).length_squared() <= 1e-14
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.4 m cube, 5 cm radius, 3 bevel steps.
    fn cube() -> RoundedBox {
        RoundedBox::new(Vector3::splat(0.2), 0.05, 3)
    }

    /// Exact volume of a rounded box.
    fn exact_volume(b: &RoundedBox) -> f32 {
        let f = b.inner() * 2.0;
        let r = b.radius;
        let pi = std::f32::consts::PI;
        f.x * f.y * f.z + 2.0 * r * (f.x * f.y + f.y * f.z + f.z * f.x) + pi * r * r * (f.x + f.y + f.z) + 4.0 / 3.0 * pi * r * r * r
    }

    #[test]
    fn mesh_lies_on_the_rounded_surface() {
        let b = cube();
        let m = b.mesh(3);
        let f = b.inner();
        for (p, n) in m.vertices.iter().zip(&m.normals) {
            let d = (*p - p.clamp(-f, f)).length();
            assert!((d - b.radius).abs() < 1e-5, "{p:?} is {d} from the core");
            assert!((n.length() - 1.0).abs() < 1e-5);
            assert!(p.abs().x <= 0.2 + 1e-6 && p.abs().y <= 0.2 + 1e-6 && p.abs().z <= 0.2 + 1e-6);
        }
        // The middle of the front face is flat and faces +Z (an even grid has a vertex there).
        let m = b.mesh(2);
        let front = m.vertices.iter().zip(&m.normals).find(|(p, _)| p.x.abs() < 1e-6 && p.y.abs() < 1e-6 && p.z > 0.0).unwrap();
        assert!((front.0.z - 0.2).abs() < 1e-6 && front.1.z > 0.9999);
    }

    #[test]
    fn mesh_triangles_face_outward() {
        let m = cube().mesh(3);
        for t in m.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| m.vertices[t[k] as usize]);
            // Godot's front faces are clockwise from outside: (c-a)×(b-a) points out.
            let n = (c - a).cross(b - a);
            if n.length() < 1e-9 {
                continue;
            }
            assert!(n.dot(a + b + c) > 0.0, "inward triangle at {a:?}");
        }
    }

    #[test]
    fn polyhedron_matches_the_rounded_volume() {
        let b = cube();
        let p = b.polyhedron();
        let v = p.volume();
        let exact = exact_volume(&b);
        // Facets cut a little inside the curve: slightly smaller, never bigger.
        assert!(v < exact && v > exact * 0.99, "volume {v} vs {exact}");
        assert!(v < 0.4_f32.powi(3), "should be smaller than the plain box");
        for face in &p.faces {
            let c = face.points.iter().fold(Vector3::ZERO, |s, &q| s + q) / face.points.len() as f32;
            assert!(face.normal().dot(c) > 0.0, "inward facet at {c:?}");
        }
    }

    #[test]
    fn polyhedron_splits_into_halves_that_add_up() {
        let p = cube().polyhedron();
        let whole = p.volume();
        for (n, off) in [(Vector3::new(1.0, 0.3, 0.0), 0.0), (Vector3::new(-0.4, 1.0, 0.2), 0.08), (Vector3::new(1.0, 1.0, 0.0), -0.1)] {
            let (a, b) = p.split(n, off).expect("cuts");
            let sum = a.volume() + b.volume();
            assert!((sum - whole).abs() < whole * 1e-3, "{n:?}: {sum} vs {whole}");
        }
    }

    #[test]
    fn flat_links_keep_a_flat_middle() {
        let b = RoundedBox::new(Vector3::new(0.2, 0.07, 0.2), 0.05, 2);
        assert!(b.radius < 0.07);
        assert!(b.polyhedron().volume() > 0.0);
        assert_eq!(b.normal_at(Vector3::new(0.0, 0.07, 0.0)), Vector3::UP);
    }

    /// [`cube`] as a power-5 squircle.
    fn squircle() -> RoundedBox {
        RoundedBox::new(Vector3::splat(0.2), 0.05, 3).with_power(5.0)
    }

    #[test]
    fn squircle_mesh_lies_on_the_superellipsoid() {
        let b = squircle();
        let m = b.mesh(3);
        for (p, n) in m.vertices.iter().zip(&m.normals) {
            let q = *p / b.half;
            let sum = q.x.abs().powf(5.0) + q.y.abs().powf(5.0) + q.z.abs().powf(5.0);
            assert!((sum - 1.0).abs() < 1e-3, "{p:?}: {sum}");
            assert!(n.dot(*p) > 0.0 && (n.length() - 1.0).abs() < 1e-5);
        }
        // Face middles touch the box; edges and corners are pulled in, edges bow.
        assert!((b.front_height(0.0, 0.0) - 0.2).abs() < 1e-6);
        assert!(b.front_height(0.15, 0.0) < 0.2 && b.front_height(0.15, 0.0) > 0.185);
        assert!(b.front_height(0.15, 0.15) < b.front_height(0.15, 0.0));
    }

    #[test]
    fn squircle_polyhedron_is_convex_and_splits() {
        let p = squircle().polyhedron();
        let verts: Vec<Vector3> = p.faces.iter().flat_map(|f| f.points.iter().copied()).collect();
        for f in &p.faces {
            let n = f.normal();
            for v in &verts {
                assert!(n.dot(*v - f.points[0]) < 2e-4, "facet at {:?} isn't on the hull", f.points[0]);
            }
        }
        let whole = p.volume();
        assert!(whole < 0.4_f32.powi(3) && whole > 0.85 * 0.4_f32.powi(3), "volume {whole}");
        let (a, b) = p.split(Vector3::new(0.3, 1.0, 0.1), 0.05).expect("cuts");
        assert!((a.volume() + b.volume() - whole).abs() < whole * 1e-3);
    }

    #[test]
    fn normals_on_facets_point_out_of_the_nearest_edge() {
        let b = cube();
        let n = b.normal_at(Vector3::new(0.19, 0.19, 0.0));
        assert!((n - Vector3::new(1.0, 1.0, 0.0).normalized()).length() < 1e-5);
    }

    #[test]
    fn tri_hull_splits_and_conserves_volume() {
        let b = RoundedBox::new(Vector3::splat(0.24), 0.05, 2).with_power(5.0);
        let hull = b.tri_hull(3);
        let vol_tris = |tris: &[[Vector3; 3]]| -> f32 {
            tris.iter().map(|[a, b, c]| a.dot(b.cross(*c))).sum::<f32>() / 6.0
        };
        let vol_cap = |cap: &[Vector3], reverse: bool| -> f32 {
            (1..cap.len().saturating_sub(1))
                .map(|i| {
                    let (p0, p1, p2) = if reverse { (cap[0], cap[i + 1], cap[i]) } else { (cap[0], cap[i], cap[i + 1]) };
                    p0.dot(p1.cross(p2))
                })
                .sum::<f32>()
                / 6.0
        };
        let whole = vol_tris(&hull.tris);
        let ref_whole = b.polyhedron().volume();
        assert!(whole > 0.80 * 0.48_f32.powi(3) && whole < 0.48_f32.powi(3), "whole={whole} ref={ref_whole}");
        assert!((whole - ref_whole).abs() < ref_whole * 0.02, "whole={whole} ref={ref_whole}");
        let mut scratch = super::super::slicer::SplitScratch::default();
        for (n, off) in [(Vector3::new(1.0, 0.3, 0.0), 0.0), (Vector3::new(-0.4, 1.0, 0.2), 0.08), (Vector3::new(1.0, 1.0, 0.0), -0.09)] {
            hull.split(n, off, &mut scratch).expect("splits");
            let v_front = vol_tris(&scratch.front_tris) + vol_cap(&scratch.cap, true);
            let v_back = vol_tris(&scratch.back_tris) + vol_cap(&scratch.cap, false);
            assert!(v_front > 0.0 && v_back > 0.0, "{n:?}: {v_front}, {v_back}");
            assert!((v_front + v_back - whole).abs() < whole * 1e-3, "{n:?}: {} vs {whole}", v_front + v_back);
        }
    }
}
