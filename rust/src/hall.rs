//! The hall: the track runs down the middle of a vast, dark interior (`hall.gdshader`).
//!
//! Only a few big, plain shapes, repeated: a colonnade of colossal square piers far out on
//! either side, a vault rib arching high over the track from each pair, and a long beam along
//! each colonnade where the ribs spring from it. Nothing is lit by its own light; the show's
//! lights reveal bits of it, and everything sinks into the black with distance and height, so
//! it reads as a huge space rather than a lit room.
//!
//! All one mesh: one draw call. Deterministic.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, Material, MeshInstance3D, Node3D};
use godot::prelude::*;

use crate::mesh_build::{shader_material, texture};

/// The piers' inner faces stand this far out from the centre line (m), every `BAY` metres.
const PIER_X: f32 = 19.0;
/// Pier footprint (x, z) in metres.
const PIER_SIZE: Vector2 = Vector2::new(3.2, 3.2);
const BAY: f32 = 18.0;
/// From behind the player to far down the hall (z).
const BAYS_Z: (f32, f32) = (24.0, -220.0);
/// Piers stand from the floor to high above (y); the ribs spring at `SPRING_Y` and peak at
/// `APEX_Y`.
const PIER_Y: (f32, f32) = (crate::arena::FLOOR_Y - 0.5, 60.0);
const SPRING_Y: f32 = 16.0;
const APEX_Y: f32 = 38.0;
/// Rib cross-section: across (along z) and deep (toward the arch's centre).
const RIB: Vector2 = Vector2::new(1.4, 2.2);
/// Straight boxes per rib.
const RIB_SEGMENTS: usize = 18;
/// The long beam along each colonnade at the springing line: height and depth.
const BEAM: Vector2 = Vector2::new(2.4, 1.6);

/// Vertex arrays for the whole hall, filled box by box. UV2 = (face width, random seed) for the shader.
#[derive(Default)]
struct Shapes {
    verts: PackedVector3Array,
    normals: PackedVector3Array,
    uvs: PackedVector2Array,
    uv2s: PackedVector2Array,
    indices: PackedInt32Array,
}

impl Shapes {
    /// One face: centre `c`, spanning ±`u` (across) and ±`v` (along), facing `u × v`.
    /// UVs are metres; `along0` offsets V so stacked faces continue the texture.
    fn quad(&mut self, c: Vector3, u: Vector3, v: Vector3, along0: f32, seed: f32) {
        let n = u.cross(v).normalized();
        let (w, l) = (u.length() * 2.0, v.length() * 2.0);
        let base = self.verts.len() as i32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            self.verts.push(c + u * a + v * b);
            self.normals.push(n);
            self.uvs.push(Vector2::new((a + 1.0) * 0.5 * w, along0 + (b + 1.0) * 0.5 * l));
            self.uv2s.push(Vector2::new(w, seed));
        }
        // Two triangles, clockwise seen from the front (Godot's front face).
        for k in [0, 2, 1, 0, 3, 2] {
            self.indices.push(base + k);
        }
    }

    /// A box of `size` (x, y = length, z) centred at `c`, turned by `basis`; UVs run along y.
    fn block(&mut self, c: Vector3, basis: Basis, size: Vector3, along0: f32, seed: f32) {
        let h = size * 0.5;
        let (x, y, z) = (basis.col_a() * h.x, basis.col_b() * h.y, basis.col_c() * h.z);
        self.quad(c + x, -z, y, along0, seed);
        self.quad(c - x, z, y, along0, seed);
        self.quad(c + z, x, y, along0, seed);
        self.quad(c - z, -x, y, along0, seed);
        // End caps.
        self.quad(c + y, z, x, 0.0, seed);
        self.quad(c - y, x, z, 0.0, seed);
    }

    /// Packs everything into a single-surface mesh.
    fn mesh(self) -> Gd<ArrayMesh> {
        let slot = |t: ArrayType| t.ord() as usize;
        let mut arrays = VarArray::new();
        arrays.resize(slot(ArrayType::MAX), &Variant::nil());
        arrays.set(slot(ArrayType::VERTEX), &self.verts.to_variant());
        arrays.set(slot(ArrayType::NORMAL), &self.normals.to_variant());
        arrays.set(slot(ArrayType::TEX_UV), &self.uvs.to_variant());
        arrays.set(slot(ArrayType::TEX_UV2), &self.uv2s.to_variant());
        arrays.set(slot(ArrayType::INDEX), &self.indices.to_variant());
        let mut mesh = ArrayMesh::new_gd();
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        mesh
    }
}

/// A point on the rib's arch, `s` from 0 (left springing) to 1 (right springing): a pointed
/// arch, two circular arcs meeting at the apex.
fn arch(s: f32) -> Vector2 {
    let half = PIER_X;
    let rise = APEX_Y - SPRING_Y;
    // Each arc's centre sits on the springing line, on the far side, so the two meet at a point.
    let r = (half * half + rise * rise) / (2.0 * half);
    // Left half runs springing -> apex as t 0..1; the right half mirrors it.
    let (side, t) = if s < 0.5 { (-1.0, s * 2.0) } else { (1.0, (1.0 - s) * 2.0) };
    // The arc from the springing (angle 0 from its centre) up to the apex.
    let centre_x = side * (half - r);
    let top = (rise / r).asin();
    let a = top * t;
    Vector2::new(centre_x + side * r * a.cos(), SPRING_Y + r * a.sin())
}

/// Builds the hall mesh and adds it as a node under `root`.
pub fn build(root: &mut Gd<Node3D>) {
    let mut m = Shapes::default();
    let mut seed = 0.37_f32;
    // Cheap deterministic pseudo-random sequence in 0..1, one value per block.
    let mut next_seed = || {
        seed = (seed * 7.31 + 0.123).fract();
        seed
    };
    let length = PIER_Y.1 - PIER_Y.0;
    let floor_y = crate::arena::FLOOR_Y;
    let side_x = crate::arena::SIDE_LINE_X;
    let mut z = BAYS_Z.0;
    let mut bay_idx: usize = 0;
    while z > BAYS_Z.1 {
        for side in [-1.0_f32, 1.0] {
            let pier_cx = side * (PIER_X + PIER_SIZE.x * 0.5);
            let c = Vector3::new(pier_cx, (PIER_Y.0 + PIER_Y.1) * 0.5, z);
            let pier_size = Vector3::new(PIER_SIZE.x, length, PIER_SIZE.y);
            m.block(c, Basis::IDENTITY, pier_size, PIER_Y.0, next_seed());

            // Two-step plinth at the pier's foot.
            m.block(
                Vector3::new(pier_cx - side * 0.25, floor_y + 0.75, z),
                Basis::IDENTITY,
                Vector3::new(PIER_SIZE.x + 1.1, 1.5, PIER_SIZE.y + 1.1),
                floor_y,
                next_seed(),
            );
            m.block(
                Vector3::new(pier_cx - side * 0.12, floor_y + 1.9, z),
                Basis::IDENTITY,
                Vector3::new(PIER_SIZE.x + 0.55, 0.85, PIER_SIZE.y + 0.55),
                floor_y + 1.5,
                next_seed(),
            );

            // Pilaster on the pier's inner face, floor to springing line.
            m.block(
                Vector3::new(side * (PIER_X - 0.28), (floor_y + SPRING_Y) * 0.5, z),
                Basis::IDENTITY,
                Vector3::new(0.6, SPRING_Y - floor_y, 1.15),
                floor_y,
                next_seed(),
            );

            // Collar band around the pier at mid height.
            m.block(
                Vector3::new(pier_cx - side * 0.16, 6.2, z),
                Basis::IDENTITY,
                Vector3::new(PIER_SIZE.x + 0.72, 0.95, PIER_SIZE.y + 0.72),
                5.7,
                next_seed(),
            );

            // Corbel capital block where the vault rib springs from the pier.
            m.block(
                Vector3::new(side * (PIER_X - 0.55), SPRING_Y - 0.65, z),
                Basis::IDENTITY,
                Vector3::new(1.5, 1.5, PIER_SIZE.y + 0.5),
                SPRING_Y - 1.4,
                next_seed(),
            );

            // Every other bay (not the far end): an outer buttress tower, leaning slightly in.
            if bay_idx % 2 == 1 && z > -180.0 {
                let outer_x = side * 38.5;
                let h = 52.0;
                m.block(
                    Vector3::new(outer_x, floor_y + h * 0.5, z),
                    Basis::from_axis_angle(Vector3::BACK, side * 0.045),
                    Vector3::new(4.2, h, 4.8),
                    floor_y,
                    next_seed(),
                );
                // Flying buttress from the tower to the pier near the springing line.
                let from = Vector3::new(outer_x - side * 1.8, SPRING_Y + 2.5, z);
                let to = Vector3::new(pier_cx + side * 1.2, SPRING_Y - 0.8, z);
                let d = to - from;
                let dir = d.normalized();
                let basis = Basis::from_cols(dir.cross(Vector3::BACK), dir, Vector3::BACK);
                let size = Vector3::new(1.1, d.length() + 0.8, 1.3);
                m.block((from + to) * 0.5, basis, size, 0.0, next_seed());
            }

            // Angled emitter pod on the floor rail, near part of the hall only.
            if z < -5.0 && z > -115.0 {
                m.block(
                    Vector3::new(side * side_x, floor_y + 0.28, z),
                    Basis::from_axis_angle(Vector3::BACK, side * 0.28),
                    Vector3::new(0.85, 0.56, 1.4),
                    0.0,
                    next_seed(),
                );
            }
        }
        // The rib: straight segments along the arch, each a box turned to follow it.
        let s0 = next_seed();
        for k in 0..RIB_SEGMENTS {
            let a = arch(k as f32 / RIB_SEGMENTS as f32);
            let b = arch((k + 1) as f32 / RIB_SEGMENTS as f32);
            let d = b - a;
            // A little overlap so the joints don't gap.
            let len = d.length() + RIB.y * 0.35;
            let dir = Vector3::new(d.x, d.y, 0.0).normalized();
            // Right-handed (x = y × z), so the faces wind the right way round.
            let basis = Basis::from_cols(dir.cross(Vector3::BACK), dir, Vector3::BACK);
            let mid = (a + b) * 0.5;
            let size = Vector3::new(RIB.y, len, RIB.x);
            m.block(Vector3::new(mid.x, mid.y, z), basis, size, k as f32 * len, s0);
        }
        // Diagonal struts from this rib's haunches to the next bay's apex (not the last bay,
        // and only over the middle stretch of the hall).
        let has_next_bay = z - BAY > BAYS_Z.1;
        if has_next_bay && z <= 6.0 && z >= -145.0 {
            let p_l = arch(0.22);
            let p_r = arch(0.78);
            let p_top = arch(0.5);
            for (from, to) in [
                (Vector3::new(p_l.x, p_l.y, z), Vector3::new(p_top.x, p_top.y, z - BAY)),
                (Vector3::new(p_r.x, p_r.y, z), Vector3::new(p_top.x, p_top.y, z - BAY)),
            ] {
                let d = to - from;
                let dir = d.normalized();
                // Frame with Y along the strut; helper axis avoids a degenerate cross product.
                let up_ref = if dir.y.abs() > 0.9 { Vector3::RIGHT } else { Vector3::UP };
                let x = dir.cross(up_ref).normalized();
                let z_ax = x.cross(dir);
                let basis = Basis::from_cols(x, dir, z_ax);
                let size = Vector3::new(0.65, d.length() + 0.5, 0.75);
                m.block((from + to) * 0.5, basis, size, 0.0, s0);
            }
        }
        bay_idx += 1;
        z -= BAY;
    }
    // Beams along the colonnades and a ridge along the apexes, a little past the first/last bay.
    let (z0, z1) = (BAYS_Z.0 + 4.0, BAYS_Z.1 - 4.0);
    // Y runs down the hall (-z), so a box's "length" is along the track.
    let beam_basis = Basis::from_cols(Vector3::FORWARD.cross(Vector3::DOWN), Vector3::FORWARD, Vector3::DOWN);
    for side in [-1.0_f32, 1.0] {
        let x = side * (PIER_X - BEAM.y * 0.5 + 0.2);
        let c = Vector3::new(x, SPRING_Y - BEAM.x * 0.5, (z0 + z1) * 0.5);
        m.block(c, beam_basis, Vector3::new(BEAM.y, z0 - z1, BEAM.x), 0.0, next_seed());
    }
    m.block(
        Vector3::new(0.0, APEX_Y + 0.2, (z0 + z1) * 0.5),
        beam_basis,
        Vector3::new(1.8, z0 - z1, 2.2),
        0.0,
        next_seed(),
    );

    // Curbs and keel rails along the glass track.
    let (t_far, t_near) = crate::arena::TRACK_Z;
    let t_len = t_near - t_far;
    let t_mid = (t_far + t_near) * 0.5;
    for side in [-1.0_f32, 1.0] {
        // Curb just outside the track edge.
        m.block(
            Vector3::new(side * (crate::arena::TRACK_HALF_X + 0.16), -0.04, t_mid),
            beam_basis,
            Vector3::new(0.22, t_len, 0.12),
            0.0,
            next_seed(),
        );
        // Keel rail under the track edge.
        m.block(
            Vector3::new(side * (crate::arena::TRACK_HALF_X - 0.15), -0.32, t_mid),
            beam_basis,
            Vector3::new(0.26, t_len, 0.48),
            0.0,
            next_seed(),
        );
    }
    // Cross-ties beneath the glass track every 9 metres.
    let mut tz = 24.0_f32;
    while tz >= -108.0 {
        m.block(
            Vector3::new(0.0, -0.45, tz),
            Basis::from_cols(Vector3::UP, Vector3::RIGHT, Vector3::BACK),
            Vector3::new(0.32, crate::arena::TRACK_HALF_X * 2.0 + 0.35, 0.4),
            0.0,
            next_seed(),
        );
        tz -= 9.0;
    }
    // Platform wings either side of where the player stands.
    for side in [-1.0_f32, 1.0] {
        let wing_x = side * (crate::arena::TRACK_HALF_X + 0.62);
        m.block(
            Vector3::new(wing_x, -0.07, 0.15),
            Basis::from_axis_angle(Vector3::BACK, side * 0.16),
            Vector3::new(0.92, 0.14, 3.4),
            0.0,
            next_seed(),
        );
        // Fin angled forward, toward the curb.
        m.block(
            Vector3::new(side * (crate::arena::TRACK_HALF_X + 0.40), -0.09, -2.2),
            Basis::from_axis_angle(Vector3::UP, -side * 0.24),
            Vector3::new(0.45, 0.12, 1.9),
            0.0,
            next_seed(),
        );
    }

    let mut mat = shader_material("hall.gdshader");
    if let Some(noise) = texture("noise.png") {
        mat.set_shader_parameter("noise_tex", &noise.to_variant());
    }
    let mut node = MeshInstance3D::new_alloc();
    node.set_name("Hall");
    node.set_mesh(&m.mesh());
    node.set_material_override(&mat.upcast::<Material>());
    node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    root.add_child(&node);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arch_springs_from_the_piers_and_peaks_over_the_track() {
        let (l, top, r) = (arch(0.0), arch(0.5), arch(1.0));
        assert!((l - Vector2::new(-PIER_X, SPRING_Y)).length() < 1e-3, "{l:?}");
        assert!((r - Vector2::new(PIER_X, SPRING_Y)).length() < 1e-3, "{r:?}");
        assert!(top.x.abs() < 1e-3 && (top.y - APEX_Y).abs() < 1e-3, "{top:?}");
        // Rises all the way to the top.
        for k in 0..10 {
            assert!(arch(k as f32 * 0.05).y < arch((k + 1) as f32 * 0.05).y + 1e-4);
        }
    }
}
