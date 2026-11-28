//! Meshes for the saber styles that are real objects ([`SaberStyle`]): katana, chef's knife,
//! cleaver, baguette and fish. All built in code, no model files.
//!
//! Space is the saber's: the blade runs along −Z from `top` (where the handle ends), +Y is the
//! thumb side (the spine of a blade), −Y the cutting edge. Every vertex carries a colour (the
//! part's base colour; alpha below 1 dyes it in the saber's colour) and UVs for
//! `saber_prop.gdshader`: on a blade x runs along it and y across it (0 at the spine, 1 on the
//! cutting edge); on a tube x runs along it and y round it. UV2 is free for a part's own use
//! (the baguette's score cuts).
//!
//! Triangles are wound clockwise seen from outside (Godot's front face): the shader is
//! double-sided, and Godot flips the normal of a back face.
//!
//! [`SaberStyle`]: crate::game::settings::SaberStyle

use std::f32::consts::{PI, TAU};

use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::ArrayMesh;
use godot::prelude::*;

/// Triangles with flat or given normals, colours and UVs.
#[derive(Default)]
pub struct Mesh {
    verts: Vec<Vector3>,
    normals: Vec<Vector3>,
    colors: Vec<Color>,
    uvs: Vec<Vector2>,
    uv2s: Vec<Vector2>,
}

/// One vertex for [`Mesh::smooth_tri`]: position, normal, colour, UV, UV2.
type Vert = (Vector3, Vector3, Color, Vector2, Vector2);

impl Mesh {
    /// An empty mesh.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one vertex to every attribute array.
    fn push(&mut self, (p, n, c, uv, uv2): Vert) {
        self.verts.push(p);
        self.normals.push(n);
        self.colors.push(c);
        self.uvs.push(uv);
        self.uv2s.push(uv2);
    }

    /// A triangle facing `n`, wound to match.
    fn facing_tri(&mut self, v: [Vert; 3], n: Vector3) {
        let winding = (v[1].0 - v[0].0).cross(v[2].0 - v[0].0);
        let [a, b, c] = v;
        if winding.dot(n) > 0.0 {
            // Counter-clockwise from the outside: swap to make it a front face.
            self.push(a);
            self.push(c);
            self.push(b);
        } else {
            self.push(a);
            self.push(b);
            self.push(c);
        }
    }

    /// A flat triangle; its normal faces away from `inside`.
    pub fn tri(&mut self, p: [Vector3; 3], uv: [Vector2; 3], c: Color, inside: Vector3) {
        let mut n = (p[1] - p[0]).cross(p[2] - p[0]).normalized_or_zero();
        let mid = (p[0] + p[1] + p[2]) / 3.0;
        if n.dot(mid - inside) < 0.0 {
            n = -n;
        }
        let v = |k: usize| (p[k], n, c, uv[k], Vector2::ZERO);
        self.facing_tri([v(0), v(1), v(2)], n);
    }

    /// A flat quad a-b-c-d (in order round its edge).
    pub fn quad(&mut self, p: [Vector3; 4], uv: [Vector2; 4], c: Color, inside: Vector3) {
        self.tri([p[0], p[1], p[2]], [uv[0], uv[1], uv[2]], c, inside);
        self.tri([p[0], p[2], p[3]], [uv[0], uv[2], uv[3]], c, inside);
    }

    /// A smooth triangle with its own normals, colours and UVs.
    fn smooth_tri(&mut self, v: [Vert; 3]) {
        let n = v[0].1 + v[1].1 + v[2].1;
        self.facing_tri(v, n);
    }

    /// A flat round disc facing +X or −X (the sign of `x`): a rivet head, a hole.
    pub fn side_disc(&mut self, x: f32, y: f32, z: f32, r: f32, c: Color) {
        let centre = Vector3::new(x, y, z);
        let inside = centre - Vector3::new(x.signum(), 0.0, 0.0);
        let n = 16;
        for k in 0..n {
            let (a0, a1) = (TAU * k as f32 / n as f32, TAU * (k + 1) as f32 / n as f32);
            let p = |a: f32| Vector3::new(x, y + a.sin() * r, z + a.cos() * r);
            self.tri([centre, p(a0), p(a1)], [Vector2::ZERO; 3], c, inside);
        }
    }

    /// A body of revolution round the Z axis: `profile` is (z, radius) from one end to the other,
    /// squashed by (`sx`, `sy`) across, centred on (`cx`, `cy`). `paint(f, angle, z)` colours it
    /// (`f` 0..1 along the profile, angle 0 = +X, π/2 = +Y).
    pub fn lathe(&mut self, profile: &[(f32, f32)], segments: usize, (sx, sy): (f32, f32), (cx, cy): (f32, f32), paint: &dyn Fn(f32, f32, f32) -> Color) {
        let n = profile.len();
        if n < 2 {
            return;
        }
        let ring = |i: usize, k: usize| -> Vert {
            let (z, r) = profile[i];
            let a = TAU * k as f32 / segments as f32;
            let (dz, dr) = {
                let (z0, r0) = profile[i.saturating_sub(1)];
                let (z1, r1) = profile[(i + 1).min(n - 1)];
                (z1 - z0, r1 - r0)
            };
            let pos = Vector3::new(cx + a.cos() * r * sx, cy + a.sin() * r * sy, z);
            // Outward across the surface, tipped by the profile's slope.
            let radial = Vector3::new(a.cos() / sx.max(1e-3), a.sin() / sy.max(1e-3), 0.0).normalized();
            let len = (dz * dz + dr * dr).sqrt().max(1e-6);
            let along_z = Vector3::new(0.0, 0.0, -dr * dz.signum() / len);
            let normal = (radial * (dz.abs() / len) + along_z).normalized_or_zero();
            let f = i as f32 / (n - 1) as f32;
            (pos, normal, paint(f, a, z), Vector2::new(f, k as f32 / segments as f32), Vector2::ZERO)
        };
        for i in 0..n - 1 {
            for k in 0..segments {
                let (a, b, c, d) = (ring(i, k), ring(i, k + 1), ring(i + 1, k + 1), ring(i + 1, k));
                self.smooth_tri([a, b, c]);
                self.smooth_tri([a, c, d]);
            }
        }
    }

    /// A closed tube of any cross-section: `rings + 1` sections along it, `segments` points
    /// round each. `pos(f, a)` is the surface at `f` (0..1) along and angle `a` round;
    /// `surf(f, a)` its colour and UV2. Normals are smoothed over the faces, each turned away
    /// from the middle of its section (so sections must be star-shaped round that middle).
    pub fn tube(&mut self, rings: usize, segments: usize, pos: &dyn Fn(f32, f32) -> Vector3, surf: &dyn Fn(f32, f32) -> (Color, Vector2)) {
        let cols = segments;
        let angle = |k: usize| TAU * k as f32 / cols as f32;
        let mut grid = Vec::with_capacity((rings + 1) * cols);
        for i in 0..=rings {
            for k in 0..cols {
                grid.push(pos(i as f32 / rings as f32, angle(k)));
            }
        }
        let idx = |i: usize, k: usize| i * cols + k % cols;
        // Middle of each section: the average of its points.
        let mut centres: Vec<Vector3> = Vec::with_capacity(rings + 1);
        for i in 0..=rings {
            let sum = (0..cols).fold(Vector3::ZERO, |s, k| s + grid[idx(i, k)]);
            centres.push(sum / cols as f32);
        }
        let mut normals = vec![Vector3::ZERO; grid.len()];
        for i in 0..rings {
            for k in 0..cols {
                let corners = [idx(i, k), idx(i, k + 1), idx(i + 1, k + 1), idx(i + 1, k)];
                let [a, b, c, d] = corners.map(|j| grid[j]);
                // The cross of the diagonals: the quad's normal, weighted by its area.
                let mut n = (c - a).cross(d - b);
                let quad_mid = (a + b + c + d) * 0.25;
                let axis_mid = (centres[i] + centres[i + 1]) * 0.5;
                if n.dot(quad_mid - axis_mid) < 0.0 {
                    n = -n;
                }
                for j in corners {
                    normals[j] += n;
                }
            }
        }
        // A section shrunk to a point (a pole) shares one normal: all the faces round it.
        for i in 0..=rings {
            if (0..cols).all(|k| (grid[idx(i, k)] - centres[i]).length_squared() < 1e-12) {
                let sum = (0..cols).fold(Vector3::ZERO, |s, k| s + normals[idx(i, k)]);
                for k in 0..cols {
                    normals[idx(i, k)] = sum;
                }
            }
        }
        let vert = |i: usize, k: usize| -> Vert {
            let f = i as f32 / rings as f32;
            let (c, uv2) = surf(f, angle(k));
            let j = idx(i, k);
            (grid[j], normals[j].normalized_or_zero(), c, Vector2::new(f, k as f32 / cols as f32), uv2)
        };
        for i in 0..rings {
            for k in 0..cols {
                let (a, b, c, d) = (vert(i, k), vert(i, k + 1), vert(i + 1, k + 1), vert(i + 1, k));
                // Degenerate at a pole (all of a section on one point): skip.
                if (a.0 - b.0).length_squared() > 1e-12 || (c.0 - d.0).length_squared() > 1e-12 {
                    self.smooth_tri([a, b, c]);
                    self.smooth_tri([a, c, d]);
                }
            }
        }
    }

    /// A blade: cross-sections at `stations` (wedge-shaped: a flat spine, a ridge `ridge` of
    /// the way down to the edge, and a sharp edge), joined up, with the base capped (and the
    /// tip, if it doesn't come to a point). UV.y is how far across, so the shader knows the
    /// bevel (below the ridge) from the flat.
    pub fn blade(&mut self, stations: &[Station], ridge: f32, c: Color) {
        let section = |s: &Station| {
            let ry = s.spine + (s.edge - s.spine) * ridge;
            [
                (Vector3::new(-s.thick, s.spine, s.z), 0.0),
                (Vector3::new(s.thick, s.spine, s.z), 0.0),
                (Vector3::new(s.thick * 0.9, ry, s.z), ridge),
                (Vector3::new(0.0, s.edge, s.z), 1.0),
                (Vector3::new(-s.thick * 0.9, ry, s.z), ridge),
            ]
        };
        let count = stations.len();
        for (i, pair) in stations.windows(2).enumerate() {
            let (a, b) = (section(&pair[0]), section(&pair[1]));
            let (fa, fb) = (i as f32 / (count - 1) as f32, (i + 1) as f32 / (count - 1) as f32);
            let inside = Vector3::new(0.0, (pair[0].spine + pair[0].edge) * 0.5, (pair[0].z + pair[1].z) * 0.5);
            for k in 0..5 {
                let j = (k + 1) % 5;
                self.quad(
                    [a[k].0, a[j].0, b[j].0, b[k].0],
                    [Vector2::new(fa, a[k].1), Vector2::new(fa, a[j].1), Vector2::new(fb, b[j].1), Vector2::new(fb, b[k].1)],
                    c,
                    inside,
                );
            }
        }
        for (s, f) in [(&stations[0], 0.0), (&stations[count - 1], 1.0)] {
            if s.thick < 1e-4 && (s.spine - s.edge).abs() < 1e-4 {
                continue;
            }
            let sec = section(s);
            let centre = Vector3::new(0.0, (s.spine + s.edge) * 0.5, s.z);
            let inside = centre + Vector3::new(0.0, 0.0, if f == 0.0 { -0.01 } else { 0.01 });
            for k in 0..5 {
                let j = (k + 1) % 5;
                self.tri([centre, sec[k].0, sec[j].0], [Vector2::new(f, 0.3), Vector2::new(f, sec[k].1), Vector2::new(f, sec[j].1)], c, inside);
            }
        }
    }

    /// A thin fin in the YZ plane between a `root` line and an `outer` edge (as many (y, z)
    /// points each, in step), `thick` thick at the root and thinning to half that. UV.x runs
    /// along the root (the shader draws fin rays across it), UV.y from root (0) to edge (1).
    pub fn fin(&mut self, root: &[(f32, f32)], outer: &[(f32, f32)], thick: f32, c: Color) {
        let n = root.len().min(outer.len());
        for side in [-1.0_f32, 1.0] {
            let at = |p: (f32, f32), t: f32| Vector3::new(side * t * 0.5, p.0, p.1);
            for k in 0..n.saturating_sub(1) {
                let (u0, u1) = (k as f32 / (n - 1) as f32, (k + 1) as f32 / (n - 1) as f32);
                let p = [at(root[k], thick), at(root[k + 1], thick), at(outer[k + 1], thick * 0.5), at(outer[k], thick * 0.5)];
                let mid = (p[0] + p[1] + p[2] + p[3]) * 0.25;
                let inside = Vector3::new(0.0, mid.y, mid.z);
                self.quad(p, [Vector2::new(u0, 0.0), Vector2::new(u1, 0.0), Vector2::new(u1, 1.0), Vector2::new(u0, 1.0)], c, inside);
            }
        }
    }

    /// How many vertices so far (to move what's added next with [`Self::transform_since`]).
    pub fn mark(&self) -> usize {
        self.verts.len()
    }

    /// Move (rotate and shift, no scaling) everything added since `mark`.
    pub fn transform_since(&mut self, mark: usize, t: Transform3D) {
        for v in &mut self.verts[mark..] {
            *v = t * *v;
        }
        for n in &mut self.normals[mark..] {
            *n = (t.basis * *n).normalized_or_zero();
        }
    }

    /// Uploads everything as one triangle surface (none if empty).
    pub fn finish(self) -> Gd<ArrayMesh> {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(self.verts.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(self.normals.as_slice()).to_variant());
        arrays.set(ArrayType::COLOR.ord() as usize, &PackedColorArray::from(self.colors.as_slice()).to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(self.uvs.as_slice()).to_variant());
        arrays.set(ArrayType::TEX_UV2.ord() as usize, &PackedVector2Array::from(self.uv2s.as_slice()).to_variant());
        let mut mesh = ArrayMesh::new_gd();
        if !self.verts.is_empty() {
            mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        }
        mesh
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.verts.len()
    }
}

/// One cross-section of a blade: at `z`, the spine at height `spine`, the cutting edge at
/// `edge`, and half the spine's thickness `thick`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Station {
    pub z: f32,
    pub spine: f32,
    pub edge: f32,
    pub thick: f32,
}

/// Opaque colour from RGB (shorthand).
fn rgb(r: f32, g: f32, b: f32) -> Color {
    Color::from_rgb(r, g, b)
}

/// `c` dyed `amount` (0..1) toward the saber's colour (the shader reads 1 − alpha).
fn dyed(c: Color, amount: f32) -> Color {
    Color { a: 1.0 - amount.clamp(0.0, 1.0), ..c }
}

/// GLSL-style Hermite step from `e0` to `e1`.
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cheap smooth 1D value noise in 0..1 (for wood grain and crust).
fn noise1(x: f32) -> f32 {
    // Classic sin-hash: pseudo-random 0..1 per integer lattice point.
    let h = |i: f32| ((i * 127.1).sin() * 43_758.547).fract().abs();
    let i = x.floor();
    let t = x - i;
    let t = t * t * (3.0 - 2.0 * t);
    h(i) * (1.0 - t) + h(i + 1.0) * t
}

/// `n + 1` stations from `top` out `length` along −Z, shaped by `f(fraction) -> (spine, edge, thick)`.
fn stations(top: f32, length: f32, n: usize, f: impl Fn(f32) -> (f32, f32, f32)) -> Vec<Station> {
    (0..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let (spine, edge, thick) = f(t);
            Station { z: top - t * length, spine, edge, thick }
        })
        .collect()
}

/// A basis whose Z is `z` (and X stays level).
fn basis_facing(z: Vector3) -> Basis {
    let z = z.normalized();
    let up = if z.y.abs() > 0.95 { Vector3::BACK } else { Vector3::UP };
    let x = up.cross(z).normalized();
    Basis::from_cols(x, z.cross(x), z)
}

pub const STEEL: Color = Color::from_rgb(0.72, 0.74, 0.78);
const BRASS_COL: Color = Color::from_rgb(0.86, 0.64, 0.26);

/// The parts of one style, each with the look it wants from `saber_prop.gdshader`.
pub struct Part {
    pub mesh: Gd<ArrayMesh>,
    pub look: Look,
}

/// `saber_prop.gdshader`'s uniforms for one part (see the shader for what each does).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub metallic: f32,
    pub roughness: f32,
    pub edge_glow: f32,
    pub edge_width: f32,
    pub rim_glow: f32,
    pub sheen: f32,
    pub tint_reflection: f32,
    pub bevel_from: f32,
    pub brushed: f32,
    pub hamon: f32,
    pub damascus: f32,
    pub patina: f32,
    pub crust: f32,
    pub fish: f32,
    pub rays: f32,
    pub wrap: f32,
}

impl Look {
    /// Uniform names and values, ready to set on the material.
    pub fn params(&self) -> [(&'static str, f32); 16] {
        [
            ("metallic", self.metallic),
            ("roughness", self.roughness),
            ("edge_glow", self.edge_glow),
            ("edge_width", self.edge_width),
            ("rim_glow", self.rim_glow),
            ("sheen", self.sheen),
            ("tint_reflection", self.tint_reflection),
            ("bevel_from", self.bevel_from),
            ("brushed", self.brushed),
            ("hamon", self.hamon),
            ("damascus", self.damascus),
            ("patina", self.patina),
            ("crust", self.crust),
            ("fish", self.fish),
            ("rays", self.rays),
            ("wrap", self.wrap),
        ]
    }
}

/// Defaults every look starts from: matte, non-metal, no effects.
const BASE: Look = Look {
    metallic: 0.0,
    roughness: 0.6,
    edge_glow: 0.0,
    edge_width: 0.2,
    rim_glow: 0.15,
    sheen: 0.0,
    tint_reflection: 0.0,
    bevel_from: 2.0,
    brushed: 0.0,
    hamon: 0.0,
    damascus: 0.0,
    patina: 0.0,
    crust: 0.0,
    fish: 0.0,
    rays: 0.0,
    wrap: 0.0,
};
/// Shared looks: bright polished steel, plain matte, dark metal, brass.
const POLISHED: Look = Look { metallic: 1.0, roughness: 0.16, edge_glow: 0.7, rim_glow: 0.1, sheen: 1.0, tint_reflection: 0.3, ..BASE };
const MATTE: Look = Look { roughness: 0.75, rim_glow: 0.18, sheen: 0.12, ..BASE };
const DARK_METAL: Look = Look { metallic: 0.9, roughness: 0.35, rim_glow: 0.12, sheen: 0.5, tint_reflection: 0.2, ..BASE };
const BRASS: Look = Look { metallic: 1.0, roughness: 0.28, rim_glow: 0.1, sheen: 0.9, tint_reflection: 0.15, ..BASE };

/// A katana: a gently curved blade with a frosted temper line, a brass collar, an iron guard
/// between brass washers, and a silk-wrapped handle with gold ornaments under the wrap.
/// `top`: where the blade starts; `handle`: the handle's length behind it.
pub fn katana(top: f32, length: f32, handle: f32) -> Vec<Part> {
    const RIDGE: f32 = 0.3;
    let mut blade = Mesh::new();
    let st = stations(top - 0.012, length - 0.012, 48, |f| {
        let curve = 0.05 * f * f;
        let width = 0.034 - 0.008 * f;
        // The point (kissaki): the edge sweeps up to meet the spine over the last 8%.
        let tip = smoothstep(0.9, 1.0, f);
        let edge = curve - width * (1.0 - tip * tip);
        let thick = (0.0036 - 0.0012 * f) * (1.0 - tip) + 0.0002;
        (curve, edge, thick)
    });
    blade.blade(&st, RIDGE, STEEL);

    let mut brass = Mesh::new();
    // Habaki: the collar round the blade's base, tapering toward the blade.
    brass.lathe(&[(top + 0.002, 0.0), (top + 0.002, 0.022), (top - 0.024, 0.0195), (top - 0.026, 0.0)], 16, (0.32, 1.0), (0.0, -0.017), &|_, _, _| BRASS_COL);
    // Seppa: thin washers either side of the guard.
    for z in [top + 0.003, top + 0.013] {
        brass.lathe(&[(z, 0.0), (z, 0.026), (z + 0.002, 0.026), (z + 0.002, 0.0)], 24, (0.8, 1.0), (0.0, -0.013), &|_, _, _| BRASS_COL);
    }

    let mut fittings = Mesh::new();
    // Tsuba: an iron guard, a gold-inlaid rim and openwork petals.
    let guard = [(top + 0.005, 0.0), (top + 0.005, 0.044), (top + 0.0065, 0.046), (top + 0.0095, 0.046), (top + 0.011, 0.044), (top + 0.011, 0.0)];
    fittings.lathe(&guard, 32, (0.92, 1.0), (0.0, -0.013), &|f, a, _| {
        if (0.25..0.75).contains(&f) {
            rgb(0.72, 0.52, 0.2)
        } else if (a * 6.0).cos() > 0.75 {
            rgb(0.32, 0.25, 0.14)
        } else {
            rgb(0.08, 0.075, 0.07)
        }
    });
    let end = top + handle + 0.03;
    // Fuchi (the collar at the handle's front) and kashira (the pommel cap).
    let collar = |m: &mut Mesh, z0: f32, z1: f32, r0: f32, r1: f32| {
        m.lathe(&[(z0, 0.0), (z0, r0), (z1, r1), (z1, 0.0)], 24, (0.85, 1.05), (0.0, -0.012), &|f, _, _| {
            if (0.3..0.7).contains(&f) { rgb(0.13, 0.12, 0.11) } else { rgb(0.62, 0.45, 0.17) }
        });
    };
    collar(&mut fittings, top + 0.011, top + 0.024, 0.0185, 0.0182);
    fittings.lathe(&[(end - 0.014, 0.0184), (end - 0.004, 0.0186), (end, 0.016), (end + 0.004, 0.009), (end + 0.005, 0.0)], 24, (0.85, 1.05), (0.0, -0.012), &|f, _, _| {
        if f > 0.7 { rgb(0.62, 0.45, 0.17) } else { rgb(0.13, 0.12, 0.11) }
    });

    let mut grip = Mesh::new();
    let (g0, g1) = (top + 0.024, end - 0.014);
    // 37 profile points; the grip bulges 0.6 mm in the middle.
    let rings: Vec<(f32, f32)> = (0..=36)
        .map(|k| {
            let z = g0 + (g1 - g0) * k as f32 / 36.0;
            let r = 0.0177 + 0.0006 * (k as f32 / 36.0 * PI).sin();
            (z, r)
        })
        .collect();
    // The wrap is drawn by the shader (`wrap`): black silk cord, a little dyed.
    grip.lathe(&rings, 32, (0.85, 1.05), (0.0, -0.012), &|_, _, _| dyed(rgb(0.035, 0.035, 0.045), 0.12));
    let wraps = (g1 - g0) * 28.0;
    vec![
        Part { mesh: blade.finish(), look: Look { hamon: 1.0, edge_glow: 0.35, edge_width: 0.1, bevel_from: RIDGE, roughness: 0.12, ..POLISHED } },
        Part { mesh: brass.finish(), look: BRASS },
        Part { mesh: fittings.finish(), look: DARK_METAL },
        Part { mesh: grip.finish(), look: Look { wrap: wraps, roughness: 0.6, sheen: 0.25, ..MATTE } },
    ]
}

/// A huge chef's knife: a tall Damascus blade with a curved belly up to the point, a steel
/// bolster, and a dark wooden handle with the tang showing and three steel rivets.
pub fn chef_knife(top: f32, length: f32, handle: f32) -> Vec<Part> {
    const RIDGE: f32 = 0.86;
    let mut blade = Mesh::new();
    let st = stations(top - 0.018, length - 0.018, 40, |f| {
        let spine = 0.018 - 0.03 * smoothstep(0.55, 1.0, f) * f;
        let height = 0.16 * (1.0 - f.powf(2.6)) + 0.002;
        (spine, spine - height, 0.0045 * (1.0 - 0.75 * f) + 0.0003)
    });
    blade.blade(&st, RIDGE, rgb(0.8, 0.82, 0.86));

    let mut steel = Mesh::new();
    // Bolster: a rounded steel block where the blade meets the handle, sloping into the blade.
    steel.lathe(
        &[(top + 0.006, 0.0), (top + 0.006, 0.026), (top - 0.004, 0.0265), (top - 0.016, 0.022), (top - 0.022, 0.012), (top - 0.023, 0.0)],
        24,
        (0.42, 1.0),
        (0.0, -0.006),
        &|_, _, _| STEEL,
    );
    let end = top + handle + 0.02;
    let (h0, h1) = (top + 0.006, end);
    let radius = |z: f32| {
        let f = ((z - h0) / (h1 - h0)).clamp(0.0, 1.0);
        0.019 + 0.004 * (f * PI).sin()
    };
    for k in 0..3 {
        let z = h0 + 0.035 + (handle - 0.06) * k as f32 / 2.0;
        for side in [-1.0_f32, 1.0] {
            steel.side_disc(side * (radius(z) * 0.75 + 0.0007), -0.01, z, 0.0042, rgb(0.86, 0.86, 0.9));
        }
    }
    // The end cap.
    steel.lathe(&[(end, 0.0), (end, 0.017), (end + 0.006, 0.014), (end + 0.008, 0.0)], 24, (0.75, 1.35), (0.0, -0.01), &|_, _, _| STEEL);

    let mut grip = Mesh::new();
    let prof: Vec<(f32, f32)> = (0..=16).map(|k| {
        let z = h0 + (h1 - h0) * k as f32 / 16.0;
        (z, radius(z))
    }).collect();
    grip.lathe(&prof, 28, (0.75, 1.35), (0.0, -0.01), &|_, a, z| {
        // The full tang shows as a steel strip along the top and bottom of the handle.
        if a.cos().abs() < 0.12 {
            return rgb(0.62, 0.64, 0.68);
        }
        let g = noise1(z * 140.0 + a.sin() * 3.0) * 0.6 + noise1(z * 31.0 + 7.0) * 0.4;
        rgb(0.07 + 0.05 * g, 0.045 + 0.03 * g, 0.035 + 0.02 * g)
    });
    vec![
        Part { mesh: blade.finish(), look: Look { damascus: 0.8, edge_glow: 1.0, edge_width: 0.1, bevel_from: RIDGE, roughness: 0.22, ..POLISHED } },
        Part { mesh: steel.finish(), look: Look { brushed: 0.7, ..POLISHED } },
        Part { mesh: grip.finish(), look: Look { roughness: 0.35, sheen: 0.4, ..MATTE } },
    ]
}

/// A meat cleaver: a big square blade, black forge scale along the spine and a bright ground
/// edge, with a hanging hole, on a wooden handle with a steel ferrule and brass rivets.
pub fn cleaver(top: f32, length: f32, handle: f32) -> Vec<Part> {
    const RIDGE: f32 = 0.84;
    let length = length * 0.92;
    let mut blade = Mesh::new();
    let st = stations(top - 0.01, length - 0.01, 16, |f| {
        let edge = -0.2 - 0.012 * (f * PI).sin();
        (0.03, edge, 0.005 - 0.0015 * f)
    });
    blade.blade(&st, RIDGE, rgb(0.66, 0.68, 0.71));
    let hz = top - length + 0.05;
    // The hole: a dark disc on each face with a bright worn ring round it.
    let mut holes = Mesh::new();
    for side in [-1.0_f32, 1.0] {
        holes.side_disc(side * 0.0045, 0.0, hz, 0.0195, rgb(0.55, 0.56, 0.6));
        holes.side_disc(side * 0.0047, 0.0, hz, 0.016, rgb(0.005, 0.005, 0.006));
    }
    let mut grip = Mesh::new();
    let end = top + handle + 0.02;
    let g0 = top + 0.016;
    let prof: Vec<(f32, f32)> = (0..=12).map(|k| {
        let f = k as f32 / 12.0;
        // The last point steps in 6 mm: the butt's rounded edge.
        let butt = if k == 12 { 0.006 } else { 0.0 };
        (g0 + (end - g0) * f, 0.02 + 0.0025 * (f * PI).sin() - butt)
    }).collect();
    grip.lathe(&prof, 24, (0.8, 1.25), (0.0, 0.0), &|_, a, z| {
        let grain = noise1(z * 90.0 + (a * 3.0).sin() * 0.8) * 0.6 + noise1(z * 300.0 + a.cos() * 9.0) * 0.4;
        let g = grain * 0.14;
        rgb(0.44 - g, 0.25 - g * 0.6, 0.12 - g * 0.3)
    });
    let mut metal = Mesh::new();
    // The tang's neck and the ferrule round the front of the handle.
    metal.lathe(&[(top + 0.002, 0.0), (top + 0.002, 0.016), (top + 0.012, 0.019), (top + 0.012, 0.0)], 20, (0.6, 1.0), (0.0, 0.004), &|_, _, _| STEEL);
    metal.lathe(&[(g0 - 0.004, 0.0), (g0 - 0.004, 0.0215), (g0 + 0.012, 0.0215), (g0 + 0.012, 0.0)], 24, (0.8, 1.25), (0.0, 0.0), &|_, _, _| STEEL);
    let mut rivets = Mesh::new();
    for k in 0..3 {
        let z = g0 + 0.035 + (handle - 0.05) * k as f32 / 2.0;
        let f = (z - g0) / (end - g0);
        let r = 0.02 + 0.0025 * (f * PI).sin();
        for side in [-1.0_f32, 1.0] {
            rivets.side_disc(side * (r * 0.8 + 0.0007), 0.0, z, 0.0045, BRASS_COL);
        }
    }
    vec![
        Part { mesh: blade.finish(), look: Look { patina: 1.0, brushed: 0.8, edge_glow: 1.0, edge_width: 0.07, bevel_from: RIDGE, roughness: 0.3, ..POLISHED } },
        Part { mesh: holes.finish(), look: Look { rim_glow: 0.0, sheen: 0.3, ..DARK_METAL } },
        Part { mesh: grip.finish(), look: Look { roughness: 0.55, sheen: 0.25, ..MATTE } },
        Part { mesh: metal.finish(), look: Look { brushed: 0.6, ..POLISHED } },
        Part { mesh: rivets.finish(), look: BRASS },
    ]
}

/// A baguette: a long golden loaf, flat underneath, with pointed ends, blistered crust and
/// diagonal score cuts that opened up into pale crumb with dark lips; held by its end, with a
/// ribbon and bow in the saber's colour tied round it.
pub fn baguette(top: f32, length: f32, handle: f32) -> Vec<Part> {
    let start = top + handle * 0.9;
    let total = length + handle * 0.9;
    const R: f32 = 0.042;
    const CUTS: usize = 6;
    // The cuts: (where along, 0..1) on the top, slanting across.
    let cut_at = |s: usize| 0.2 + 0.72 * (s as f32 + 0.5) / CUTS as f32;
    const SLANT: f32 = 0.05;
    const CUT_W: f32 = 0.013;
    // Signed distance (in cut widths; < 0 inside the opening) to the nearest cut, and how open
    // the cut is there (fading out down the sides).
    let cut = |f: f32, a: f32| -> (f32, f32) {
        let up = a.sin();
        let open = smoothstep(0.25, 0.65, up);
        let mut best = f32::MAX;
        for s in 0..CUTS {
            // Across the loaf (cos a) the cut runs diagonally along it.
            let along = (f - cut_at(s) - a.cos() * SLANT) * total;
            let d = along / CUT_W;
            if d.abs() < best.abs() {
                best = d;
            }
        }
        (best.clamp(-4.0, 4.0), open)
    };
    let env = |f: f32| {
        let t = f.min(1.0 - f) * total;
        // Pointed, a little rounded, ends; a lumpy hand-shaped length.
        (t / 0.11).min(1.0).powf(0.55) * (1.0 + 0.035 * (f * 17.0).sin() + 0.02 * (f * 41.0 + 1.0).sin())
    };
    let pos = |f: f32, a: f32| {
        let r = R * env(f);
        let (s, c) = a.sin_cos();
        let (d, open) = cut(f, a);
        // The lip of each cut stands up (the "ear"); the opening sinks a little.
        let ear = (-(d - 0.35).powi(2) / 0.25).exp();
        let dip = (-(d + 0.6).powi(2) / 0.35).exp();
        let bump = 1.0 + open * (0.09 * ear - 0.05 * dip);
        // Rounder on top, flatter underneath.
        let y = if s > 0.0 { s * 0.9 } else { s * 0.6 };
        Vector3::new(c * r * 1.12 * bump, y * r * bump, start - f * total)
    };
    let surf = |f: f32, a: f32| {
        let up = a.sin();
        // Deep gold on top, paler down the sides, dusted with flour underneath.
        let top_c = rgb(0.6, 0.33, 0.1);
        let side_c = rgb(0.8, 0.56, 0.27);
        let mut c = side_c.lerp(top_c, smoothstep(-0.1, 0.8, up) as f64);
        let flour = smoothstep(-0.4, -0.85, up) * (0.4 + 0.6 * noise1(f * 90.0 + a * 3.0));
        c = c.lerp(rgb(0.93, 0.88, 0.78), flour as f64 * 0.7);
        // Darker, more baked toward the ends.
        let end = 1.0 - smoothstep(0.0, 0.08, f.min(1.0 - f));
        c = c.lerp(rgb(0.42, 0.22, 0.07), end as f64 * 0.6);
        let (d, open) = cut(f, a);
        (c, Vector2::new(d, open))
    };
    let mut loaf = Mesh::new();
    loaf.tube(150, 30, &pos, &surf);

    // The ribbon: a band round the loaf near the hand, with a bow and two tails on top.
    let rz = top + handle * 0.3;
    let rf = (start - rz) / total;
    let ribbon_c = dyed(rgb(0.95, 0.95, 0.95), 1.0);
    let mut ribbon = Mesh::new();
    ribbon.tube(3, 30, &|f, a| {
        let p = pos(rf + (f - 0.5) * 0.022, a);
        let grow = 1.06;
        Vector3::new(p.x * grow, p.y * grow, rz + (0.5 - f) * 0.022 * total)
    }, &|_, _| (ribbon_c, Vector2::ZERO));
    let ty = pos(rf, PI * 0.5).y * 1.06;
    let loop_pts = |dir: f32| -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
        let n = 7;
        let root: Vec<(f32, f32)> = (0..n).map(|_| (ty, rz)).collect();
        let outer = (0..n).map(|k| {
            let t = PI * k as f32 / (n - 1) as f32;
            (ty + 0.006 + t.sin() * 0.026, rz + dir * (0.012 + (1.0 - t.cos()) * 0.02))
        }).collect();
        (root, outer)
    };
    for dir in [-1.0_f32, 1.0] {
        let (root, outer) = loop_pts(dir);
        ribbon.fin(&root, &outer, 0.006, ribbon_c);
        // A tail hanging down the side of the loaf.
        let tail_root = [(ty, rz + dir * 0.004), (ty - 0.012, rz + dir * 0.008)];
        let tail_out = [(ty, rz + dir * 0.016), (ty - 0.045, rz + dir * 0.04)];
        let m = ribbon.mark();
        ribbon.fin(&tail_root, &tail_out, 0.004, ribbon_c);
        ribbon.transform_since(m, Transform3D::new(Basis::IDENTITY, Vector3::new(dir * 0.01, 0.0, 0.0)));
    }
    ribbon.lathe(&[(rz - 0.006, 0.0), (rz - 0.006, 0.007), (rz + 0.006, 0.007), (rz + 0.006, 0.0)], 12, (1.0, 0.8), (0.0, ty + 0.004), &|_, _, _| ribbon_c);
    vec![
        Part { mesh: loaf.finish(), look: Look { crust: 1.0, rim_glow: 0.45, sheen: 0.22, roughness: 0.6, ..MATTE } },
        Part { mesh: ribbon.finish(), look: Look { rim_glow: 0.3, roughness: 0.35, sheen: 0.5, ..MATTE } },
    ]
}

/// A fish on a stick: a mackerel, glossy blue-green with wavy dark bars over the back, a silver
/// belly and a lateral line in the saber's colour, with fins that have rays, round glossy
/// eyes, gill covers and a mouth; tail toward the hand.
pub fn fish(top: f32, length: f32, handle: f32) -> Vec<Part> {
    let body_from = top - 0.06;
    let body_len = length * 0.86;
    // Half-height and half-width of the body at `f` (0 = the tail end, 1 = the nose).
    let height = |f: f32| {
        // A sine hump skewed toward the head, slimmed near the tail, plus a thin tail stalk.
        let hump = (PI * f.powf(1.4)).sin().max(0.0).powf(0.8);
        let tail_slim = 0.25 + 0.75 * smoothstep(0.0, 0.3, f);
        let r = 0.13 * hump * tail_slim + 0.014 * (1.0 - f);
        // Blunt the nose over the last 1.5%.
        r * (1.0 - smoothstep(0.985, 1.0, f) * 0.6)
    };
    let width = |f: f32| height(f) * (0.34 + 0.16 * smoothstep(0.3, 0.9, f));
    let pos = |f: f32, a: f32| {
        let (s, c) = a.sin_cos();
        // The back arches more than the belly.
        let y = if s > 0.0 { s * 1.05 } else { s * 0.9 };
        Vector3::new(c * width(f), y * height(f) - 0.01 * f, body_from - f * body_len)
    };
    let surf = |f: f32, a: f32| {
        let up = a.sin();
        let back = rgb(0.06, 0.25, 0.3);
        let belly = rgb(0.82, 0.84, 0.86);
        let c = belly.lerp(back, smoothstep(-0.25, 0.45, up) as f64);
        // A golden flush on the cheek.
        let cheek = smoothstep(0.78, 0.84, f) * (1.0 - smoothstep(0.9, 0.95, f)) * smoothstep(0.4, -0.1, up);
        (c.lerp(rgb(0.85, 0.7, 0.45), cheek as f64 * 0.45), Vector2::ZERO)
    };
    let mut body = Mesh::new();
    body.tube(64, 32, &pos, &surf);

    // Fins: thin, rayed, partly in the saber's colour.
    let fin_c = dyed(rgb(0.2, 0.32, 0.4), 0.45);
    let mut fins = Mesh::new();
    let n = 8;
    let along = |f0: f32, f1: f32, k: usize| f0 + (f1 - f0) * k as f32 / (n - 1) as f32;
    let z_of = |f: f32| body_from - f * body_len;
    // Tail fin: forked, spreading back toward the hand from the narrow stalk.
    let tz = z_of(0.0) + 0.005;
    let tail_root: Vec<(f32, f32)> = (0..n).map(|k| (0.02 - 0.04 * k as f32 / (n - 1) as f32, tz)).collect();
    let tail_out: Vec<(f32, f32)> = (0..n).map(|k| {
        let t = k as f32 / (n - 1) as f32 * 2.0 - 1.0;
        // Two lobes with a notch in the middle.
        let reach = 0.05 + 0.065 * t.abs().powf(0.8);
        (-t * 0.11, tz + reach)
    }).collect();
    fins.fin(&tail_root, &tail_out, 0.004, fin_c);
    // First dorsal fin (tall, spiny) and a second, smaller one behind it.
    for (f0, f1, h) in [(0.5, 0.66, 0.075), (0.3, 0.4, 0.04)] {
        let root: Vec<(f32, f32)> = (0..n).map(|k| {
            let f = along(f1, f0, k);
            (pos(f, PI * 0.5).y - 0.004, z_of(f))
        }).collect();
        let outer: Vec<(f32, f32)> = (0..n).map(|k| {
            let t = k as f32 / (n - 1) as f32;
            let f = along(f1, f0, k) - 0.05 * t;
            (root[k].0 + h * (1.0 - t * 0.85), z_of(f))
        }).collect();
        fins.fin(&root, &outer, 0.004, fin_c);
    }
    // Anal fin, under the tail half.
    let root: Vec<(f32, f32)> = (0..n).map(|k| {
        let f = along(0.38, 0.28, k);
        (pos(f, -PI * 0.5).y + 0.004, z_of(f))
    }).collect();
    let outer: Vec<(f32, f32)> = (0..n).map(|k| {
        let t = k as f32 / (n - 1) as f32;
        (root[k].0 - 0.035 * (1.0 - t * 0.8), z_of(along(0.38, 0.28, k) - 0.04 * t))
    }).collect();
    fins.fin(&root, &outer, 0.004, fin_c);
    // Pectoral fins, just behind the gill covers, swept back along the flanks.
    for side in [-1.0_f32, 1.0] {
        let f = 0.76;
        let p = pos(f, if side > 0.0 { -0.15 } else { PI + 0.15 });
        let root: Vec<(f32, f32)> = (0..n).map(|k| (0.014 - 0.028 * k as f32 / (n - 1) as f32, 0.0)).collect();
        let outer: Vec<(f32, f32)> = (0..n).map(|k| {
            let t = k as f32 / (n - 1) as f32;
            // A long blade-shaped fin, its tip up the flank.
            (0.02 - 0.035 * t - 0.012 * (t * PI).sin(), 0.1 - 0.06 * t * t)
        }).collect();
        let m = fins.mark();
        fins.fin(&root, &outer, 0.003, fin_c);
        // Swept back along the side and tipped out from it.
        let basis = Basis::from_axis_angle(Vector3::UP, side * 0.45) * Basis::from_axis_angle(Vector3::BACK, side * 0.2);
        fins.transform_since(m, Transform3D::new(basis, p + Vector3::new(side * 0.004, 0.0, 0.0)));
    }

    // Eyes: a gold iris and a black pupil under a glossy dome.
    let mut eyes = Mesh::new();
    for side in [-1.0_f32, 1.0] {
        let f = 0.9;
        let a = if side > 0.0 { 0.35 } else { PI - 0.35 };
        let p = pos(f, a);
        let out = Vector3::new(side, 0.15, 0.0);
        let m = eyes.mark();
        eyes.lathe(&[(-0.002, 0.0175), (0.002, 0.0175), (0.0045, 0.014), (0.0062, 0.008), (0.0068, 0.0)], 20, (1.0, 1.0), (0.0, 0.0), &|_, _, z| {
            if z > 0.0055 { rgb(0.0, 0.0, 0.0) } else { rgb(0.9, 0.72, 0.3) }
        });
        eyes.transform_since(m, Transform3D::new(basis_facing(out), p - out.normalized() * 0.002));
    }

    let mut stick = Mesh::new();
    // A wooden stick from the hand into the tail, with twine wound round where they meet.
    let s_end = top + handle + 0.02;
    stick.lathe(&[(s_end, 0.0), (s_end, 0.0135), (body_from - 0.04, 0.011), (body_from - 0.05, 0.0)], 14, (1.0, 1.0), (0.0, 0.0), &|_, a, z| {
        let g = noise1(z * 60.0 + a.sin()) * 0.1;
        rgb(0.58 - g, 0.4 - g, 0.22 - g * 0.5)
    });
    let w0 = body_from + 0.035;
    stick.lathe(&[(w0, 0.0145), (body_from - 0.005, 0.016)], 14, (1.0, 1.0), (0.0, 0.0), &|_, a, z| {
        // Helical twine: 400 turns per metre, a triangle wave across each strand.
        let s = (((z - w0) * 400.0 + a / TAU).fract() - 0.5).abs() * 2.0;
        let v = 0.55 + 0.3 * s;
        rgb(v, v * 0.9, v * 0.75)
    });
    vec![
        Part { mesh: body.finish(), look: Look { fish: 1.0, metallic: 0.35, roughness: 0.22, sheen: 0.8, rim_glow: 0.4, tint_reflection: 0.25, ..BASE } },
        Part { mesh: fins.finish(), look: Look { rays: 9.0, roughness: 0.4, sheen: 0.3, rim_glow: 0.3, ..MATTE } },
        Part { mesh: eyes.finish(), look: Look { roughness: 0.05, sheen: 1.2, rim_glow: 0.1, ..BASE } },
        Part { mesh: stick.finish(), look: MATTE },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle is wound clockwise seen from the side its normals face (Godot's front).
    fn assert_front_facing(m: &Mesh) {
        for t in 0..m.len() / 3 {
            let p = &m.verts[t * 3..t * 3 + 3];
            let n = m.normals[t * 3] + m.normals[t * 3 + 1] + m.normals[t * 3 + 2];
            let w = (p[1] - p[0]).cross(p[2] - p[0]);
            if w.length() > 1e-9 && n.length() > 1e-6 {
                assert!(w.dot(n) <= 0.0, "triangle {t} faces away from its normals");
            }
        }
    }

    #[test]
    fn blade_has_sides_and_caps() {
        let st = stations(0.0, 1.0, 4, |f| (0.0, -0.03 * (1.0 - f), 0.003 * (1.0 - f)));
        let mut m = Mesh::new();
        m.blade(&st, 0.35, STEEL);
        // 4 spans × 5 quads × 2 triangles, plus the base cap (5); the tip is a point.
        assert_eq!(m.len(), (4 * 5 * 2 + 5) * 3);
        for n in &m.normals {
            assert!((n.length() - 1.0).abs() < 1e-3 || n.length() == 0.0);
        }
        assert_front_facing(&m);
        // The ridge's UV is where the bevel starts.
        assert!(m.uvs.iter().any(|uv| (uv.y - 0.35).abs() < 1e-6));
    }

    #[test]
    fn lathe_normals_point_out() {
        let mut m = Mesh::new();
        m.lathe(&[(0.0, 0.1), (-1.0, 0.1)], 8, (1.0, 1.0), (0.0, 0.0), &|_, _, _| STEEL);
        assert_eq!(m.len(), 8 * 6);
        for (p, n) in m.verts.iter().zip(&m.normals) {
            let radial = Vector3::new(p.x, p.y, 0.0);
            assert!(n.dot(radial) > 0.0, "{p:?} {n:?}");
        }
        assert_front_facing(&m);
    }

    #[test]
    fn tube_normals_point_out_and_poles_close() {
        // A spindle: zero radius at both ends.
        let mut m = Mesh::new();
        let pos = |f: f32, a: f32| {
            let r = (f * PI).sin() * 0.1;
            Vector3::new(a.cos() * r, a.sin() * r * 0.5, -f)
        };
        m.tube(10, 12, &pos, &|_, _| (STEEL, Vector2::ZERO));
        // The pole quads collapse to one triangle's worth, but nothing is lost in the middle.
        assert!(m.len() >= 8 * 12 * 6);
        for (p, n) in m.verts.iter().zip(&m.normals) {
            assert!((n.length() - 1.0).abs() < 1e-3, "{p:?} {n:?}");
            let radial = Vector3::new(p.x, p.y, 0.0);
            if radial.length() > 1e-4 {
                assert!(n.dot(radial) > 0.0, "{p:?} {n:?}");
            } else {
                // At the poles the normal points along the axis, out of the end.
                assert!(n.z.abs() > 0.9, "{p:?} {n:?}");
            }
        }
        assert_front_facing(&m);
    }

    #[test]
    fn fin_and_disc_face_out() {
        let mut m = Mesh::new();
        m.fin(&[(0.0, 0.0), (0.0, -0.1)], &[(0.05, 0.0), (0.05, -0.1)], 0.004, STEEL);
        m.side_disc(0.01, 0.0, 0.0, 0.005, STEEL);
        m.side_disc(-0.01, 0.0, 0.0, 0.005, STEEL);
        assert_front_facing(&m);
        // The fin's two faces point opposite ways across it.
        assert!(m.normals.iter().any(|n| n.x > 0.9) && m.normals.iter().any(|n| n.x < -0.9));
    }

    #[test]
    fn dye_is_in_alpha() {
        assert_eq!(dyed(STEEL, 1.0).a, 0.0);
        assert_eq!(dyed(STEEL, 0.25).a, 0.75);
        assert_eq!(dyed(STEEL, 0.0), STEEL);
    }

    #[test]
    fn transform_moves_only_whats_new() {
        let mut m = Mesh::new();
        m.side_disc(0.5, 0.0, 0.0, 0.5, STEEL);
        let mark = m.mark();
        m.side_disc(0.5, 0.0, 0.0, 0.5, STEEL);
        m.transform_since(mark, Transform3D::new(Basis::IDENTITY, Vector3::new(5.0, 0.0, 0.0)));
        assert!(m.verts[..mark].iter().all(|v| v.x == 0.5));
        assert!(m.verts[mark..].iter().all(|v| v.x == 5.5));
    }
}
