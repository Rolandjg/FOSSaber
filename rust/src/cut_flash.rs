//! The light of a cut (`cut_flash.gdshader`): a white-hot streak along the cut that snaps out
//! across the block and burns off in about a tenth of a second. The sparks and embers are
//! [`crate::gel_fx`]; this is the bang that goes with them.
//!
//! A small pool of quads (the shader shapes and turns them); each frame only the live ones get
//! their age uploaded.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Material, MeshInstance3D, Node3D, QuadMesh};
use godot::prelude::*;

use crate::mesh_build::shader_material;

/// Effects alive at once (cuts and bomb blasts).
const POOL: usize = 16;
/// How long the streak lasts (s), a little longer for a harder swing.
const STREAK_LIFE: (f32, f32) = (0.09, 0.13);

/// One pooled quad and its playback state.
struct Slot {
    node: Gd<MeshInstance3D>,
    age: f32,
    life: f32,
    live: bool,
}

/// Ring-buffer pool of cut/bomb flash quads.
pub struct CutFlash {
    slots: Vec<Slot>,
    next: usize,
    mesh: Gd<godot::classes::Mesh>,
    mat: Gd<Material>,
}

impl CutFlash {
    /// The quads are children of `parent`; positions are in its space.
    pub fn new(parent: &mut Gd<Node3D>) -> Self {
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::new(2.0, 2.0));
        let mesh = quad.upcast::<godot::classes::Mesh>();
        let mat = shader_material("cut_flash.gdshader").upcast::<Material>();
        let slots = (0..POOL)
            .map(|_| {
                let mut node = MeshInstance3D::new_alloc();
                node.set_mesh(&mesh);
                node.set_material_override(&mat);
                node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
                // The shader moves the corners: never cull it.
                node.set_custom_aabb(Aabb::new(Vector3::splat(-1.0), Vector3::splat(2.0)));
                node.set_visible(false);
                parent.add_child(&node);
                Slot { node, age: 0.0, life: 1.0, live: false }
            })
            .collect();
        Self { slots, next: 0, mesh, mat }
    }

    /// A copy under `parent` for shader pre-warming, spent (fx_t ≈ 1) so it draws nothing.
    pub fn warmup(&self, parent: &mut Gd<Node3D>) {
        let mut n = MeshInstance3D::new_alloc();
        n.set_mesh(&self.mesh);
        n.set_material_override(&self.mat);
        n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        n.set_custom_aabb(Aabb::new(Vector3::splat(-1.0), Vector3::splat(2.0)));
        n.set_instance_shader_parameter("fx_t", &0.9999f32.to_variant());
        parent.add_child(&n);
    }

    /// A cut at `at` along `swing` (a direction), in the note's `color`; `power` 0..1 from how
    /// hard the swing was.
    pub fn cut(&mut self, at: Vector3, swing: Vector3, color: Color, power: f32) {
        if swing.length_squared() < 1e-6 {
            return;
        }
        let power = power.clamp(0.0, 1.0);
        let life = STREAK_LIFE.0 + (STREAK_LIFE.1 - STREAK_LIFE.0) * power;
        let c = Vector3::new(color.r, color.g, color.b);
        let shader_power = 0.6 + 0.5 * power;
        self.spawn(at, c, swing.normalized(), shader_power, life, 0.0);
    }

    /// Radial crimson-amber shockwave burst when a bomb detonates.
    pub fn bomb(&mut self, at: Vector3) {
        // HDR colour (r > 1) so it blooms; kind 1 = radial burst, so the axis is unused.
        self.spawn(at, Vector3::new(1.5, 0.32, 0.22), Vector3::RIGHT, 1.45, 0.26, 1.0);
    }

    /// Takes the next slot (oldest gets reused) and starts it. `kind`: 0 = cut streak, 1 = bomb burst.
    fn spawn(&mut self, at: Vector3, color: Vector3, axis: Vector3, power: f32, life: f32, kind: f32) {
        let s = &mut self.slots[self.next];
        self.next = (self.next + 1) % POOL;
        s.age = 0.0;
        s.life = life;
        s.live = true;
        let n = &mut s.node;
        n.set_position(at);
        n.set_instance_shader_parameter("fx_t", &0.0f32.to_variant());
        n.set_instance_shader_parameter("fx_color", &color.to_variant());
        n.set_instance_shader_parameter("fx_axis", &axis.to_variant());
        n.set_instance_shader_parameter("fx_power", &power.to_variant());
        n.set_instance_shader_parameter("fx_kind", &kind.to_variant());
        n.set_visible(true);
    }

    /// Ages live flashes by `dt` (s), hides finished ones.
    pub fn step(&mut self, dt: f32) {
        for s in self.slots.iter_mut().filter(|s| s.live) {
            s.age += dt;
            if s.age >= s.life {
                s.live = false;
                s.node.set_visible(false);
                continue;
            }
            s.node.set_instance_shader_parameter("fx_t", &(s.age / s.life).to_variant());
        }
    }

    /// Hides every live flash at once.
    pub fn clear(&mut self) {
        for s in self.slots.iter_mut().filter(|s| s.live) {
            s.live = false;
            s.node.set_visible(false);
        }
    }
}
