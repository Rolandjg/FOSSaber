//! Merging lots of boxes into one mesh (light bars, panel frames), so each set is one draw call.
//!
//! Boxes get **world-aligned UVs in metres**: the top and bottom faces use (x, z), the side
//! faces use (across, down), so a texture lines up across neighbouring boxes and a material's
//! `uv1_scale` says how many metres one repeat covers. Faces are wound the way Godot draws
//! front faces (clockwise seen from the front). Tangents are generated, so normal maps work.
//!
//! [`MeshBuilder::with_extents`] also stores, per vertex, its offset from the box centre along
//! each box axis (CUSTOM0..2 .xyz, model space) with that axis's half size (.w), so a shader can
//! widen boxes that get thinner than a pixel (`arena_light.gdshader`).

use godot::classes::mesh::PrimitiveType;
use godot::classes::surface_tool::CustomFormat;
use godot::classes::{ArrayMesh, Shader, ShaderMaterial, SurfaceTool, Texture2D};
use godot::prelude::*;

/// Accumulates boxes into one triangle surface; call [`MeshBuilder::finish`] for the mesh.
pub struct MeshBuilder {
    st: Gd<SurfaceTool>,
    /// Write the per-axis box offsets into CUSTOM0..2.
    extents: bool,
}

impl Default for MeshBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MeshBuilder {
    /// An empty builder, ready for boxes.
    pub fn new() -> Self {
        let mut st = SurfaceTool::new_gd();
        st.begin(PrimitiveType::TRIANGLES);
        Self { st, extents: false }
    }

    /// An empty builder whose vertices also carry their box's axes and half sizes (CUSTOM0..2).
    pub fn with_extents() -> Self {
        let mut b = Self::new();
        for channel in 0..3 {
            b.st.set_custom_format(channel, CustomFormat::RGBA_FLOAT);
        }
        b.extents = true;
        b
    }

    /// A box of `size` centred on `xf.origin`, turned by `xf.basis`.
    pub fn add_box(&mut self, xf: Transform3D, size: Vector3) -> &mut Self {
        self.add_box_faces(xf, size, |_| true)
    }

    /// Like [`Self::add_box`], but only the faces whose local outward axis passes `keep` (unit
    /// axis vector, e.g. `Vector3::UP` for the top face): leaves out the inner caps when one long
    /// bar is built from several segments.
    pub fn add_box_faces(&mut self, xf: Transform3D, size: Vector3, keep: impl Fn(Vector3) -> bool) -> &mut Self {
        let h = size * 0.5;
        // (normal, u, v) with u x v = normal, scaled to the half sizes.
        let faces = [
            (Vector3::RIGHT * h.x, Vector3::FORWARD * h.z, Vector3::UP * h.y),
            (Vector3::LEFT * h.x, Vector3::BACK * h.z, Vector3::UP * h.y),
            (Vector3::BACK * h.z, Vector3::RIGHT * h.x, Vector3::UP * h.y),
            (Vector3::FORWARD * h.z, Vector3::LEFT * h.x, Vector3::UP * h.y),
            (Vector3::UP * h.y, Vector3::RIGHT * h.x, Vector3::FORWARD * h.z),
            (Vector3::DOWN * h.y, Vector3::RIGHT * h.x, Vector3::BACK * h.z),
        ];
        for (n, u, v) in faces {
            if keep(n.normalized()) {
                self.face(xf, h, n, u, v);
            }
        }
        self
    }

    /// An axis-aligned box from `min` to `max` (world space).
    pub fn add_aabb(&mut self, min: Vector3, max: Vector3) -> &mut Self {
        self.add_box(Transform3D::new(Basis::IDENTITY, (min + max) * 0.5), max - min)
    }

    /// One face of a box with half sizes `h`: centre `xf * n`, spanning ±u and ±v (local),
    /// facing along u × v.
    fn face(&mut self, xf: Transform3D, h: Vector3, n: Vector3, u: Vector3, v: Vector3) {
        let normal = (xf.basis * u.cross(v)).normalized();
        // Two triangles per face, clockwise from the front.
        let corners = [(-1.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        for (a, b) in corners {
            let local = n + u * a + v * b;
            let p = xf * local;
            if self.extents {
                // This corner's offset from the centre along each box axis, turned into model space.
                let axes = [Vector3::new(local.x, 0.0, 0.0), Vector3::new(0.0, local.y, 0.0), Vector3::new(0.0, 0.0, local.z)];
                for (channel, (axis, half)) in axes.into_iter().zip([h.x, h.y, h.z]).enumerate() {
                    let o = xf.basis * axis;
                    self.st.set_custom(channel as i32, Color::from_rgba(o.x, o.y, o.z, half));
                }
            }
            self.st.set_normal(normal);
            self.st.set_uv(world_uv(p, normal));
            self.st.add_vertex(p);
        }
    }

    /// Generates tangents and returns the merged mesh.
    pub fn finish(mut self) -> Gd<ArrayMesh> {
        self.st.generate_tangents();
        self.st.commit().expect("SurfaceTool::commit")
    }
}

/// UV in metres for a point on a face: (x, z) for up/down faces, (across, down) for side faces.
fn world_uv(p: Vector3, n: Vector3) -> Vector2 {
    let a = n.abs();
    if a.y >= a.x && a.y >= a.z {
        Vector2::new(p.x, p.z)
    } else if a.x >= a.z {
        Vector2::new(-p.z * n.x.signum(), -p.y)
    } else {
        Vector2::new(p.x * n.z.signum(), -p.y)
    }
}

/// A texture from `res://assets/textures/`, or `None` (with an error) if it's missing.
pub fn texture(name: &str) -> Option<Gd<Texture2D>> {
    let path = format!("res://assets/textures/{name}");
    try_load::<Texture2D>(&path).map_err(|e| godot_error!("{path}: {e}")).ok()
}

/// A material for one of our shaders in `res://assets/shaders/`.
pub fn shader_material(name: &str) -> Gd<ShaderMaterial> {
    let path = format!("res://assets/shaders/{name}");
    let mut m = ShaderMaterial::new_gd();
    match try_load::<Shader>(&path) {
        Ok(s) => m.set_shader(&s),
        Err(e) => godot_error!("{path}: {e}"),
    }
    m
}
