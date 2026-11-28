//! A glowing saber: a machined hilt, a white-hot blade with a soft glow around it, a motion
//! trail, and an analytical blade light (via shader globals) that lights up the floor, cubes,
//! and hilts without dynamic `OmniLight3D` overhead.
//!
//! Lives under a [`SaberHand`](crate::saber_hand::SaberHand), whose transform is the grip
//! pose (from a controller or a tracked hand). The blade extends along -Z.
//!
//! The hilt (from the back): a pommel with a glowing cap, a ribbed rubber grip, a collar with
//! a ring lit in the saber's colour, and a flared emitter — all merged into a single mesh (2
//! surfaces: machined body + lit accents). Shaders: `saber_hilt`, `saber_blade` (the core),
//! `saber_glow` (the chamfered camera-facing glow card) and `saber_trail`.
//!
//! Other styles ([`SaberStyle`]) swap the hilt and blade for a real object built in
//! [`saber_models`](crate::saber_models) (a katana, a giant chef's knife, a cleaver, a baguette,
//! a fish), drawn with `saber_prop.gdshader`, which keeps the saber colour as an edge glow and
//! rim light. The trail, the light and the reach stay the same whatever the style.

use std::f32::consts::TAU;

use godot::classes::base_material_3d::{Feature, ShadingMode};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    ArrayMesh, CapsuleMesh, INode3D, Material, Mesh, MeshInstance3D, Node3D, RenderingServer,
    ShaderMaterial, StandardMaterial3D,
};
use godot::prelude::*;

use crate::game::settings::SaberStyle;
use crate::gameplay::history::{BladeHistory, BladeSample};
use crate::mesh_build::shader_material;
use crate::saber_models::{self, Part};

/// Handle top sits this far forward of the grip origin.
const HANDLE_FORWARD: f32 = 0.03;
/// Blade brightness at rest and the extra added by a full flash.
const GLOW: f32 = 1.0;
const FLASH_GLOW: f32 = 1.2;
/// The blade's light: energy at rest (plus the flash) and range (m).
const LIGHT_ENERGY: f32 = 0.9;
const LIGHT_RANGE: f32 = 2.6;
/// Flash strength lost per second (full flash fades in ~0.17 s).
const FLASH_DECAY_PER_SEC: f32 = 6.0;
/// Render layers 11 and 12 hold the left and right sabers' object models.
const LEFT_PROP_LAYER: u32 = 1 << 10;
const RIGHT_PROP_LAYER: u32 = 1 << 11;

#[derive(GodotClass)]
#[class(base = Node3D, init)]
/// One saber: hilt and blade (or a style/mod model), trail, swing-speed glow and blade light.
pub struct Saber {
    #[export]
    #[init(val = Color::from_rgb(1.0, 0.15, 0.2))]
    color: Color,
    #[export]
    #[init(val = 1.0)]
    blade_length: f32,
    #[export]
    #[init(val = 0.012)]
    blade_radius: f32,
    #[export]
    #[init(val = 0.2)]
    handle_length: f32,
    /// Seconds of trail shown behind the blade.
    #[export]
    #[init(val = 0.12)]
    trail_duration: f32,
    #[init(val = BladeHistory::new(64))]
    history: BladeHistory,
    #[init(val = Vec::with_capacity(256))]
    ribbon: Vec<(Vector3, Vector3, f32)>,
    #[init(val = Vec::with_capacity(512))]
    trail_verts: Vec<Vector3>,
    #[init(val = Vec::with_capacity(512))]
    trail_uvs: Vec<Vector2>,
    trail_non_empty: bool,
    time: f64,
    flash: f32,
    /// Everything coloured by the saber: hilt, blade, glow, trail (shader `color`/`energy`).
    blade_mats: Vec<Gd<ShaderMaterial>>,
    style: SaberStyle,
    /// The style's hilt and blade (rebuilt when the style changes).
    visual: Option<Gd<Node3D>>,
    trail_mat: Option<Gd<ShaderMaterial>>,
    /// The light's energy at rest for this style.
    light_energy: f32,
    /// The lit rings on the hilt.
    accent_mat: Option<Gd<StandardMaterial3D>>,
    /// Visibility gate tagged Graphics::Medium so analytical blade light respects Graphics setting.
    light_gate: Option<Gd<Node3D>>,
    is_left: bool,
    light_published_on: bool,
    trail_mesh: Option<Gd<ArrayMesh>>,
    /// The trail is drawn (a mod's saber can turn it off).
    #[init(val = true)]
    trail_on: bool,
    /// Smoothed blade tip speed (m/s), drives visual trail intensity.
    swing_speed: f32,
    /// [`crate::mods::generation`] the visual was built for.
    mods_gen: u64,
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for Saber {
    /// Works out which hand this is, then builds the light gate, trail and visual.
    fn ready(&mut self) {
        // Side comes from the parent hand's name (`LeftSaberHand` / `RightSaberHand`).
        let parent = self.base().get_parent();
        self.is_left = parent.is_some_and(|p| p.get_name().to_string().starts_with("Left"));
        self.build();
    }

    /// Records blade motion, rebuilds the trail, fades the flash, and publishes the light.
    fn process(&mut self, delta: f64) {
        self.time += delta;
        let visible = self.base().is_visible_in_tree();
        if visible {
            let sample = BladeSample { base: self.blade_base(), tip: self.blade_tip(), time: self.time };
            self.history.push(sample);
        } else {
            self.history.clear();
        }
        self.update_trail();
        if self.trail_mat.is_some() && crate::mods::generation() != self.mods_gen {
            self.build_visual();
        }

        if self.flash > 0.0 {
            self.flash = (self.flash - FLASH_DECAY_PER_SEC * delta as f32).max(0.0);
            self.apply_energy();
        }
        self.update_swing_visuals(visible, delta as f32);
        self.publish_light(visible);
    }
}

#[godot_api]
impl Saber {
    #[func]
    /// Recolours every saber material and the hilt's lit rings.
    pub fn set_saber_color(&mut self, c: Color) {
        self.color = c;
        let v = Vector3::new(c.r, c.g, c.b).to_variant();
        for m in self.blade_mats.iter_mut() {
            m.set_shader_parameter("color", &v);
        }
        if let Some(m) = self.accent_mat.as_mut() {
            m.set_albedo(c);
            m.set_emission(c);
        }
    }

    /// Brighten the blade briefly (touch feedback that works without haptics).
    #[func]
    pub fn flash(&mut self, strength: f32) {
        self.flash = self.flash.max(strength.clamp(0.0, 1.0));
    }

    /// Forget the motion history, e.g. after the saber jumps to a new tracking source.
    #[func]
    pub fn reset_trail(&mut self) {
        self.history.clear();
    }

    /// World-space position where the blade leaves the handle.
    #[func]
    pub fn blade_base(&self) -> Vector3 {
        self.base().get_global_transform() * Vector3::new(0.0, 0.0, self.blade_start_z())
    }

    /// World-space position of the blade's tip.
    #[func]
    pub fn blade_tip(&self) -> Vector3 {
        self.base().get_global_transform() * Vector3::new(0.0, 0.0, self.blade_start_z() - self.blade_length)
    }

    #[func]
    /// Blade tip velocity (m/s), averaged over the last 30 ms.
    pub fn tip_velocity(&self) -> Vector3 {
        self.history.tip_velocity(0.03)
    }

    pub fn blade_radius(&self) -> f32 {
        self.blade_radius
    }

    pub fn history(&self) -> &BladeHistory {
        &self.history
    }
}

impl Saber {
    /// Swing something else: rebuilds the hilt and blade (no-op if it's already this style).
    pub fn set_style(&mut self, style: SaberStyle) {
        if style == self.style && self.visual.is_some() {
            return;
        }
        self.style = style;
        if self.trail_mat.is_some() {
            self.build_visual();
        }
    }

    /// This saber's render layer for its object model (by its hand: `LeftSaberHand` or not).
    fn own_layer(&self) -> u32 {
        if self.is_left { LEFT_PROP_LAYER } else { RIGHT_PROP_LAYER }
    }

    /// Local Z where the blade leaves the handle (the handle is centred on `HANDLE_FORWARD`).
    fn blade_start_z(&self) -> f32 {
        HANDLE_FORWARD - self.handle_length * 0.5
    }

    /// Publish this saber's light position and linear colour*energy into shader globals.
    fn publish_light(&mut self, visible: bool) {
        let on = visible && self.light_gate.as_ref().is_none_or(|g| g.is_visible());
        let (pos_name, col_name) = if self.is_left {
            ("saber_light_left_pos", "saber_light_left_col")
        } else {
            ("saber_light_right_pos", "saber_light_right_col")
        };
        if !on {
            if self.light_published_on {
                let mut rs = RenderingServer::singleton();
                let z = Vector4::ZERO.to_variant();
                rs.global_shader_parameter_set(pos_name, &z);
                rs.global_shader_parameter_set(col_name, &z);
                self.light_published_on = false;
            }
            return;
        }
        let top = self.blade_start_z();
        // The light sits 35% of the way up the blade.
        let local = Vector3::new(0.0, 0.0, top - self.blade_length * 0.35);
        let pos = self.base().get_global_transform() * local;
        let inv_r2 = 1.0 / (LIGHT_RANGE * LIGHT_RANGE);
        let base = self.light_energy;
        let energy = base * (1.0 + 1.5 * self.flash);
        let c = self.color;
        let mut rs = RenderingServer::singleton();
        // Packed for the shaders: (position, 1/range^2) and (colour * energy, energy).
        let pos_v = Vector4::new(pos.x, pos.y, pos.z, inv_r2);
        let col_v = Vector4::new(c.r * energy, c.g * energy, c.b * energy, energy);
        rs.global_shader_parameter_set(pos_name, &pos_v.to_variant());
        rs.global_shader_parameter_set(col_name, &col_v.to_variant());
        self.light_published_on = true;
    }

    /// Rebuilds the trail ribbon mesh from the motion history; clears it when off or too short.
    fn update_trail(&mut self) {
        let Some(mut mesh) = self.trail_mesh.clone() else { return };
        if !self.trail_on {
            if self.trail_non_empty {
                mesh.clear_surfaces();
                self.trail_non_empty = false;
            }
            return;
        }
        let duration = self.trail_duration as f64;
        self.history.trail_ribbon(self.time, duration, 0.15, 2, &mut self.ribbon);
        if self.ribbon.len() < 2 {
            if self.trail_non_empty {
                mesh.clear_surfaces();
                self.trail_non_empty = false;
            }
            return;
        }
        self.trail_verts.clear();
        self.trail_uvs.clear();
        for &(inner, outer, age) in &self.ribbon {
            self.trail_verts.push(inner);
            self.trail_uvs.push(Vector2::new(age, 0.0));
            self.trail_verts.push(outer);
            self.trail_uvs.push(Vector2::new(age, 1.0));
        }
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(self.trail_verts.as_slice()).to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(self.trail_uvs.as_slice()).to_variant());
        mesh.clear_surfaces();
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLE_STRIP, &arrays);
        self.trail_non_empty = true;
    }

    /// Pushes the current glow (rest + flash) to the blade materials and lit rings.
    fn apply_energy(&mut self) {
        let e = (GLOW + FLASH_GLOW * self.flash).to_variant();
        for m in self.blade_mats.iter_mut() {
            m.set_shader_parameter("energy", &e);
        }
        if let Some(m) = self.accent_mat.as_mut() {
            m.set_emission_energy_multiplier(2.0 + 4.0 * self.flash);
        }
    }

    /// Adds a mesh under the visual at local `z`, rotated so its Y axis runs along the blade (-Z).
    fn add_part(&mut self, mesh: &Gd<Mesh>, z: f32, mat: &Gd<Material>) -> Gd<MeshInstance3D> {
        let mut node = MeshInstance3D::new_alloc();
        node.set_mesh(mesh);
        node.set_rotation_degrees(Vector3::new(-90.0, 0.0, 0.0));
        node.set_position(Vector3::new(0.0, 0.0, z));
        node.set_material_override(mat);
        node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        match self.visual.as_mut() {
            Some(v) => v.add_child(&node),
            None => self.base_mut().add_child(&node),
        }
        node
    }

    /// Smooth blade tip velocity to drive trail brightness without emitting idle/air movement noise.
    fn update_swing_visuals(&mut self, visible: bool, dt: f32) {
        let raw_speed = if visible { self.tip_velocity().length() } else { 0.0 };
        // Fast attack, slower release (per second).
        let rate = if raw_speed > self.swing_speed { 26.0 } else { 11.0 };
        self.swing_speed += (raw_speed - self.swing_speed) * (rate * dt).min(1.0);
        if self.swing_speed < 0.02 {
            self.swing_speed = 0.0;
        }
        // 0 below 0.8 m/s, full at 6.8 m/s.
        let trail_boost = ((self.swing_speed - 0.8) / 6.0).clamp(0.0, 1.0);
        if let Some(m) = self.trail_mat.as_mut() {
            m.set_shader_parameter("swing_speed", &trail_boost.to_variant());
        }
    }

    /// The light gate, the trail, and the style's hilt and blade.
    fn build(&mut self) {
        let mut gate = Node3D::new_alloc();
        gate.set_name("BladeLightGate");
        crate::graphics::tag(&mut gate, crate::game::settings::Graphics::Medium);
        self.base_mut().add_child(&gate);
        self.light_gate = Some(gate);

        // Trail: world-space ribbon rebuilt every frame in one bulk ArrayMesh upload.
        let mut trail = MeshInstance3D::new_alloc();
        trail.set_as_top_level(true);
        let mesh = ArrayMesh::new_gd();
        trail.set_mesh(&mesh);
        let trail_mat = shader_material("saber_trail.gdshader");
        trail.set_material_override(&trail_mat);
        trail.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        self.base_mut().add_child(&trail);
        self.trail_mesh = Some(mesh);
        self.trail_mat = Some(trail_mat);
        self.build_visual();
    }

    /// (Re)builds the hilt and blade for the mod look or current style, then reapplies colour and energy.
    fn build_visual(&mut self) {
        if let Some(mut old) = self.visual.take() {
            old.queue_free();
        }
        let mut visual = Node3D::new_alloc();
        visual.set_name("Visual");
        self.base_mut().add_child(&visual);
        self.visual = Some(visual);
        self.blade_mats = self.trail_mat.iter().cloned().collect();
        self.accent_mat = None;
        self.mods_gen = crate::mods::generation();
        self.trail_on = true;
        // A mod's model replaces the whole saber (the reach and the hit test stay the same).
        if let Some(look) = crate::mods::saber_look(self.is_left) {
            let mut node = look.model.instance();
            node.set_transform(look.local);
            node.set_layer_mask(self.own_layer());
            if let Some(v) = self.visual.as_mut() {
                v.add_child(&node);
            }
            self.trail_on = look.trail;
            self.light_energy = LIGHT_ENERGY * look.light;
            let c = self.color;
            self.set_saber_color(c);
            self.apply_energy();
            return;
        }
        let (top, length, handle) = (self.blade_start_z(), self.blade_length, self.handle_length);
        let parts = match self.style {
            SaberStyle::Saber => {
                self.build_light_saber();
                Vec::new()
            }
            SaberStyle::Katana => saber_models::katana(top, length, handle),
            SaberStyle::ChefKnife => saber_models::chef_knife(top, length, handle),
            SaberStyle::Cleaver => saber_models::cleaver(top, length, handle),
            SaberStyle::Baguette => saber_models::baguette(top, length, handle),
            SaberStyle::Fish => saber_models::fish(top, length, handle),
        };
        for part in parts {
            self.add_prop(part);
        }
        // The light saber's blade is light itself; the objects only glow at the edge.
        let energy = if self.style == SaberStyle::Saber { LIGHT_ENERGY } else { LIGHT_ENERGY * 0.45 };
        self.light_energy = energy;
        let c = self.color;
        self.set_saber_color(c);
        self.apply_energy();
    }

    /// One part of an object-style saber, drawn with `saber_prop.gdshader`.
    fn add_prop(&mut self, part: Part) {
        let mut m = shader_material("saber_prop.gdshader");
        for (k, v) in part.look.params() {
            m.set_shader_parameter(k, &v.to_variant());
        }
        let mut node = MeshInstance3D::new_alloc();
        node.set_mesh(&part.mesh);
        node.set_material_override(&m);
        node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        node.set_layer_mask(self.own_layer());
        if let Some(v) = self.visual.as_mut() {
            v.add_child(&node);
        }
        self.blade_mats.push(m);
    }

    /// The classic light saber: merged hilt mesh, capsule core, and camera-facing glow card.
    fn build_light_saber(&mut self) {
        let hilt_mat = shader_material("saber_hilt.gdshader");
        let mut accent = StandardMaterial3D::new_gd();
        accent.set_shading_mode(ShadingMode::UNSHADED);
        accent.set_albedo(self.color);
        accent.set_feature(Feature::EMISSION, true);
        accent.set_emission(self.color);
        accent.set_emission_energy_multiplier(2.0);
        let accent_m = accent.clone().upcast::<Material>();
        self.accent_mat = Some(accent);

        // Merge all static hilt parts (metal, dark metal, rubber, 9 grip ribs, 2 accent rings,
        // 3 vent slots) into a single 2-surface ArrayMesh (2 draw calls instead of 20).
        let top = self.blade_start_z();
        let mut hilt_mesh = build_merged_hilt(top, self.handle_length);
        hilt_mesh.surface_set_material(0, &hilt_mat);
        hilt_mesh.surface_set_material(1, &accent_m);
        let mut hilt_node = MeshInstance3D::new_alloc();
        hilt_node.set_mesh(&hilt_mesh);
        hilt_node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        if let Some(v) = self.visual.as_mut() {
            v.add_child(&hilt_node);
        }
        self.blade_mats.push(hilt_mat);

        // Blade: the white-hot core, from the emitter out along -Z.
        let z = top - self.blade_length * 0.5;
        let mut core = CapsuleMesh::new_gd();
        core.set_radius(self.blade_radius);
        core.set_height(self.blade_length);
        core.set_radial_segments(16);
        core.set_rings(6);
        let mut blade_mat = shader_material("saber_blade.gdshader");
        let _ = self.add_part(&core.upcast(), z, &blade_mat.clone().upcast());

        // The glow around it (an 8-vertex chamfered capsule billboard; skips empty corner pixels).
        let glow_mesh = glow_card_mesh(self.blade_length);
        let mut glow_mat = shader_material("saber_glow.gdshader");
        glow_mat.set_shader_parameter("length_m", &self.blade_length.to_variant());
        glow_mat.set_shader_parameter("radius", &0.11f32.to_variant());
        let mut glow = self.add_part(&glow_mesh.upcast(), z, &glow_mat.clone().upcast());
        // It moves its own vertices toward the camera; never cull it.
        glow.set_custom_aabb(Aabb::new(Vector3::splat(-1.5), Vector3::splat(3.0)));
        blade_mat.set_render_priority(0);
        self.blade_mats.push(blade_mat);
        self.blade_mats.push(glow_mat);
    }
}

/// 8-vertex chamfered capsule billboard for `saber_glow.gdshader`.
/// Encloses the full circular caps (tangent octagon: tan(22.5°) ≈ 0.4142) while trimming the
/// 4 empty square corners of a plain quad. `UV.x` carries the cap extension factor (0.42..1.0).
fn glow_card_mesh(length_m: f32) -> Gd<ArrayMesh> {
    let hy = 0.5 * length_m;
    let verts = [
        Vector3::new(-0.21, -hy, 0.0),
        Vector3::new(0.21, -hy, 0.0),
        Vector3::new(-0.50, -hy, 0.0),
        Vector3::new(0.50, -hy, 0.0),
        Vector3::new(-0.50, hy, 0.0),
        Vector3::new(0.50, hy, 0.0),
        Vector3::new(-0.21, hy, 0.0),
        Vector3::new(0.21, hy, 0.0),
    ];
    let uvs = [
        Vector2::new(1.0, 0.0),
        Vector2::new(1.0, 0.0),
        Vector2::new(0.42, 0.0),
        Vector2::new(0.42, 0.0),
        Vector2::new(0.42, 1.0),
        Vector2::new(0.42, 1.0),
        Vector2::new(1.0, 1.0),
        Vector2::new(1.0, 1.0),
    ];
    let indices: [i32; 18] = [0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4, 4, 5, 7, 4, 7, 6];
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(verts.as_slice()).to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(uvs.as_slice()).to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(indices.as_slice()).to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// Surface builder for the merged lightsaber hilt (axis along -Z).
#[derive(Default)]
struct HiltSurface {
    verts: Vec<Vector3>,
    normals: Vec<Vector3>,
    colors: Vec<Color>,
    uvs: Vec<Vector2>,
    indices: Vec<i32>,
}

impl HiltSurface {
    /// Adds a vertex (UV carries metallic/roughness) and returns its index.
    fn v(&mut self, p: Vector3, n: Vector3, color: Color, metal_rough: Vector2) -> i32 {
        self.verts.push(p);
        self.normals.push(n);
        self.colors.push(color);
        self.uvs.push(metal_rough);
        self.verts.len() as i32 - 1
    }

    /// Adds a triangle wound so its front face points along `out`.
    fn tri(&mut self, a: i32, b: i32, c: i32, out: Vector3) {
        let [pa, pb, pc] = [a, b, c].map(|i| self.verts[i as usize]);
        // Godot front faces are clockwise from outside: (pb-pa) x (pc-pa) points inward.
        if (pb - pa).cross(pc - pa).dot(out) > 0.0 {
            self.indices.extend([a, c, b]);
        } else {
            self.indices.extend([a, b, c]);
        }
    }

    /// Tapered cylinder along Z from `z0` (radius `r0`) to `z1` (radius `r1`), capped at both ends.
    fn add_cylinder(&mut self, z0: f32, z1: f32, r0: f32, r1: f32, segs: usize, color: Color, mr: Vector2) {
        let dz = z1 - z0;
        let dr = r1 - r0;
        let len = (dz * dz + dr * dr).sqrt().max(1e-6);
        // Side normal: perpendicular to the slanted wall in the (r, z) plane, pointing outward.
        let sign = if dz < 0.0 { 1.0 } else { -1.0 };
        let nz = -dr / len * sign;
        let nr = dz.abs() / len;

        let mut ring0 = Vec::with_capacity(segs + 1);
        let mut ring1 = Vec::with_capacity(segs + 1);
        for k in 0..=segs {
            let a = TAU * k as f32 / segs as f32;
            let (ca, sa) = (a.cos(), a.sin());
            let n = Vector3::new(ca * nr, sa * nr, nz).normalized();
            ring0.push(self.v(Vector3::new(ca * r0, sa * r0, z0), n, color, mr));
            ring1.push(self.v(Vector3::new(ca * r1, sa * r1, z1), n, color, mr));
        }
        for k in 0..segs {
            let a = TAU * (k as f32 + 0.5) / segs as f32;
            let out = Vector3::new(a.cos(), a.sin(), 0.0);
            self.tri(ring0[k], ring0[k + 1], ring1[k + 1], out);
            self.tri(ring0[k], ring1[k + 1], ring1[k], out);
        }
        // Caps.
        // Each cap faces away from the other end.
        let out_z0 = if z0 >= z1 { 1.0 } else { -1.0 };
        let out_z1 = if z1 >= z0 { 1.0 } else { -1.0 };
        for (z, r, out_z) in [(z0, r0, out_z0), (z1, r1, out_z1)] {
            let n = Vector3::new(0.0, 0.0, out_z);
            let c = self.v(Vector3::new(0.0, 0.0, z), n, color, mr);
            let mut rim = Vec::with_capacity(segs + 1);
            for k in 0..=segs {
                let a = TAU * k as f32 / segs as f32;
                rim.push(self.v(Vector3::new(a.cos() * r, a.sin() * r, z), n, color, mr));
            }
            for k in 0..segs {
                self.tri(c, rim[k], rim[k + 1], n);
            }
        }
    }

    /// Torus centred at `(0, 0, z)` lying in the XY plane (around the Z axis).
    fn add_torus(&mut self, z: f32, inner: f32, outer: f32, rings: usize, segs: usize, color: Color, mr: Vector2) {
        let major = (inner + outer) * 0.5;
        let minor = (outer - inner) * 0.5;
        let mut grid = Vec::with_capacity((rings + 1) * (segs + 1));
        for i in 0..=rings {
            let a = TAU * i as f32 / rings as f32;
            let (ca, sa) = (a.cos(), a.sin());
            let rad = Vector3::new(ca, sa, 0.0);
            let center = Vector3::new(ca * major, sa * major, z);
            for j in 0..=segs {
                let b = TAU * j as f32 / segs as f32;
                let n = (rad * b.cos() + Vector3::new(0.0, 0.0, b.sin())).normalized();
                grid.push(self.v(center + n * minor, n, color, mr));
            }
        }
        let stride = segs + 1;
        for i in 0..rings {
            for j in 0..segs {
                let a = grid[i * stride + j];
                let b = grid[(i + 1) * stride + j];
                let c = grid[(i + 1) * stride + j + 1];
                let d = grid[i * stride + j + 1];
                let out = self.normals[a as usize] + self.normals[c as usize];
                self.tri(a, b, c, out);
                self.tri(a, c, d, out);
            }
        }
    }

    /// Mesh arrays for this surface; vertex colour and UV only if `with_color_uv`.
    fn to_arrays(&self, with_color_uv: bool) -> VarArray {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(self.verts.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(self.normals.as_slice()).to_variant());
        if with_color_uv {
            arrays.set(ArrayType::COLOR.ord() as usize, &PackedColorArray::from(self.colors.as_slice()).to_variant());
            arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(self.uvs.as_slice()).to_variant());
        }
        arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(self.indices.as_slice()).to_variant());
        arrays
    }
}

/// Hilt geometry, back to front: `body` (metal/rubber) and `lit` (accent-coloured) surfaces.
fn build_merged_hilt_surfaces(top: f32, handle_length: f32) -> (HiltSurface, HiltSurface) {
    let metal = (Color::from_rgb(0.62, 0.63, 0.66), Vector2::new(1.0, 0.28));
    let dark_metal = (Color::from_rgb(0.12, 0.12, 0.13), Vector2::new(0.9, 0.35));
    let rubber = (Color::from_rgb(0.035, 0.035, 0.04), Vector2::new(0.0, 0.75));
    let accent = (Color::WHITE, Vector2::ZERO);

    let mut body = HiltSurface::default();
    let mut lit = HiltSurface::default();

    let bottom = top + handle_length;
    let l = handle_length;
    // Pommel: chunky end cap + glowing centre.
    body.add_cylinder(bottom, bottom - 0.022, 0.017, 0.022, 24, metal.0, metal.1);
    lit.add_cylinder(bottom + 0.002, bottom - 0.004, 0.009, 0.009, 20, accent.0, accent.1);
    // Grip: rubber + 9 ribs.
    let grip0 = bottom - 0.022;
    let grip1 = top + l * 0.36;
    body.add_cylinder(grip0, grip1, 0.0175, 0.0175, 24, rubber.0, rubber.1);
    let ribs = 9;
    for k in 0..ribs {
        let z = grip0 + (grip1 - grip0) * (k as f32 + 0.5) / ribs as f32;
        body.add_torus(z, 0.0165, 0.0195, 20, 6, rubber.0, rubber.1);
    }
    // Collar + lit ring + dark emitter neck + flared metal emitter.
    body.add_cylinder(grip1, grip1 - 0.012, 0.02, 0.02, 24, metal.0, metal.1);
    lit.add_cylinder(grip1 - 0.012, grip1 - 0.02, 0.0205, 0.0205, 24, accent.0, accent.1);
    body.add_cylinder(grip1 - 0.02, grip1 - 0.03, 0.02, 0.02, 24, metal.0, metal.1);
    body.add_cylinder(grip1 - 0.03, top + 0.012, 0.019, 0.017, 24, dark_metal.0, dark_metal.1);
    body.add_cylinder(top + 0.012, top, 0.017, 0.024, 24, metal.0, metal.1);
    // 3 vent slots on the emitter.
    for k in 0..3 {
        let z = grip1 - 0.04 - k as f32 * 0.012;
        lit.add_torus(z, 0.0172, 0.0186, 20, 4, accent.0, accent.1);
    }
    (body, lit)
}

/// The hilt as one ArrayMesh: surface 0 is the body, surface 1 the lit accents.
fn build_merged_hilt(top: f32, handle_length: f32) -> Gd<ArrayMesh> {
    let (body, lit) = build_merged_hilt_surfaces(top, handle_length);
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &body.to_arrays(true));
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &lit.to_arrays(false));
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_hilt_faces_point_out() {
        let (body, lit) = build_merged_hilt_surfaces(-0.07, 0.2);
        for s in [&body, &lit] {
            assert!(!s.indices.is_empty());
            for t in s.indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| s.verts[i as usize]);
                let avg_n = (s.normals[t[0] as usize] + s.normals[t[1] as usize] + s.normals[t[2] as usize]).normalized();
                // Godot front faces are clockwise: -(b-a) x (c-a) points outward.
                let facing = -(b - a).cross(c - a);
                assert!(facing.dot(avg_n) >= -1e-5, "inward triangle on hilt: {a:?} {b:?} {c:?}");
            }
        }
    }
}
