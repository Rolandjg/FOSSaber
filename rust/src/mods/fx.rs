//! Effects mods trigger: bursts of little models (food drops, feathers) that fly, fall, bounce
//! and shrink away, and sounds played from a spot (or flat, like UI sounds). Pooled, with a cap,
//! so a mod can't flood the scene.

use std::cell::RefCell;

use godot::classes::audio_stream_player_3d::AttenuationModel;
use godot::classes::{AudioStream, AudioStreamPlayer, AudioStreamPlayer3D, MeshInstance3D, Node3D};
use godot::prelude::*;

use super::{Burst, Model};
use crate::audio::SFX_BUS;

/// Pool caps: burst pieces, positional voices, flat voices.
const MAX_PIECES: usize = 256;
const VOICES_3D: usize = 8;
const VOICES_FLAT: usize = 4;
/// Pieces shrink away over the last part of their life (s).
const SHRINK: f32 = 0.3;

/// One flying model in the pool (`live` false = free for reuse, hidden).
struct Piece {
    node: Gd<MeshInstance3D>,
    pos: Vector3,
    vel: Vector3,
    rot: Basis,
    spin_axis: Vector3,
    spin: f32,
    size: f32,
    gravity: f32,
    bounce: f32,
    floor: f32,
    life: f32,
    age: f32,
    live: bool,
}

/// The pools and the shared RNG.
#[derive(Default)]
struct Fx {
    root: Option<Gd<Node3D>>,
    pieces: Vec<Piece>,
    voices3d: Vec<Gd<AudioStreamPlayer3D>>,
    voices_flat: Vec<Gd<AudioStreamPlayer>>,
    next3d: usize,
    next_flat: usize,
    /// Xorshift32 state (never zero).
    rng: u32,
}

thread_local! {
    static FX: RefCell<Fx> = RefCell::new(Fx { rng: 0x9e37_79b9, ..Default::default() });
}

/// Run `f` on the effects state.
fn with<R>(f: impl FnOnce(&mut Fx) -> R) -> R {
    FX.with(|fx| f(&mut fx.borrow_mut()))
}

impl Fx {
    /// Uniform 0..1 from xorshift32 (top 24 bits, exact in f32).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Uniform -1..1.
    fn signed(&mut self) -> f32 {
        self.random() * 2.0 - 1.0
    }
}

/// Effects go under `root` (the mods' scene root); called when the mods (re)load.
pub fn attach(root: Gd<Node3D>) {
    with(|fx| {
        fx.pieces.clear();
        fx.voices3d.clear();
        fx.voices_flat.clear();
        fx.root = Some(root);
    });
}

/// Forget every pooled node (the scene is going away).
pub fn detach() {
    with(|fx| {
        fx.pieces.clear();
        fx.voices3d.clear();
        fx.voices_flat.clear();
        fx.root = None;
    });
}

/// Throw `burst` out from `at` (world), roughly along `dir` (zero = all round).
pub fn burst(b: &Burst, at: Vector3, dir: Vector3) {
    if b.models.is_empty() {
        return;
    }
    with(|fx| {
        let Some(mut root) = fx.root.clone() else { return };
        // At most 64 pieces per burst.
        for k in 0..b.count.min(64) {
            let model: &Model = &b.models[k as usize % b.models.len()];
            let random = Vector3::new(fx.signed(), fx.signed(), fx.signed());
            let along = dir.normalized_or_zero();
            // Speed varies 0.6..1.4x, the upward kick 0.7..1.3x (draw order matters for the RNG).
            let speed_jitter = 0.6 + 0.8 * fx.random();
            let up_jitter = 0.7 + 0.6 * fx.random();
            let heading = (along + random * b.spread.max(0.0)).normalized_or_zero();
            let v = heading * b.speed * speed_jitter + Vector3::UP * b.up * up_jitter;
            let axis = Vector3::new(fx.signed(), fx.signed(), fx.signed()).normalized_or_zero();
            let axis = if axis == Vector3::ZERO { Vector3::UP } else { axis };
            let spin = b.spin * (0.5 + fx.random());
            let life = b.lifetime * (0.8 + 0.4 * fx.random());
            // A free piece, or a new one, or (full) the oldest.
            let i = match fx.pieces.iter().position(|p| !p.live) {
                Some(i) => i,
                None if fx.pieces.len() < MAX_PIECES => {
                    let node = model.instance();
                    root.add_child(&node);
                    fx.pieces.push(Piece {
                        node,
                        pos: at,
                        vel: Vector3::ZERO,
                        rot: Basis::IDENTITY,
                        spin_axis: Vector3::UP,
                        spin: 0.0,
                        size: 1.0,
                        gravity: 0.0,
                        bounce: 0.0,
                        floor: 0.0,
                        life: 0.0,
                        age: 0.0,
                        live: false,
                    });
                    fx.pieces.len() - 1
                }
                None => {
                    // Oldest = furthest through its life.
                    let used = |p: &Piece| p.age / p.life.max(0.01);
                    let oldest = fx.pieces.iter().enumerate().max_by(|a, b| used(a.1).total_cmp(&used(b.1)));
                    oldest.map(|(i, _)| i).unwrap()
                }
            };
            let p = &mut fx.pieces[i];
            p.node.set_mesh(&model.mesh);
            p.node.set_material_override(&model.material);
            p.pos = at;
            p.vel = v;
            // Varied start angles per piece (1.7 rad apart).
            p.rot = Basis::from_axis_angle(axis, k as f32 * 1.7);
            p.spin_axis = axis;
            p.spin = spin;
            p.size = b.size;
            p.gravity = b.gravity;
            p.bounce = b.bounce;
            p.floor = b.floor;
            p.life = life;
            p.age = 0.0;
            p.live = true;
            p.node.set_transform(Transform3D::new(p.rot.scaled(Vector3::splat(p.size)), p.pos));
            p.node.set_visible(true);
        }
    });
}

/// Advance every live piece by `dt` seconds: gravity, floor bounce, spin, end-of-life shrink.
pub fn step(dt: f32) {
    if dt <= 0.0 {
        return;
    }
    with(|fx| {
        for p in fx.pieces.iter_mut().filter(|p| p.live) {
            p.age += dt;
            if p.age >= p.life {
                p.live = false;
                p.node.set_visible(false);
                continue;
            }
            p.vel.y -= p.gravity * dt;
            p.pos += p.vel * dt;
            if p.pos.y < p.floor && p.vel.y < 0.0 {
                p.pos.y = p.floor;
                p.vel.y = -p.vel.y * p.bounce;
                // Floor friction: lose some sideways speed and spin.
                p.vel.x *= 0.6;
                p.vel.z *= 0.6;
                p.spin *= 0.5;
            }
            if p.spin != 0.0 {
                p.rot = Basis::from_axis_angle(p.spin_axis, p.spin * dt) * p.rot;
            }
            let left = p.life - p.age;
            let s = p.size * (left / SHRINK).min(1.0).max(0.001);
            // Re-orthonormalize: the spin is accumulated every frame and drifts.
            p.node.set_transform(Transform3D::new(p.rot.orthonormalized().scaled(Vector3::splat(s)), p.pos));
        }
    });
}

/// Play `stream` at `at` (world), or flat (no position) when `at` is `None`.
pub fn play(stream: &Gd<AudioStream>, at: Option<Vector3>, volume_db: f32, pitch: f32) {
    with(|fx| {
        let Some(mut root) = fx.root.clone() else { return };
        match at {
            Some(at) => {
                // Grow the pool up to the cap, then steal voices round-robin.
                if fx.voices3d.len() < VOICES_3D {
                    let mut p = AudioStreamPlayer3D::new_alloc();
                    p.set_bus(SFX_BUS);
                    p.set_attenuation_model(AttenuationModel::INVERSE_DISTANCE);
                    p.set_unit_size(3.0);
                    p.set_max_db(3.0);
                    p.set_panning_strength(0.7);
                    p.set_attenuation_filter_db(0.0);
                    root.add_child(&p);
                    fx.voices3d.push(p);
                }
                let k = fx.next3d % fx.voices3d.len();
                fx.next3d = k + 1;
                let p = &mut fx.voices3d[k];
                p.set_stream(stream);
                p.set_global_position(at);
                p.set_volume_db(volume_db);
                p.set_pitch_scale(pitch.clamp(0.05, 8.0));
                p.play();
            }
            None => {
                if fx.voices_flat.len() < VOICES_FLAT {
                    let mut p = AudioStreamPlayer::new_alloc();
                    p.set_bus(SFX_BUS);
                    root.add_child(&p);
                    fx.voices_flat.push(p);
                }
                let k = fx.next_flat % fx.voices_flat.len();
                fx.next_flat = k + 1;
                let p = &mut fx.voices_flat[k];
                p.set_stream(stream);
                p.set_volume_db(volume_db);
                p.set_pitch_scale(pitch.clamp(0.05, 8.0));
                p.play();
            }
        }
    });
}
