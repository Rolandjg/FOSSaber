//! Gel droplets, floor splats and bomb sparks on screen. The simulation is
//! [`GelSim`]; this draws it with three `MultiMesh`es (droplets and sparks as stretched spheres,
//! splats as floor quads), writing directly into pre-allocated upload buffers and skipping
//! inactive MultiMeshes completely.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{MultiMesh, MultiMeshInstance3D, Node3D, PlaneMesh, Shader, ShaderMaterial, SphereMesh};
use godot::prelude::*;

use crate::jelly::droplets::{GelSim, Rgb};

/// Shader paths for droplets, floor splats and sparks.
const DROP_SHADER: &str = "res://assets/shaders/gel_drop.gdshader";
const SPLAT_SHADER: &str = "res://assets/shaders/gel_splat.gdshader";
const SPARK_SHADER: &str = "res://assets/shaders/spark.gdshader";
/// Pool sizes; sparks share the droplet cap.
const MAX_DROPS: usize = 512;
const MAX_SPLATS: usize = 96;
/// Splats sit this far above the floor.
const SPLAT_LIFT: f32 = 0.004;
/// How much a droplet stretches along its motion, per m/s; sparks streak much more.
const STRETCH: f32 = 0.35;
const SPARK_STRETCH: f32 = 1.6;
/// Droplets glow this much on their own (the colour's alpha in the shader).
const GEL_GLOW: f32 = 0.25;
/// Floats per instance: a 3×4 transform and a colour; splats add custom data.
const DROP_FLOATS: usize = 16;
const SPLAT_FLOATS: usize = 20;

/// Draws a [`GelSim`] with one MultiMesh each for droplets, sparks and splats.
pub struct GelFx {
    sim: GelSim,
    drops: Gd<MultiMesh>,
    sparks: Gd<MultiMesh>,
    splats: Gd<MultiMesh>,
    drop_mat: Gd<ShaderMaterial>,
    spark_mat: Gd<ShaderMaterial>,
    splat_mat: Gd<ShaderMaterial>,
    /// Full-size upload buffers (every instance, drawn or not), kept between frames.
    drop_buf: PackedFloat32Array,
    spark_buf: PackedFloat32Array,
    splat_buf: PackedFloat32Array,
    /// Last visible instance counts for [drops, sparks, splats] so empty ones skip all FFI calls.
    prev_counts: [usize; 3],
}

impl GelFx {
    /// Creates the three MultiMesh nodes under `parent`, all empty.
    pub fn new(parent: &mut Gd<Node3D>) -> Self {
        // Low-poly unit sphere: droplets are tiny, 8x4 is plenty.
        let mut sphere = SphereMesh::new_gd();
        sphere.set_radius(1.0);
        sphere.set_height(2.0);
        sphere.set_radial_segments(8);
        sphere.set_rings(4);
        let sphere = sphere.upcast::<godot::classes::Mesh>();
        let (drops, drop_mat) = multimesh(parent, &sphere, DROP_SHADER, MAX_DROPS, false);
        let (sparks, spark_mat) = multimesh(parent, &sphere, SPARK_SHADER, MAX_DROPS, false);

        let mut quad = PlaneMesh::new_gd();
        quad.set_size(Vector2::new(2.0, 2.0));
        let (splats, splat_mat) = multimesh(parent, &quad.upcast(), SPLAT_SHADER, MAX_SPLATS, true);

        // A zeroed float buffer of length `n`.
        let packed = |n: usize| {
            let mut a = PackedFloat32Array::new();
            a.resize(n);
            a
        };
        Self {
            sim: GelSim::new(MAX_DROPS, MAX_SPLATS),
            drops,
            sparks,
            splats,
            drop_mat,
            spark_mat,
            splat_mat,
            drop_buf: packed(MAX_DROPS * DROP_FLOATS),
            spark_buf: packed(MAX_DROPS * DROP_FLOATS),
            splat_buf: packed(MAX_SPLATS * SPLAT_FLOATS),
            prev_counts: [0; 3],
        }
    }

    /// Materials for startup shader pre-warming: (drop, spark, splat).
    pub fn materials(&self) -> (Gd<ShaderMaterial>, Gd<ShaderMaterial>, Gd<ShaderMaterial>) {
        (self.drop_mat.clone(), self.spark_mat.clone(), self.splat_mat.clone())
    }

    /// The floor's height in field space.
    pub fn set_floor(&mut self, y: f32) {
        self.sim.floor_y = y;
    }

    /// Where there is floor to splat on (field space): x from `x.0` to `x.1`, z from `z.0` to `z.1`.
    pub fn set_floor_area(&mut self, x: (f32, f32), z: (f32, f32)) {
        self.sim.floor_area = Some([x.0, x.1, z.0, z.1]);
    }

    /// Gel droplets flung from a cut at `at`, along `swing` and off the cut plane `normal`.
    pub fn burst(&mut self, at: Vector3, swing: Vector3, normal: Vector3, color: Color, count: usize, speed: f32) {
        self.sim.burst(at, swing, normal, rgb(color), count, speed);
    }

    /// A ball of sparks at `at` (bombs).
    pub fn sparks(&mut self, at: Vector3, color: Color, count: usize) {
        self.sim.sparks(at, rgb(color), count);
    }

    /// Sparks and embers from a cut; `power` 0..1 from swing speed.
    pub fn cut_sparks(&mut self, at: Vector3, swing: Vector3, normal: Vector3, color: Color, count: usize, speed: f32, power: f32) {
        self.sim.cut_sparks(at, swing, normal, rgb(color), count, speed, power);
    }

    /// Drops every particle and splat.
    pub fn clear(&mut self) {
        self.sim.clear();
    }

    /// Advances the simulation by `dt` (s) and uploads the instance buffers.
    pub fn step(&mut self, dt: f32) {
        self.sim.step(dt);
        // Nothing alive now and nothing drawn last frame: no uploads needed.
        if self.sim.is_empty() && self.prev_counts == [0; 3] {
            return;
        }

        // Write drops and sparks directly into their PackedFloat32Array slices in one pass.
        let mut drop_count = 0usize;
        let mut spark_count = 0usize;
        {
            let drop_slice = self.drop_buf.as_mut_slice();
            let spark_slice = self.spark_buf.as_mut_slice();
            for d in &self.sim.drops {
                let speed = d.vel.length();
                let along = if speed > 1e-3 { d.vel / speed } else { Vector3::UP };
                // Orthonormal frame with Y along the motion; pick a helper axis not parallel to it.
                let helper = if along.y.abs() < 0.9 { Vector3::UP } else { Vector3::RIGHT };
                let side = along.cross(helper).normalized();
                let up = side.cross(along);
                // Radius, stretch along motion, and alpha (glow/fade) per particle kind.
                let (r, stretch, alpha) = if d.ember {
                    // Embers flicker as they burn out, each at its own rate.
                    let left = (1.0 - d.age / d.life).clamp(0.0, 1.0);
                    let rate = 18.0 + (d.size * 4000.0) % 13.0;
                    let flicker = 0.65 + 0.35 * (d.age * rate + d.size * 900.0).sin();
                    (d.size * (0.5 + 0.5 * left), 1.0 + speed * 0.4, left * flicker)
                } else if d.spark {
                    let left = (1.0 - d.age / d.life).clamp(0.0, 1.0);
                    (d.size, 1.0 + speed * SPARK_STRETCH, left.sqrt())
                } else {
                    (d.size * d.shrink(), 1.0 + speed * STRETCH, GEL_GLOW)
                };
                let basis = Basis::from_cols(side * r, along * (r * stretch), up * r);
                // Sparks and droplets go to separate buffers, packed from the front.
                let dst = if d.spark {
                    let i = spark_count;
                    spark_count += 1;
                    &mut spark_slice[i * DROP_FLOATS..(i + 1) * DROP_FLOATS]
                } else {
                    let i = drop_count;
                    drop_count += 1;
                    &mut drop_slice[i * DROP_FLOATS..(i + 1) * DROP_FLOATS]
                };
                // Layout: 12 floats of transform, then RGBA.
                write_transform(dst, basis, d.pos);
                dst[12] = d.color[0];
                dst[13] = d.color[1];
                dst[14] = d.color[2];
                dst[15] = alpha;
            }
        }
        flush(&mut self.drops, &self.drop_buf, drop_count, &mut self.prev_counts[0]);
        flush(&mut self.sparks, &self.spark_buf, spark_count, &mut self.prev_counts[1]);

        let splat_count = self.sim.splats.len();
        if splat_count > 0 {
            let splat_slice = self.splat_buf.as_mut_slice();
            for (i, s) in self.sim.splats.iter().enumerate() {
                // Spun about Y, scaled flat on the floor.
                let spin = Basis::from_axis_angle(Vector3::UP, s.angle);
                let basis = spin.scaled(Vector3::new(s.size, 1.0, s.size));
                let dst = &mut splat_slice[i * SPLAT_FLOATS..(i + 1) * SPLAT_FLOATS];
                write_transform(dst, basis, s.pos + Vector3::new(0.0, SPLAT_LIFT, 0.0));
                dst[12] = s.color[0];
                dst[13] = s.color[1];
                dst[14] = s.color[2];
                dst[15] = 1.0;
                // Custom data: shape seed, fade, two unused.
                dst[16] = s.seed;
                dst[17] = s.opacity();
                dst[18] = 0.0;
                dst[19] = 0.0;
            }
        }
        flush(&mut self.splats, &self.splat_buf, splat_count, &mut self.prev_counts[2]);
    }
}

/// Colour as the sim's plain RGB triple.
fn rgb(c: Color) -> Rgb {
    [c.r, c.g, c.b]
}

/// A transform as MultiMesh buffers store it: the 3×4 matrix row by row.
fn write_transform(dst: &mut [f32], b: Basis, o: Vector3) {
    let r = b.rows;
    dst[0] = r[0].x;
    dst[1] = r[0].y;
    dst[2] = r[0].z;
    dst[3] = o.x;
    dst[4] = r[1].x;
    dst[5] = r[1].y;
    dst[6] = r[1].z;
    dst[7] = o.y;
    dst[8] = r[2].x;
    dst[9] = r[2].y;
    dst[10] = r[2].z;
    dst[11] = o.z;
}

/// Uploads `count` instances of `packed` to `mm`; skips the FFI calls when nothing changed.
fn flush(mm: &mut Gd<MultiMesh>, packed: &PackedFloat32Array, count: usize, prev: &mut usize) {
    if count == 0 && *prev == 0 {
        return;
    }
    if count > 0 {
        mm.set_buffer(packed);
    }
    if count != *prev {
        mm.set_visible_instance_count(count as i32);
        *prev = count;
    }
}

/// A MultiMesh of `count` instances with its own shader material, added to `parent`.
/// `custom` turns on per-instance custom data.
fn multimesh(
    parent: &mut Gd<Node3D>,
    mesh: &Gd<godot::classes::Mesh>,
    shader: &str,
    count: usize,
    custom: bool,
) -> (Gd<MultiMesh>, Gd<ShaderMaterial>) {
    let mut mm = MultiMesh::new_gd();
    mm.set_transform_format(TransformFormat::TRANSFORM_3D);
    mm.set_use_colors(true);
    mm.set_use_custom_data(custom);
    mm.set_mesh(mesh);
    mm.set_instance_count(count as i32);
    mm.set_visible_instance_count(0);

    let mut mat = ShaderMaterial::new_gd();
    match try_load::<Shader>(shader) {
        Ok(s) => mat.set_shader(&s),
        Err(e) => godot_error!("[GelFx] {shader}: {e}"),
    }
    let mut node = MultiMeshInstance3D::new_alloc();
    node.set_multimesh(&mm);
    node.set_material_override(&mat);
    node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    // The instances move every frame: don't let a stale bounding box cull them.
    node.set_custom_aabb(Aabb::new(Vector3::new(-20.0, -5.0, -40.0), Vector3::new(40.0, 20.0, 60.0)));
    parent.add_child(&node);
    (mm, mat)
}
