//! Arcs on screen. Every visible arc is a ribbon of energy in one `ArrayMesh`, rebuilt
//! each frame from the song clock in one bulk upload: sampled along its [`ArcCurve`] and turned
//! to face the eye, drawn by `arc.gdshader`.
//!
//! While the arc's own saber rides along it at the hit plane ([`ArcField::riding`]), that arc
//! glows brighter and the [`NoteField`](crate::note_field::NoteField) buzzes the controller.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, MeshInstance3D, Node3D, ShaderMaterial};
use godot::prelude::*;

use crate::gameplay::arc::ArcCurve;
use crate::gameplay::geom::closest_segments;
use crate::gameplay::grid::HIT_Z;
use crate::maps::model::Hand;
use crate::mesh_build::{shader_material, texture};

/// The ribbon's full width (the glow; the core is a thin line down its middle).
const WIDTH: f32 = 0.16;
/// Samples along a whole arc (fewer for the part on screen).
const SEGMENTS: f32 = 48.0;
/// The arc disappears at this depth (just past the hit plane).
const NEAR_Z: f32 = HIT_Z + 0.15;
/// Fade-in distance from where it appears (m).
const FADE_IN: f32 = 3.0;
/// Peak ribbon opacity.
const ALPHA: f32 = 0.85;
/// A blade this close to the arc's point on the hit plane is riding it (m); fully at the inner.
const RIDE_NEAR: f32 = 0.12;
/// Past this distance (m) the blade isn't riding at all.
const RIDE_FAR: f32 = 0.32;
/// The ride glow eases in and out at this rate (1/s).
const RIDE_RATE: f32 = 12.0;

/// The map's arcs and the single mesh that draws the visible ones.
pub struct ArcField {
    /// Sorted by head time, each with its own jump: (NJS m/s, half-jump s), as due on its head.
    arcs: Vec<(ArcCurve, Hand, (f64, f64))>,
    /// Longest head-to-tail duration (s), to bound the search for live arcs.
    longest: f64,
    /// Longest half jump of any arc (s), to bound the search for spawned arcs.
    half_jump_seconds: f64,
    colors: [Color; 2],
    mesh: Gd<ArrayMesh>,
    mat: Gd<ShaderMaterial>,
    /// Whether `mesh` currently holds a surface (so clearing can be skipped).
    has_geometry: bool,
    /// Per-frame build buffers, kept to avoid reallocating.
    verts: Vec<Vector3>,
    colors_buf: Vec<Color>,
    uvs: Vec<Vector2>,
    uv2s: Vec<Vector2>,
    indices: Vec<i32>,
    /// How firmly each hand rides its arc, eased ([left, right], 0..1).
    ride: [f32; 2],
}

impl ArcField {
    /// [left, right] saber colours; used from the next redraw.
    pub fn set_colors(&mut self, colors: [Color; 2]) {
        self.colors = colors;
    }

    /// The arc material, for pipeline warm-up.
    pub fn material(&self) -> Gd<ShaderMaterial> {
        self.mat.clone()
    }

    /// Creates the (empty) arc mesh node under `parent`.
    pub fn new(parent: &mut Gd<Node3D>, colors: [Color; 2]) -> Self {
        let mesh = ArrayMesh::new_gd();
        let mut node = MeshInstance3D::new_alloc();
        node.set_mesh(&mesh);
        let mut mat = shader_material("arc.gdshader");
        if let Some(t) = texture("noise.png") {
            mat.set_shader_parameter("noise_tex", &t.to_variant());
        }
        node.set_material_override(&mat);
        node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        parent.add_child(&node);
        Self {
            arcs: Vec::new(),
            longest: 0.0,
            half_jump_seconds: 1.0,
            colors,
            mesh,
            mat,
            has_geometry: false,
            verts: Vec::with_capacity(256),
            colors_buf: Vec::with_capacity(256),
            uvs: Vec::with_capacity(256),
            uv2s: Vec::with_capacity(256),
            indices: Vec::with_capacity(512),
            ride: [0.0; 2],
        }
    }

    /// Replaces the map's arcs (sorted here), each with its (NJS, half-jump seconds); clears
    /// what's drawn.
    pub fn load(&mut self, mut arcs: Vec<(ArcCurve, Hand, (f64, f64))>) {
        arcs.sort_by(|a, b| a.0.head_time.total_cmp(&b.0.head_time));
        self.longest = arcs.iter().map(|(c, _, _)| c.tail_time - c.head_time).fold(0.0, f64::max);
        self.half_jump_seconds = arcs.iter().map(|a| a.2 .1).fold(0.0, f64::max);
        self.arcs = arcs;
        self.clear();
    }

    /// Number of arcs in the loaded map.
    pub fn len(&self) -> usize {
        self.arcs.len()
    }

    /// Removes the drawn geometry and resets the ride glow.
    pub fn clear(&mut self) {
        if self.has_geometry {
            self.mesh.clear_surfaces();
            self.has_geometry = false;
        }
        self.ride = [0.0; 2];
    }

    /// How firmly `hand`'s blade (`base` → `tip`, field space) rides one of its arcs at song time
    /// `t`: 0 (not near any) to 1 (right on the arc where it crosses the hit plane).
    pub fn riding(&self, hand: Hand, base: Vector3, tip: Vector3, t: f64) -> f32 {
        if self.arcs.is_empty() {
            return 0.0;
        }
        // Live arcs of this hand: started by `t` and not yet past their tail.
        let from = self.arcs.partition_point(|(c, _, _)| c.head_time < t - self.longest);
        let live = self.arcs[from..]
            .iter()
            .take_while(|(c, _, _)| c.head_time <= t)
            .filter(|(c, h, _)| *h == hand && t <= c.tail_time);
        // Distance from the blade to where the arc crosses the hit plane right now.
        let strength = |(c, _, _): &(ArcCurve, Hand, (f64, f64))| {
            let p = c.face_point(c.u_at(t).clamp(0.0, 1.0));
            let at = Vector3::new(p.x, p.y, HIT_Z);
            let (_, _, d2) = closest_segments(at, at, base, tip);
            ride_strength(d2.sqrt())
        };
        live.map(strength).fold(0.0, f32::max)
    }

    /// Ease the ride glow toward `targets` ([left, right]).
    pub fn set_riding(&mut self, targets: [f32; 2], dt: f32) {
        for (r, target) in self.ride.iter_mut().zip(targets) {
            *r += (target - *r) * (RIDE_RATE * dt).min(1.0);
        }
    }

    /// Redraw for song time `t`, facing `eye` (field space).
    pub fn update(&mut self, t: f64, eye: Vector3) {
        if self.arcs.is_empty() {
            if self.has_geometry {
                self.mesh.clear_surfaces();
                self.has_geometry = false;
            }
            return;
        }
        self.verts.clear();
        self.colors_buf.clear();
        self.uvs.clear();
        self.uv2s.clear();
        self.indices.clear();

        // Arcs show up a half jump before their head time; the extra 1 s covers the fly-out.
        let from = self.arcs.partition_point(|(c, _, _)| c.head_time < t - self.longest - 1.0);
        let max_hjs = self.half_jump_seconds;
        let started = self.arcs[from..].iter().take_while(|(c, _, _)| c.head_time - max_hjs <= t);
        for &(ref curve, ref hand, (njs, hjs)) in started {
            let spawn_z = HIT_Z - (njs * hjs) as f32;
            // Visible part of the curve as a parameter range a..b (0..1 over the whole arc).
            let Some((a, b)) = curve.visible_range(t, njs, hjs, NEAR_Z) else { continue };
            let n = ((SEGMENTS * (b - a)).ceil() as usize).max(2);
            let c = self.colors[*hand as usize];
            let live = curve.head_time <= t && t <= curve.tail_time;
            let ride = if live { self.ride[*hand as usize] } else { 0.0 };
            // Arc length in metres, so the texture's U runs in metres.
            let metres = ((curve.tail_time - curve.head_time) * njs) as f32;
            let base = self.verts.len() as i32;
            let point = |k: usize| curve.position(a + (b - a) * k as f32 / n as f32, t, njs, hjs);
            let mut prev = point(0);
            for k in 0..=n {
                let u = a + (b - a) * k as f32 / n as f32;
                let p = point(k);
                let next = if k < n { point(k + 1) } else { p };
                let tangent = if k < n { next - p } else { p - prev };
                // Half-width offset perpendicular to the curve and the view ray (billboard).
                let side = tangent.cross(eye - p).normalized_or_zero() * (WIDTH * 0.5);
                let alpha = ALPHA * ((p.z - spawn_z) / FADE_IN).clamp(0.0, 1.0);
                let col = Color::from_rgba(c.r, c.g, c.b, alpha);
                // UV2.x carries the ride glow to the shader.
                let uv2 = Vector2::new(ride, 0.0);
                for (offset, v) in [(-side, 0.0), (side, 1.0)] {
                    self.verts.push(p + offset);
                    self.colors_buf.push(col);
                    self.uvs.push(Vector2::new(u * metres, v));
                    self.uv2s.push(uv2);
                }
                // Quad to the next pair: two triangles.
                if k < n {
                    let i = base + (k * 2) as i32;
                    self.indices.extend_from_slice(&[i, i + 1, i + 2, i + 1, i + 3, i + 2]);
                }
                prev = p;
            }
        }
        if self.verts.is_empty() {
            if self.has_geometry {
                self.mesh.clear_surfaces();
                self.has_geometry = false;
            }
            return;
        }
        // Surface arrays indexed by ArrayType; unused slots stay nil.
        let slot = |t: ArrayType| t.ord() as usize;
        let verts = PackedVector3Array::from(self.verts.as_slice());
        let colors = PackedColorArray::from(self.colors_buf.as_slice());
        let uvs = PackedVector2Array::from(self.uvs.as_slice());
        let uv2s = PackedVector2Array::from(self.uv2s.as_slice());
        let indices = PackedInt32Array::from(self.indices.as_slice());
        let mut arrays = VarArray::new();
        arrays.resize(slot(ArrayType::MAX), &Variant::nil());
        arrays.set(slot(ArrayType::VERTEX), &verts.to_variant());
        arrays.set(slot(ArrayType::COLOR), &colors.to_variant());
        arrays.set(slot(ArrayType::TEX_UV), &uvs.to_variant());
        arrays.set(slot(ArrayType::TEX_UV2), &uv2s.to_variant());
        arrays.set(slot(ArrayType::INDEX), &indices.to_variant());
        self.mesh.clear_surfaces();
        self.mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        self.has_geometry = true;
    }
}

/// 1 within [`RIDE_NEAR`] of the arc, fading to 0 at [`RIDE_FAR`].
fn ride_strength(distance: f32) -> f32 {
    (1.0 - (distance - RIDE_NEAR) / (RIDE_FAR - RIDE_NEAR)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::ride_strength;

    #[test]
    fn riding_fades_with_distance() {
        assert_eq!(ride_strength(0.0), 1.0);
        assert_eq!(ride_strength(0.12), 1.0);
        assert!((ride_strength(0.22) - 0.5).abs() < 1e-5);
        assert_eq!(ride_strength(0.5), 0.0);
    }
}
