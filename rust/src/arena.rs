//! The arena: the track runs down the middle of a vast, dark hall ([`crate::hall`]), lit only
//! by the lights the map's light show plays ([`LightShow`]). The hall's piers and ribs stay in
//! shadow until the show's peaks sweep across them. A few metres below the track a dark basin
//! (`floor.gdshader`) stretches off into the black; track, floor and hall all fade into one
//! dark fog colour.
//!
//! All procedural. Each light group has its own materials, and every frame each group's colour
//! goes through a steep peak curve, so the scene stays dark until the loud parts:
//! - **back lights**: curved portal arches far down the hall, and a distant haze sheet,
//! - **ring lights**: a tunnel of curved light arcs around the track, which spin and zoom,
//! - **back lights** also drive the **scanners**: thin beams from the far end of the hall that
//!   shine down the track toward the player and re-aim on every back-light cue,
//! - **left / right lights**: sweeping lasers and thin vertical slits on the piers,
//! - **centre lights**: thin lines high under the colonnade beams,
//! - **left / right extra lights**: laser projectors on stands along both sides of the track,
//!   down in the basin, each throwing a fan of beams up and over the track; maps that don't use
//!   the extra lights show the side lasers' light there ([`LightShow`]).
//!
//! Every laser uses `laser_line.gdshader`: thin collimated beams with a hot core, the way real
//! show lasers look through haze, rather than wide glowing cones.
//!
//! **Song energy**: while a song plays, the music's spectrum ([`EnergyMeter`]) both moves the
//! ring tunnel and gates the overall arena luminance so verses stay dark and peaks surge bright.
//!
//! In the menus (and once a song is over) the arena breathes faintly in the saber colours; a
//! song's show blends in over half a second when it starts. The overall light colour also goes
//! to the jelly shaders (the `jelly_env_light` global) and each group's colour to its own global
//! (`arena_light_*`). *Reduce flashing* plays the calm show and low-passes every colour.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::base_material_3d::ShadingMode;
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{
    ArrayMesh, Environment, INode3D, Material, Mesh, MeshInstance3D, MultiMesh, MultiMeshInstance3D, Node3D, PlaneMesh,
    QuadMesh, RenderingServer, ShaderMaterial, StandardMaterial3D, WorldEnvironment,
};
use godot::prelude::*;

use crate::game::energy::EnergyMeter;
use crate::game::lightshow::{lerp, scale, scanner_target, smooth_toward, LightShow, Palette, Rgb, BLACK};
use crate::game::settings::Graphics;
use crate::graphics;
use crate::maps::model::{Beatmap, Hand, LightGroup};
use crate::mesh_build::{shader_material, texture, MeshBuilder};
use crate::song_player::{PlayState, SongPlayer};

/// The global shader parameter the jelly shaders read (declared in project.godot).
pub const ENV_LIGHT_GLOBAL: &str = "jelly_env_light";
/// The global shader parameter carrying live song energy (x = intensity, y = bass, z = highs, w = wake wave).
pub const ENERGY_GLOBAL: &str = "arena_energy";
/// The global shader parameter carrying the rave layer: rgb = current strobe flash colour (already
/// scaled by its strength), w = how far the song's energy has lifted the whole scene (0..1).
pub const RAVE_GLOBAL: &str = "arena_rave";
/// One global per base light group (declared in project.godot), in [`LightGroup::ALL`] order;
/// the extra groups have none.
const GROUP_GLOBALS: [&str; 5] =
    ["arena_light_back", "arena_light_ring", "arena_light_left", "arena_light_right", "arena_light_center"];

/// Ring tunnel: number of rings, height of their centre (m), and the nearest ring's z at rest.
const RING_COUNT: usize = 16;
const RING_Y: f32 = 2.5;
const RING_NEAR_Z: f32 = -16.0;
/// Ring spacing (m), close and zoomed out.
const RING_GAP: (f32, f32) = (4.0, 6.5);
/// At full song intensity the nearest ring comes in to here (just behind the player, so they
/// stand inside the tunnel) and the spacing closes up by this fraction.
const RING_IN_Z: f32 = 2.5;
const RING_IN_GAP: f32 = 0.3;
/// Ring arc radius and strip width (m).
const RING_RADIUS: f32 = 6.1;
const RING_STRIP: f32 = 0.10;

/// The hall floor's height (m): below the bottom of the ring tunnel, so the rings spin clear.
pub const FLOOR_Y: f32 = -4.5;
/// Each side's laser bay offset from center (m).
pub const SIDE_LINE_X: f32 = 13.0;
/// Sweeping side lasers: Z stations along each side bay (matching hall pier bays).
const SIDE_LASER_Z: [f32; 5] = [-12.0, -30.0, -48.0, -66.0, -84.0];
/// Fan lasers behind the far gateways.
const BACK_LASER_COUNT: usize = 6;
/// Scanners: how many, where their emitters stand (z), how wide the row is (m), and the z of
/// the plane their aim points lie on (just behind the player, so beams pass the head).
const SCANNER_COUNT: usize = 8;
const SCANNER_Z: f32 = -126.0;
const SCANNER_SPREAD: f32 = 30.0;
const SCANNER_LENGTH: f32 = 140.0;
/// Side laser projectors: distance from the centre (m), where along the track they stand (z,
/// mid-bay between the hall's piers), the height of their aperture, and beams per projector.
const FIXTURE_X: f32 = 8.0;
const FIXTURE_Z: [f32; 6] = [-3.0, -21.0, -39.0, -57.0, -75.0, -93.0];
const FIXTURE_Y: f32 = FLOOR_Y + 0.85;
const FIXTURE_BEAMS: usize = 4;
const FIXTURE_LENGTH: f32 = 48.0;
/// Dust motes floating through the hall.
const DUST_COUNT: usize = 440;
/// Arena brightness scale while the menus are open.
const MENU_DIM: f32 = 0.36;
/// The curved portal arches far down the hall: z positions, arch radius, and bar thickness (m).
const GATE_Z: [f32; 4] = [-130.0, -170.0, -210.0, -250.0];
const GATE_RADIUS: f32 = 12.0;
const GATE_BAR: f32 = 0.22;
/// The floor's extent: half its width, and its near and far ends (z).
const FLOOR_HALF_X: f32 = 150.0;
const FLOOR_Z: (f32, f32) = (160.0, -360.0);

/// The track the player stands on (`Lane` in the scene): half its width, and its far and
/// near ends (z).
pub const TRACK_HALF_X: f32 = 2.0;
pub const TRACK_Z: (f32, f32) = (-110.0, 70.0);

/// The show blends in (and back out to the idle glow) at this rate (1/s).
const SHOW_BLEND_RATE: f32 = 2.0;
/// How much of each group lights the jelly, the fog and the ambient light.
const ENV_WEIGHTS: [f32; LightGroup::COUNT] = [0.1, 0.25, 0.2, 0.2, 0.35, 0.1, 0.1];
/// Ambient colour with the lights off, and how much of the show it picks up. Kept near black
/// so the void stays dark until the song peaks.
const AMBIENT_BASE: Color = Color::from_rgb(0.005, 0.006, 0.010);
const AMBIENT_GAIN: f32 = 0.05;

/// The arena node: builds the hall, floor and lights on ready, and drives the lights every frame.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct Arena {
    /// Its environment's ambient light follows the show.
    #[export]
    world_environment: Option<Gd<WorldEnvironment>>,

    /// Song clock the show follows.
    song: Option<Gd<SongPlayer>>,
    /// The loaded map's light show.
    show: LightShow,
    #[init(val = Palette::from_hands([[1.0, 0.15, 0.25], [0.15, 0.45, 1.0]]))]
    palette: Palette,
    /// Reduce flashing: calm show, low-passed colours.
    calm: bool,
    /// Every material that shows each group's light (beams, neon, halos).
    group_mats: [Vec<Gd<ShaderMaterial>>; LightGroup::COUNT],
    /// Far haze sheet; hidden while ring and back lights are dark, to save the overdraw.
    far_haze: Option<Gd<MeshInstance3D>>,
    /// Node tagged Graphics::Medium; its visibility tells whether halos are allowed.
    halo_gate: Option<Gd<Node3D>>,
    /// Ring tunnel nodes, nearest first.
    rings: Vec<Gd<Node3D>>,
    /// Side laser beams, [left, right].
    side_lasers: [Vec<Gd<Node3D>>; 2],
    /// Fan lasers behind the far gateways.
    back_lasers: Vec<Gd<Node3D>>,
    /// Each side's projector beams (one MultiMesh per side: FIXTURE_Z × FIXTURE_BEAMS beams).
    fixture_beams: [Option<Gd<MultiMesh>>; 2],
    /// Scanner beams (emitters far down the hall, aimed at the player) and their parent, hidden
    /// while the back lights are dark.
    scanners: Vec<Gd<Node3D>>,
    scanner_root: Option<Gd<Node3D>>,
    /// Materials kept for startup shader pre-warming (taken by `populate_warmup`).
    laser_mat: Option<Gd<ShaderMaterial>>,
    dust_mat: Option<Gd<ShaderMaterial>>,
    mist_mat: Option<Gd<ShaderMaterial>>,
    haze_mat: Option<Gd<ShaderMaterial>>,
    ring_mat: Option<Gd<ShaderMaterial>>,
    neon_mat: Option<Gd<ShaderMaterial>>,
    /// Menus are up: dim to `MENU_DIM`.
    menu_mode: bool,
    /// Current brightness scale, eased toward 1 or `MENU_DIM`.
    #[init(val = 1.0)]
    lounge_gain: f32,
    /// Progress (0..1) of the light wave down the tunnel on song start; 0 = not running.
    wake_wave: f32,
    /// Each group's colour as last applied, in [`LightGroup::ALL`] order.
    current: [Rgb; LightGroup::COUNT],
    /// 0 = idle glow, 1 = the song's show; eased between.
    show_weight: f32,
    /// Live music energy from the spectrum.
    energy: EnergyMeter,
    /// Rave lights (the setting): strobes and flashes on the song's loud parts.
    #[init(val = true)]
    rave: bool,
    rave_state: RaveState,
    /// Seconds since ready, for idle animation.
    time: f64,
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for Arena {
    fn ready(&mut self) {
        self.build();
    }

    /// Updates energy, blends show and idle light, and pushes every group colour and global.
    fn process(&mut self, delta: f64) {
        self.time += delta;
        let dt = delta as f32;
        let (t, live, hearing) = match self.song.as_ref() {
            Some(s) => {
                let s = s.bind();
                let playing = matches!(s.state(), PlayState::LeadIn | PlayState::Playing);
                let time = s.time();
                // The show runs through the lead-in; the music is only heard once really playing.
                let live = playing && !self.show.is_empty();
                let hearing = playing && !s.is_paused() && s.state() == PlayState::Playing;
                (time, live, hearing)
            }
            None => (0.0, false, false),
        };
        // Energy follows the music while it's heard, otherwise decays to rest.
        match crate::audio::music_bands().filter(|_| hearing) {
            Some(bands) => self.energy.update(bands, dt),
            None => self.energy.rest(dt),
        }
        let target = if live { 1.0 } else { 0.0 };
        let step = SHOW_BLEND_RATE * dt;
        // Linear ramp toward the target, at most `step` per frame.
        let moved = self.show_weight + (target - self.show_weight).clamp(-step, step);
        self.show_weight = moved.clamp(0.0, 1.0);
        let w = self.show_weight;
        let lounge_target = if self.menu_mode { MENU_DIM } else { 1.0 };
        self.lounge_gain += (lounge_target - self.lounge_gain) * (3.0 * dt).min(1.0);
        // Wake wave crosses the tunnel in about 1.3 s, then stops.
        if self.wake_wave > 0.0 {
            self.wake_wave += dt * 0.78;
            if self.wake_wave >= 1.0 {
                self.wake_wave = 0.0;
            }
        }
        let g_scale = self.lounge_gain;

        let allow_halos = self.halo_gate.as_ref().is_none_or(|g| g.is_visible());
        let mut rs = RenderingServer::singleton();
        // Reduce flashing mutes the bass/highs reactions and the wake wave.
        let calm_e = if self.calm { 0.0 } else { 1.0 };
        let energy_vec = Vector4::new(
            self.energy.intensity(),
            self.energy.bass() * calm_e,
            self.energy.highs() * calm_e,
            if self.calm { 0.0 } else { self.wake_wave },
        );
        rs.global_shader_parameter_set(ENERGY_GLOBAL, &energy_vec.to_variant());
        let boosted = w > 0.0 && self.show.boosted(t);
        let peak_gate = peak_brightness(self.energy.intensity(), self.energy.bass() * calm_e, boosted);
        let rave_on = self.rave && !self.calm && w > 0.0;
        let flash = self.rave_state.step(
            rave_on,
            self.energy.intensity(),
            self.energy.bass(),
            self.energy.highs(),
            self.time,
            dt,
            &self.palette,
        );
        let calm_lift = if self.calm { 0.5 } else { 1.0 };
        let lift = scene_lift(self.energy.intensity()) * w * calm_lift;
        let flash_rgb = scale(flash.color, flash.strength * w);
        let rave_vec = Vector4::new(flash_rgb[0], flash_rgb[1], flash_rgb[2], lift);
        rs.global_shader_parameter_set(RAVE_GLOBAL, &rave_vec.to_variant());
        // Per group: shaped show colour (+ rave flash), blended with the idle glow, then dimmed.
        let mut env = BLACK;
        for (k, group) in LightGroup::ALL.into_iter().enumerate() {
            let show = if w > 0.0 {
                let raw = self.show.group(group, t, &self.palette, self.calm);
                let lit = shape_light(raw, peak_gate);
                // Rave: each hit flashes a changing subset of the light groups (the extra
                // lights go with their side's lasers).
                let flashed = flash.groups & (1 << rave_bit(group)) != 0;
                if flashed {
                    let c = scale(flash.color, flash.strength * RAVE_GROUP_GAIN);
                    [0, 1, 2].map(|i| lit[i] + c[i])
                } else {
                    lit
                }
            } else {
                BLACK
            };
            let c = scale(lerp(self.idle(group), show, w), g_scale);
            self.current[k] = if self.calm { smooth_toward(self.current[k], c, dt) } else { c };
            env = [0, 1, 2].map(|i| env[i] + self.current[k][i] * ENV_WEIGHTS[k]);
            let v = rgb_vector(self.current[k]).to_variant();
            for m in self.group_mats[k].iter_mut() {
                m.set_shader_parameter("light", &v);
            }
            if let Some(name) = GROUP_GLOBALS.get(k) {
                rs.global_shader_parameter_set(*name, &rgb_color(self.current[k]).to_variant());
            }
        }

        if let Some(far) = self.far_haze.as_mut() {
            let back = self.current[LightGroup::BackLasers.index()];
            let ring = self.current[LightGroup::RingLights.index()];
            let back_peak = back[0].max(back[1]).max(back[2]);
            let ring_peak = ring[0].max(ring[1]).max(ring[2]);
            let lit = allow_halos && (back_peak + ring_peak) > 0.015;
            if far.is_visible() != lit {
                far.set_visible(lit);
            }
        }
        if let Some(root) = self.scanner_root.as_mut() {
            let back = self.current[LightGroup::BackLasers.index()];
            let lit = allow_halos && back[0].max(back[1]).max(back[2]) > 0.01;
            if root.is_visible() != lit {
                root.set_visible(lit);
            }
        }
        self.move_rings(t, w);
        self.move_lasers(t, w);
        self.move_scanners(t, w);
        self.move_fixtures(t, w);

        // Cap the jelly/ambient light so peaks don't blow it out.
        let env = env.map(|v| v.min(1.5));
        rs.global_shader_parameter_set(ENV_LIGHT_GLOBAL, &rgb_color(env).to_variant());
        crate::mods::set_lights(self.current.map(rgb_color));
        // A mod that set its own environment keeps its ambient light.
        if !crate::mods::env_overridden() {
            if let Some(mut e) = self.environment() {
                e.set_ambient_light_color(add(AMBIENT_BASE, env, AMBIENT_GAIN));
            }
        }
    }
}

impl Arena {
    /// The song player whose clock drives the show.
    pub fn set_song(&mut self, song: Gd<SongPlayer>) {
        self.song = Some(song);
    }

    /// The chart about to play (already mirrored for left-handed play).
    pub fn load(&mut self, map: &Beatmap) {
        self.show = LightShow::for_map(map);
        self.energy.reset();
        let source = if self.show.is_empty() {
            "no lighting"
        } else if self.show.generated {
            "no lighting in the map: lit from its notes"
        } else {
            "map lighting"
        };
        godot_print!("[Arena] {}", source);
    }

    /// [left, right] light colours, and the map's own boost colours where it has them.
    pub fn set_colors(&mut self, colors: [Color; 2], boost: [Option<Color>; 2]) {
        let rgb = |c: Color| [c.r, c.g, c.b];
        self.palette = Palette::new(colors.map(rgb), boost.map(|c| c.map(rgb)));
    }

    /// Reduce flashing: calm show and smoothed colours.
    pub fn set_reduce_flashing(&mut self, on: bool) {
        self.calm = on;
    }

    /// Rave lights: strobes and colour flashes on the song's loud parts.
    pub fn set_rave(&mut self, on: bool) {
        self.rave = on;
    }

    /// Dim to `MENU_DIM` while the menus are up.
    pub fn set_menu_mode(&mut self, on: bool) {
        self.menu_mode = on;
    }

    /// Starts the light wave down the ring tunnel (call when a song begins).
    pub fn trigger_song_start(&mut self) {
        self.wake_wave = 0.001;
    }

    /// Populate `parent` with sub-pixel warmup meshes for every arena shader, releasing the
    /// temporary warmup material handles afterwards.
    pub fn populate_warmup(&mut self, parent: &mut Gd<Node3D>) {
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::ONE);
        let quad = quad.upcast::<Mesh>();
        // One unshadowed instance of `mesh` with `mat`, under `parent`.
        let add = |parent: &mut Gd<Node3D>, mesh: &Gd<Mesh>, mat: &Gd<ShaderMaterial>| {
            let mut n = MeshInstance3D::new_alloc();
            n.set_mesh(mesh);
            n.set_material_override(&mat.clone().upcast::<Material>());
            n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            parent.add_child(&n);
        };
        if let Some(m) = self.laser_mat.take() {
            add(parent, &laser_beam_mesh().upcast(), &m);
        }
        if let Some(m) = self.dust_mat.take() {
            add(parent, &dust_mesh(4).upcast(), &m);
        }
        if let Some(m) = self.mist_mat.take() {
            add(parent, &mist_mesh().upcast(), &m);
        }
        if let Some(m) = self.haze_mat.take() {
            add(parent, &quad, &m);
        }
        if let Some(m) = self.ring_mat.take() {
            add(parent, &ring_mesh().upcast(), &m);
        }
        if let Some(m) = self.neon_mat.take() {
            add(parent, &quad, &m);
        }
    }

    /// The WorldEnvironment's Environment, if both are set.
    fn environment(&self) -> Option<Gd<Environment>> {
        self.world_environment.as_ref()?.get_environment()
    }

    /// The menus' slow, dark whisper-glow.
    fn idle(&self, group: LightGroup) -> Rgb {
        let [left, right] = self.palette.colors;
        let (color, level, phase) = match group {
            LightGroup::BackLasers => (right, 0.09, 0.0),
            LightGroup::RingLights => (left, 0.08, 1.3),
            LightGroup::LeftLasers => (left, 0.06, 2.1),
            LightGroup::RightLasers => (right, 0.06, 2.9),
            LightGroup::CenterLights => (right, 0.07, 0.7),
            LightGroup::LeftExtra => (left, 0.05, 3.6),
            LightGroup::RightExtra => (right, 0.05, 4.4),
        };
        // Slow sine breath (~11 s period), phase-shifted per group.
        let breathe = 0.72 + 0.28 * ((self.time * 0.55) as f32 + phase).sin();
        scale(color, level * breathe)
    }

    /// Rings: the show's spin and zoom, gentle bass breath, or a slow drift while idle.
    fn move_rings(&mut self, t: f64, w: f32) {
        let drift = (self.time * 0.05) as f32;
        let zoom = self.show.ring_zoom(t) * w;
        // The song's energy pulls the tunnel in around the player.
        let e = self.energy.intensity();
        let e = e * e * (3.0 - 2.0 * e); // smoothstep
        let bass = if self.calm { 0.0 } else { self.energy.bass() };
        let gap = (RING_GAP.0 + (RING_GAP.1 - RING_GAP.0) * zoom) * (1.0 - RING_IN_GAP * e);
        let near = RING_NEAR_Z + (RING_IN_Z - RING_NEAR_Z) * e;
        for (k, ring) in self.rings.iter_mut().enumerate() {
            let spin = self.show.ring_spin(t, k) * w + drift * (1.0 - w);
            // Subtle bass breath pulsing outward through the tunnel (near rings slightly punchier).
            let wave_k = (1.0 - k as f32 / RING_COUNT as f32).max(0.2);
            let breath = 1.0 + 0.022 * bass * wave_k;
            // Offset by 22.5 degrees so the arc gaps sit off the axes at rest.
            let turn = Basis::from_axis_angle(Vector3::BACK, spin + std::f32::consts::PI / 8.0);
            let basis = turn.scaled(Vector3::new(breath, breath, 1.0));
            let pos = Vector3::new(0.0, RING_Y, near - gap * k as f32);
            ring.set_transform(Transform3D::new(basis, pos));
        }
    }

    /// Aims the side and back lasers: show sweeps while playing, slow idle sway otherwise.
    fn move_lasers(&mut self, t: f64, w: f32) {
        let idle_t = self.time as f32;
        let calm_scale = if self.calm { 0.35 } else { 1.0 };
        let intensity = self.energy.intensity();
        for (side, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let sign = if side == 0 { -1.0_f32 } else { 1.0 };
            for (k, node) in self.side_lasers[side].iter_mut().enumerate() {
                // Idle sway: each beam at its own rate and phase.
                let idle_phase = idle_t * (0.24 + 0.04 * k as f32) + k as f32 * 1.15 + side as f32 * 1.7;
                let idle_sweep = idle_phase.sin() * 0.45;
                // Show sweep from the map; falls back to a softer idle sway when the map holds still.
                let show_sweep = if w > 0.0 {
                    let s = self.show.laser_sweep(hand, t, k);
                    if s.abs() > 1e-4 { s } else { idle_sweep * 0.65 }
                } else {
                    0.0
                };
                let sweep = (idle_sweep * (1.0 - w) + show_sweep * w) * calm_scale;
                // Lean inward (radians), fanning wider as the song gets louder.
                let chorus_arc = 0.14 * intensity * calm_scale;
                let roll = sign * (0.36 + chorus_arc + 0.055 * (k as f32 - 2.0) + 0.28 * sweep);
                let pitch = 0.34 * (sweep * 0.85 + (idle_t * 0.19 + k as f32 * 0.9).cos() * 0.28);
                let roll_b = Basis::from_axis_angle(Vector3::BACK, roll);
                let pitch_b = Basis::from_axis_angle(Vector3::RIGHT, pitch);
                node.set_basis(roll_b * pitch_b);
            }
        }
        // Back lasers: a symmetric fan that widens and sways more as the song gets louder.
        let n = self.back_lasers.len().max(1) as f32;
        for (k, node) in self.back_lasers.iter_mut().enumerate() {
            let u = (k as f32 + 0.5) / n - 0.5; // -0.5..0.5
            let sway_phase = idle_t * (0.24 + 0.12 * intensity) * calm_scale + k as f32 * 0.7;
            let sway = sway_phase.sin() * (0.14 + 0.12 * intensity);
            let roll = u * (1.45 + 0.35 * intensity) + sway;
            let pitch = 0.15 + 0.07 * (idle_t * 0.18 + k as f32).cos();
            let roll_b = Basis::from_axis_angle(Vector3::BACK, roll);
            let pitch_b = Basis::from_axis_angle(Vector3::RIGHT, pitch);
            node.set_basis(roll_b * pitch_b);
        }
    }

    /// Side laser projectors: dark housings on short stands, and each side's beams in one
    /// MultiMesh (aimed every frame by [`Self::move_fixtures`]).
    fn build_fixtures(&mut self, root: &mut Gd<Node3D>, beam_mesh: &Gd<Mesh>) {
        let mut housings = MeshBuilder::new();
        for (side, group) in [LightGroup::LeftExtra, LightGroup::RightExtra].into_iter().enumerate() {
            let sign = if side == 0 { -1.0_f32 } else { 1.0 };
            for &z in &FIXTURE_Z {
                let x = sign * FIXTURE_X;
                // Stand, then the projector body just under the aperture.
                let stand_h = FIXTURE_Y - 0.2 - FLOOR_Y;
                housings.add_aabb(Vector3::new(x - 0.06, FLOOR_Y, z - 0.06), Vector3::new(x + 0.06, FLOOR_Y + stand_h, z + 0.06));
                housings.add_aabb(Vector3::new(x - 0.3, FIXTURE_Y - 0.22, z - 0.22), Vector3::new(x + 0.3, FIXTURE_Y - 0.01, z + 0.22));
            }
            let mat = laser_material(FIXTURE_LENGTH, 0.035, 0.9, 1.6, 170.0);
            self.group_mats[group.index()].push(mat.clone());
            let mut mm = MultiMesh::new_gd();
            mm.set_transform_format(TransformFormat::TRANSFORM_3D);
            mm.set_mesh(beam_mesh);
            mm.set_instance_count((FIXTURE_Z.len() * FIXTURE_BEAMS) as i32);
            let mut node = MultiMeshInstance3D::new_alloc();
            node.set_name(if side == 0 { "LeftProjectorBeams" } else { "RightProjectorBeams" });
            node.set_multimesh(&mm);
            node.set_material_override(&mat.upcast::<Material>());
            node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            // The beams reach right across the hall from any projector.
            node.set_custom_aabb(Aabb::new(Vector3::new(-60.0, -10.0, -150.0), Vector3::new(120.0, 70.0, 200.0)));
            graphics::tag(&mut node, Graphics::Medium);
            root.add_child(&node);
            self.fixture_beams[side] = Some(mm);
        }
        // Housings: plain dark metal, only seen against the beams and the lit hall.
        let mut metal = StandardMaterial3D::new_gd();
        metal.set_shading_mode(ShadingMode::UNSHADED);
        metal.set_albedo(Color::from_rgb(0.010, 0.011, 0.014));
        let mut node = MeshInstance3D::new_alloc();
        node.set_name("Projectors");
        node.set_mesh(&housings.finish());
        node.set_material_override(&metal.upcast::<Material>());
        node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&node);
    }

    /// Scanners: each aims at its point of the back lights' current pattern ([`scanner_target`]);
    /// in the menus they rest in a loose fan overhead.
    fn move_scanners(&mut self, t: f64, w: f32) {
        let (cue, since) = if w > 0.0 { self.show.back_cue(t).unwrap_or((0, 10.0)) } else { (0, 10.0) };
        // The menus have no song clock: drift on the arena's own time.
        let clock = if w > 0.0 { t } else { self.time * 0.5 };
        let n = self.scanners.len();
        for (k, node) in self.scanners.iter_mut().enumerate() {
            let (x, y) = scanner_target(cue, since, k, n, clock);
            let from = node.get_position();
            node.set_basis(basis_along(Vector3::new(x, y, 0.0) - from));
        }
    }

    /// Side projectors: each fan swings with its side's laser speed events (or sways gently when
    /// the map holds them still, and in the menus); [`fixture_target`] keeps the beams high
    /// over the track.
    fn move_fixtures(&mut self, t: f64, w: f32) {
        let idle_t = self.time as f32;
        let calm_scale = if self.calm { 0.35 } else { 1.0 };
        for (side, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let Some(mm) = self.fixture_beams[side].as_mut() else { continue };
            let sign = if side == 0 { -1.0_f32 } else { 1.0 };
            for (f, &z) in FIXTURE_Z.iter().enumerate() {
                let idle = (idle_t * (0.21 + 0.03 * f as f32) + f as f32 * 1.3 + side as f32 * 2.1).sin() * 0.5;
                let show = if w > 0.0 {
                    let s = self.show.laser_sweep(hand, t, f);
                    if s.abs() > 1e-4 { s } else { idle * 0.6 }
                } else {
                    0.0
                };
                let sweep = (idle * (1.0 - w) + show * w) * calm_scale;
                let origin = Vector3::new(sign * FIXTURE_X, FIXTURE_Y, z);
                for b in 0..FIXTURE_BEAMS {
                    let u = (b as f32 + 0.5) / FIXTURE_BEAMS as f32 - 0.5;
                    let aim = fixture_target(origin, sign, u, sweep) - origin;
                    let i = (f * FIXTURE_BEAMS + b) as i32;
                    mm.set_instance_transform(i, Transform3D::new(basis_along(aim), origin));
                }
            }
        }
    }

    /// Builds everything: light materials, lights, atmosphere, hall and floor.
    fn build(&mut self) {
        // One shared bar/neon material per light group.
        let mut neon: Vec<Gd<ShaderMaterial>> = Vec::new();
        for k in 0..LightGroup::COUNT {
            let m = shader_material("arena_light.gdshader");
            self.group_mats[k].push(m.clone());
            neon.push(m);
        }
        self.neon_mat = neon.first().cloned();
        let mut root = self.base().clone().upcast::<Node3D>();
        let mut halo_gate = Node3D::new_alloc();
        halo_gate.set_name("HaloGate");
        graphics::tag(&mut halo_gate, Graphics::Medium);
        root.add_child(&halo_gate);
        self.halo_gate = Some(halo_gate);
        self.build_lights(&mut root, &neon);
        self.build_atmosphere(&mut root);
        crate::hall::build(&mut root);
        build_floor(&mut root);
    }

    /// Dust motes and low floor mist (Medium+ graphics, one draw call each).
    fn build_atmosphere(&mut self, root: &mut Gd<Node3D>) {
        let dust_mat = shader_material("dust.gdshader");
        self.dust_mat = Some(dust_mat.clone());
        let mut dust = mesh_instance(&dust_mesh(DUST_COUNT).upcast(), &dust_mat);
        dust.set_name("Dust");
        dust.set_custom_aabb(Aabb::new(Vector3::new(-24.0, -8.0, -60.0), Vector3::new(48.0, 32.0, 80.0)));
        graphics::tag(&mut dust, Graphics::Medium);
        root.add_child(&dust);

        let mut mist_mat = shader_material("mist.gdshader");
        mist_mat.set_shader_parameter("line_x", &SIDE_LINE_X.to_variant());
        if let Some(noise) = texture("noise.png") {
            mist_mat.set_shader_parameter("noise_tex", &noise.to_variant());
        }
        self.mist_mat = Some(mist_mat.clone());
        let mut mist = mesh_instance(&mist_mesh().upcast(), &mist_mat);
        mist.set_name("Mist");
        mist.set_custom_aabb(Aabb::new(Vector3::new(-90.0, -6.0, -180.0), Vector3::new(180.0, 8.0, 220.0)));
        graphics::tag(&mut mist, Graphics::Medium);
        root.add_child(&mist);
    }

    /// Every light shape, under `root`.
    fn build_lights(&mut self, root: &mut Gd<Node3D>, neon: &[Gd<ShaderMaterial>]) {
        let g = |group: LightGroup| group.index();

        // Rings (`arena_ring.gdshader`).
        let ring_mesh = ring_mesh().upcast::<Mesh>();
        let mut ring_mat = shader_material("arena_ring.gdshader");
        // The tunnel runs a long way now: fade the far rings out late.
        ring_mat.set_shader_parameter("far", &150.0f32.to_variant());
        self.ring_mat = Some(ring_mat.clone());
        self.group_mats[g(LightGroup::RingLights)].push(ring_mat.clone());
        for k in 0..RING_COUNT {
            let mut node = mesh_instance(&ring_mesh, &ring_mat);
            node.set_instance_shader_parameter("ring_index", &(k as f32).to_variant());
            node.set_custom_aabb(Aabb::new(Vector3::new(-7.0, -7.0, -1.0), Vector3::new(14.0, 14.0, 2.0)));
            root.add_child(&node);
            self.rings.push(node.upcast());
        }

        // Lasers (`laser_line.gdshader`): a row per side, then the back fan.
        let beam_mesh = laser_beam_mesh().upcast::<Mesh>();
        let beam_aabb = Aabb::new(Vector3::new(-8.0, -2.0, -8.0), Vector3::new(16.0, 82.0, 16.0));
        for (side, group) in [LightGroup::LeftLasers, LightGroup::RightLasers].into_iter().enumerate() {
            let sign = if side == 0 { -1.0_f32 } else { 1.0 };
            let mat = laser_material(56.0, 0.05, 1.1, 1.7, 175.0);
            if self.laser_mat.is_none() {
                self.laser_mat = Some(mat.clone());
            }
            self.group_mats[g(group)].push(mat.clone());
            for (k, &z) in SIDE_LASER_Z.iter().enumerate() {
                let mut node = mesh_instance(&beam_mesh, &mat);
                node.set_position(Vector3::new(sign * SIDE_LINE_X, FLOOR_Y + 0.35, z));
                let beam_seed = (k as f32 * 0.23 + side as f32 * 0.51).fract();
                node.set_instance_shader_parameter("beam_seed", &beam_seed.to_variant());
                node.set_custom_aabb(beam_aabb);
                graphics::tag(&mut node, Graphics::Medium);
                root.add_child(&node);
                self.side_lasers[side].push(node.upcast());
            }
        }
        {
            let back_mat = laser_material(82.0, 0.08, 1.1, 1.6, 280.0);
            self.group_mats[g(LightGroup::BackLasers)].push(back_mat.clone());
            for k in 0..BACK_LASER_COUNT {
                let u = (k as f32 + 0.5) / BACK_LASER_COUNT as f32 - 0.5; // -0.5..0.5 across the fan
                let mut node = mesh_instance(&beam_mesh, &back_mat);
                node.set_position(Vector3::new(u * 26.0, FLOOR_Y + 0.2, -142.0));
                let beam_seed = (k as f32 * 0.19 + 0.37).fract();
                node.set_instance_shader_parameter("beam_seed", &beam_seed.to_variant());
                node.set_custom_aabb(Aabb::new(Vector3::new(-16.0, -4.0, -16.0), Vector3::new(32.0, 96.0, 32.0)));
                graphics::tag(&mut node, Graphics::Medium);
                root.add_child(&node);
                self.back_lasers.push(node.upcast());
            }
        }

        // Scanners: a row of thin beams in front of the first gateway, aimed down the track.
        {
            let mat = laser_material(SCANNER_LENGTH, 0.03, 0.8, 1.9, 320.0);
            self.group_mats[g(LightGroup::BackLasers)].push(mat.clone());
            let mut parent = Node3D::new_alloc();
            parent.set_name("Scanners");
            root.add_child(&parent);
            for k in 0..SCANNER_COUNT {
                let u = (k as f32 + 0.5) / SCANNER_COUNT as f32 - 0.5;
                // Alternate low (just above the basin floor) and high (under the vault).
                let y = if k % 2 == 0 { FLOOR_Y + 1.2 } else { 13.0 };
                let mut node = mesh_instance(&beam_mesh, &mat);
                node.set_position(Vector3::new(u * SCANNER_SPREAD, y, SCANNER_Z));
                node.set_instance_shader_parameter("beam_seed", &((k as f32 * 0.29 + 0.11).fract()).to_variant());
                // Long beams swinging through the whole hall: a box that holds any aim.
                let reach = SCANNER_LENGTH;
                node.set_custom_aabb(Aabb::new(Vector3::splat(-reach), Vector3::splat(reach * 2.0)));
                parent.add_child(&node);
                self.scanners.push(node.upcast());
            }
            parent.set_visible(false);
            self.scanner_root = Some(parent);
        }

        self.build_fixtures(root, &beam_mesh);

        // Haze sheet across the far end of the tunnel (`haze.gdshader`).
        let mut haze_mat = shader_material("haze.gdshader");
        haze_mat.set_shader_parameter("strength", &0.075f32.to_variant());
        haze_mat.set_shader_parameter("axis_at", &Vector2::new(0.0, RING_Y).to_variant());
        haze_mat.set_shader_parameter("floor_y", &FLOOR_Y.to_variant());
        self.haze_mat = Some(haze_mat.clone());
        let mut far_sheet = QuadMesh::new_gd();
        far_sheet.set_size(Vector2::new(72.0, 42.0));
        let mut far = mesh_instance(&far_sheet.upcast(), &haze_mat);
        far.set_position(Vector3::new(0.0, 2.5, -58.0));
        graphics::tag(&mut far, Graphics::Medium);
        root.add_child(&far);
        self.far_haze = Some(far);

        let mut bars = Bars::default();
        // Thin vertical slits on each pier's inner pilaster, one per bay (18 m, as in the hall).
        for (side, group) in [LightGroup::LeftLasers, LightGroup::RightLasers].into_iter().enumerate() {
            let sign = if side == 0 { -1.0 } else { 1.0 };
            let mut pz = 6.0_f32;
            while pz >= -156.0 {
                let top_y = 14.8_f32;
                let h = top_y - (FLOOR_Y + 1.4);
                bars.bar(
                    g(group),
                    Vector3::new(sign * 18.38, FLOOR_Y + 1.4 + h * 0.5, pz),
                    Vector3::new(0.032, h, 0.09),
                );
                pz -= 18.0;
            }
        }
        // Projector apertures: a small lit lens on top of each housing ([`Self::build_fixtures`]).
        for (side, group) in [LightGroup::LeftExtra, LightGroup::RightExtra].into_iter().enumerate() {
            let sign = if side == 0 { -1.0 } else { 1.0 };
            for &z in &FIXTURE_Z {
                bars.bar(g(group), Vector3::new(sign * (FIXTURE_X - 0.12), FIXTURE_Y, z), Vector3::new(0.16, 0.025, 0.16));
            }
        }
        // Centre lights: thin lines high under the colonnade beams, the track's length.
        let (far_z, near_z) = TRACK_Z;
        for side in [-1.0_f32, 1.0] {
            bars.bar(
                g(LightGroup::CenterLights),
                Vector3::new(side * 18.1, 15.1, (far_z + near_z) * 0.5),
                Vector3::new(0.035, 0.035, near_z - far_z),
            );
        }
        // Gateways far down the hall: arches of straight bars.
        const ARCH_SEGS: usize = 16;
        // Point `k` of the arch: a bit more than a half circle (from -0.08 pi to 1.08 pi).
        let arch_pt = |k: usize| {
            let a = std::f32::consts::PI * (-0.08 + 1.16 * (k as f32 / ARCH_SEGS as f32));
            Vector2::new(a.cos(), a.sin()) * GATE_RADIUS
        };
        let gate_y = FLOOR_Y + 2.8;
        for gate_z in GATE_Z {
            for k in 0..ARCH_SEGS {
                let (a, b) = (arch_pt(k), arch_pt(k + 1));
                let d = b - a;
                let dir = Vector3::new(d.x, d.y, 0.0).normalized();
                let basis = Basis::from_cols(dir, Vector3::BACK.cross(dir), Vector3::BACK);
                let mid = (a + b) * 0.5;
                let xf = Transform3D::new(basis, Vector3::new(mid.x, gate_y + mid.y, gate_z));
                // 4% longer so neighbouring bars overlap at the joints.
                let size = Vector3::new(d.length() * 1.04, GATE_BAR, GATE_BAR);
                bars.boxed(g(LightGroup::BackLasers), xf, size);
            }
        }
        // These run far off: fade them out much later than the near lights.
        for group in [LightGroup::LeftLasers, LightGroup::RightLasers, LightGroup::LeftExtra, LightGroup::RightExtra] {
            neon[g(group)].clone().set_shader_parameter("far", &200.0f32.to_variant());
        }
        let mut gate = neon[g(LightGroup::BackLasers)].clone();
        gate.set_shader_parameter("far", &300.0f32.to_variant());

        bars.finish(root, neon);
    }
}

/// A `laser_line.gdshader` material: beam `length` (m), core radius `width` (m), scatter `glow`,
/// overall `gain`, and the camera distance `far` (m) where it has faded out.
fn laser_material(length: f32, width: f32, glow: f32, gain: f32, far: f32) -> Gd<ShaderMaterial> {
    let mut mat = shader_material("laser_line.gdshader");
    mat.set_shader_parameter("length_m", &length.to_variant());
    mat.set_shader_parameter("width_m", &width.to_variant());
    mat.set_shader_parameter("glow", &glow.to_variant());
    mat.set_shader_parameter("gain", &gain.to_variant());
    mat.set_shader_parameter("far", &far.to_variant());
    mat
}

/// Where beam `u` (-0.5..0.5 across the fan) of the projector at `origin` on side `sign`
/// (-1 left, 1 right) points, with its fan swung by `sweep` (-1..1): up and over toward the far
/// side, so every beam crosses the track high above the notes and the player's head.
fn fixture_target(origin: Vector3, sign: f32, u: f32, sweep: f32) -> Vector3 {
    // How far past the centre line the beam lands (m), across the fan and with the sweep.
    let across = 1.0 + 5.0 * (u + 0.5) + 2.5 * sweep;
    Vector3::new(-sign * across, 19.0 + 1.5 * u, origin.z + 6.0 * u + 10.0 * sweep)
}

/// A basis whose +Y (the beam axis of the laser shaders) points along `dir`.
fn basis_along(dir: Vector3) -> Basis {
    let y = dir.normalized_or_zero();
    if y == Vector3::ZERO {
        return Basis::IDENTITY;
    }
    // Any axis not parallel to the beam works for the sideways one; beams run mostly along z.
    let helper = if y.z.abs() < 0.99 { Vector3::BACK } else { Vector3::UP };
    let x = y.cross(helper).normalized();
    Basis::from_cols(x, y, x.cross(y))
}

/// The rave flash bit for `group`: the extra lights share their side's lasers' bit.
fn rave_bit(group: LightGroup) -> usize {
    match group {
        LightGroup::LeftExtra => LightGroup::LeftLasers.index(),
        LightGroup::RightExtra => LightGroup::RightLasers.index(),
        g => g.index(),
    }
}

/// Unit beam quad for the laser shaders: X in [-0.5, 0.5] across, UV.y in [0, 1] along.
fn laser_beam_mesh() -> Gd<ArrayMesh> {
    let verts = [
        Vector3::new(-0.5, 0.0, 0.0),
        Vector3::new(0.5, 0.0, 0.0),
        Vector3::new(0.5, 1.0, 0.0),
        Vector3::new(-0.5, 1.0, 0.0),
    ];
    let uvs = [Vector2::new(0.0, 0.0), Vector2::new(1.0, 0.0), Vector2::new(1.0, 1.0), Vector2::new(0.0, 1.0)];
    let indices: [i32; 6] = [0, 1, 2, 0, 2, 3];
    // Surface arrays indexed by ArrayType; unused slots stay nil.
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(verts.as_slice()).to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(uvs.as_slice()).to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(indices.as_slice()).to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// Single merged mesh of `count` drifting dust motes for `dust.gdshader` (1 draw call).
fn dust_mesh(count: usize) -> Gd<ArrayMesh> {
    let mut verts = PackedVector3Array::new();
    let mut uvs = PackedVector2Array::new();
    let mut colors = PackedColorArray::new();
    let mut indices = PackedInt32Array::new();
    // Xorshift32, fixed seed: same motes every run. Returns 0..1 from the top 24 bits.
    let mut seed = 0x51a7_9931_u32;
    let mut next = || -> f32 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for k in 0..count {
        let x = (next() * 2.0 - 1.0) * 18.0;
        let y = -3.5 + next() * 17.5;
        let z = -56.0 + next() * 64.0;
        let radius = 0.016 + next() * 0.038;
        let phase = next();
        let speed = next();
        let tint = next();
        let p = Vector3::new(x, y, z);
        // Per-mote parameters ride in COLOR; the shader expands each point into a billboard.
        let c = Color::from_rgba(radius, phase, speed, tint);
        let base = (k * 4) as i32;
        for uv in [Vector2::new(-1.0, -1.0), Vector2::new(1.0, -1.0), Vector2::new(1.0, 1.0), Vector2::new(-1.0, 1.0)] {
            verts.push(p);
            uvs.push(uv);
            colors.push(c);
        }
        for idx in [0, 1, 2, 0, 2, 3] {
            indices.push(base + idx);
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &uvs.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &colors.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &indices.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// Three depth-staggered wide horizontal mist planes hovering above `FLOOR_Y` (1 draw call).
fn mist_mesh() -> Gd<ArrayMesh> {
    let mut verts = PackedVector3Array::new();
    let mut uvs = PackedVector2Array::new();
    let mut colors = PackedColorArray::new();
    let mut indices = PackedInt32Array::new();
    // (height, half width, near z, far z) per layer.
    let layers = [
        (FLOOR_Y + 0.65, 68.0_f32, 20.0_f32, -148.0_f32),
        (FLOOR_Y + 1.75, 56.0_f32, 14.0_f32, -132.0_f32),
        (FLOOR_Y + 3.05, 44.0_f32, 8.0_f32, -116.0_f32),
    ];
    for (k, (y, half_x, z_near, z_far)) in layers.into_iter().enumerate() {
        let base = (k * 4) as i32;
        // Per-layer variation for the shader, carried in COLOR.
        let c = Color::from_rgba(k as f32 * 0.37 + 0.13, 1.0 - k as f32 * 0.22, 1.0, 1.0);
        for (p, uv) in [
            (Vector3::new(-half_x, y, z_near), Vector2::new(0.0, 0.0)),
            (Vector3::new(half_x, y, z_near), Vector2::new(1.0, 0.0)),
            (Vector3::new(half_x, y, z_far), Vector2::new(1.0, 1.0)),
            (Vector3::new(-half_x, y, z_far), Vector2::new(0.0, 1.0)),
        ] {
            verts.push(p);
            uvs.push(uv);
            colors.push(c);
        }
        for idx in [0, 1, 2, 0, 2, 3] {
            indices.push(base + idx);
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &uvs.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &colors.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &indices.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// One ring light, flat in the XY plane (see `arena_ring.gdshader`): circular arcs with tapered
/// tips. UV.y runs across each strip, COLOR.r is
/// brightness (tapering gently at arc ends) and COLOR.g = 1 marks a soft halo strip. UV2 is
/// (-1 inner / +1 outer edge, strip half width in m), so the shader can widen far strips.
fn ring_mesh() -> Gd<ArrayMesh> {
    use std::f32::consts::TAU;
    /// Vertex arrays for the ring's arc strips.
    struct Strips {
        verts: PackedVector3Array,
        uvs: PackedVector2Array,
        uv2s: PackedVector2Array,
        colors: PackedColorArray,
        indices: PackedInt32Array,
    }
    impl Strips {
        /// A smooth circular arc from angle `a0` to `a1` at radius `r`, `width` wide, at depth `z`.
        fn arc(&mut self, r: f32, a0: f32, a1: f32, segs: usize, width: f32, z: f32, bright: f32, halo: bool) {
            let hw = width * 0.5;
            let halo_f = if halo { 1.0 } else { 0.0 };
            let base = self.verts.len() as i32;
            for i in 0..=segs {
                let u = i as f32 / segs as f32;
                let ang = a0 + (a1 - a0) * u;
                let dir = Vector2::new(ang.cos(), ang.sin());
                // Taper brightness softly at the two open tips of each arc.
                let tip = (u * std::f32::consts::PI).sin().max(0.0).powf(0.45);
                let c = Color::from_rgba(bright * tip, halo_f, 0.0, 1.0);
                let inner = dir * (r - hw);
                let outer = dir * (r + hw);
                self.verts.push(Vector3::new(inner.x, inner.y, z));
                self.uvs.push(Vector2::new(u, 0.0));
                self.uv2s.push(Vector2::new(-1.0, hw));
                self.colors.push(c);
                self.verts.push(Vector3::new(outer.x, outer.y, z));
                self.uvs.push(Vector2::new(u, 1.0));
                self.uv2s.push(Vector2::new(1.0, hw));
                self.colors.push(c);
            }
            // Two triangles per segment between consecutive inner/outer pairs.
            for i in 0..segs as i32 {
                let v = base + i * 2;
                for k in [0, 1, 3, 0, 3, 2] {
                    self.indices.push(v + k);
                }
            }
        }
    }
    let mut m = Strips {
        verts: PackedVector3Array::new(),
        uvs: PackedVector2Array::new(),
        uv2s: PackedVector2Array::new(),
        colors: PackedColorArray::new(),
        indices: PackedInt32Array::new(),
    };
    // Four arcs with gaps between, each with a wide faint halo strip and a thin arc set behind it.
    const ARCS: usize = 4;
    let span = TAU / ARCS as f32;
    let gap = 0.24_f32; // radians between arcs
    for k in 0..ARCS {
        let a0 = k as f32 * span + gap * 0.5;
        let a1 = (k + 1) as f32 * span - gap * 0.5;
        m.arc(RING_RADIUS, a0, a1, 10, RING_STRIP, 0.0, 0.92, false);
        m.arc(RING_RADIUS, a0, a1, 10, 0.48, 0.0, 0.14, true);
        m.arc(RING_RADIUS * 1.032, a0 + 0.12, a1 - 0.12, 8, RING_STRIP * 0.42, -0.52, 0.26, false);
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &m.verts.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &m.uvs.to_variant());
    arrays.set(ArrayType::TEX_UV2.ord() as usize, &m.uv2s.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &m.colors.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &m.indices.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// Dynamic range curve: quiet passages sit nearly black, and the lights only really come up as
/// the song's energy climbs, overdriving well past 1 at the loudest parts (boosts and drops).
fn peak_brightness(intensity: f32, bass: f32, boosted: bool) -> f32 {
    let e = intensity.clamp(0.0, 1.0);
    let rise = smooth(0.25, 1.0, e);
    let bass_kick = bass.clamp(0.0, 1.0).powi(2) * (0.15 + 0.85 * rise);
    let boost_bonus = if boosted { 0.25 } else { 0.0 };
    (0.05 + 1.85 * rise * rise.sqrt() + 0.35 * bass_kick + boost_bonus).min(2.4)
}

/// How far the song's energy lifts the scenery itself (hall, floor): 0 when it's quiet, 1 flat out.
fn scene_lift(intensity: f32) -> f32 {
    smooth(0.35, 1.0, intensity)
}

/// Smoothstep of `x` from `e0` to `e1`.
fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Scale a light group's raw show colour by the peak gate; the map's own flashes (> 1.0) punch
/// a little extra on top.
fn shape_light(raw: Rgb, peak_gate: f32) -> Rgb {
    let lum = raw[0].max(raw[1]).max(raw[2]);
    if lum <= 1e-5 {
        return BLACK;
    }
    let flash_lift = ((lum - 1.0).max(0.0) * 0.25).min(0.35);
    let gain = (peak_gate + flash_lift * (0.30 + 0.70 * peak_gate)).min(2.6);
    scale(raw, gain)
}

/// How bright a rave flash makes the light groups it hits.
const RAVE_GROUP_GAIN: f32 = 2.2;
/// Rave flashes start at this song intensity and are full strength from `RAVE_FULL`.
const RAVE_FROM: f32 = 0.45;
const RAVE_FULL: f32 = 0.85;
/// A bass hit this strong (0..1, rising through it) fires a flash.
const RAVE_KICK: f32 = 0.55;
/// Flashes decay at this rate (1/s); the strobe runs at this rate (Hz) on the hottest parts.
const RAVE_DECAY: f32 = 9.0;
const RAVE_STROBE_HZ: f64 = 9.0;

/// One frame of the rave layer.
#[derive(Clone, Copy, Default)]
struct Flash {
    color: Rgb,
    strength: f32,
    /// Which light groups (bit k = `LightGroup::ALL[k]`) it lights.
    groups: u8,
}

/// The rave layer: bass hits fire colour flashes across a rotating mix of light groups, and on
/// the hottest, busiest stretches a white strobe chops over everything.
#[derive(Default)]
struct RaveState {
    /// Kicks so far; picks the colour and group pattern.
    hits: u32,
    /// Current flash strength, decaying.
    level: f32,
    /// Bass last frame, to fire on the rising edge only.
    last_bass: f32,
    /// Colour and groups of the latest flash.
    color: Rgb,
    groups: u8,
}

impl RaveState {
    /// Advances one frame and returns the flash to show. `on` = rave allowed right now.
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, on: bool, intensity: f32, bass: f32, highs: f32, time: f64, dt: f32, palette: &Palette) -> Flash {
        let amount = if on { smooth(RAVE_FROM, RAVE_FULL, intensity) } else { 0.0 };
        let kicked = bass >= RAVE_KICK && self.last_bass < RAVE_KICK;
        if amount > 0.0 && kicked {
            self.hits = self.hits.wrapping_add(1);
            let [left, right] = palette.colors;
            // Alternate the saber colours, with a white hit every eighth.
            self.color = match self.hits % 8 {
                7 => [1.0, 1.0, 1.0],
                n if n % 2 == 1 => right,
                _ => left,
            };
            // A different spread of groups each hit; every few hits, all of them.
            const PATTERNS: [u8; 6] = [0b00110, 0b11001, 0b01011, 0b10101, 0b11111, 0b01110];
            self.groups = PATTERNS[(self.hits as usize) % PATTERNS.len()];
            self.level = amount * (0.6 + 0.4 * bass);
        }
        self.last_bass = bass;
        self.level = (self.level - self.level * (RAVE_DECAY * dt).min(1.0)).max(0.0);
        if amount <= 0.0 {
            self.level = 0.0;
        }

        // White strobe chopping over the top when the song is flat out and the hats are going.
        let hot = smooth(0.78, 0.95, intensity) * smooth(0.3, 0.7, highs) * amount;
        let strobe_on = (time * RAVE_STROBE_HZ).fract() < 0.3; // 30% duty cycle
        if hot > 0.05 && strobe_on {
            let s = hot * 0.9;
            if s > self.level {
                return Flash { color: [1.0, 1.0, 1.0], strength: s, groups: 0b11111 };
            }
        }
        let groups = if self.level > 0.01 { self.groups } else { 0 };
        Flash { color: self.color, strength: self.level, groups }
    }
}

/// Rgb as a Vector3 (shader `light` parameter).
fn rgb_vector(c: Rgb) -> Vector3 {
    Vector3::new(c[0], c[1], c[2])
}

/// Rgb as an opaque Color.
fn rgb_color(c: Rgb) -> Color {
    Color::from_rgb(c[0], c[1], c[2])
}

/// `base + c * k`, per channel.
fn add(base: Color, c: Rgb, k: f32) -> Color {
    Color::from_rgb(base.r + c[0] * k, base.g + c[1] * k, base.b + c[2] * k)
}

/// Longest piece a light bar is built from (m), so per-vertex widening follows the distance.
const BAR_SEGMENT: f32 = 6.0;

/// Thin glowing bars, collected per light group and merged into one mesh each.
#[derive(Default)]
struct Bars([Option<MeshBuilder>; LightGroup::COUNT]);

impl Bars {
    /// A bar (a box) of `size` centred at `pos`, lit by group `k`. Long bars are built from
    /// segments of at most [`BAR_SEGMENT`] m (with no caps between them): the shader widens
    /// sub-pixel bars per vertex, which needs vertices all along the bar, not just at its ends.
    fn bar(&mut self, k: usize, pos: Vector3, size: Vector3) {
        let mb = self.0[k].get_or_insert_with(MeshBuilder::with_extents);
        // The long axis, and how many segments it splits into.
        let axis = if size.x >= size.y && size.x >= size.z {
            Vector3::RIGHT
        } else if size.y >= size.z {
            Vector3::UP
        } else {
            Vector3::BACK
        };
        let length = size.dot(axis);
        let count = (length / BAR_SEGMENT).ceil().max(1.0) as usize;
        let seg = length / count as f32;
        let seg_size = size - axis * (length - seg);
        for i in 0..count {
            let centre = pos + axis * (seg * (i as f32 + 0.5) - length * 0.5);
            let (first, last) = (i == 0, i + 1 == count);
            mb.add_box_faces(Transform3D::new(Basis::IDENTITY, centre), seg_size, |n| {
                let along = n.dot(axis);
                (along > -0.5 || first) && (along < 0.5 || last)
            });
        }
    }

    /// A box of `size` placed by `xf`, lit by group `k`.
    fn boxed(&mut self, k: usize, xf: Transform3D, size: Vector3) {
        self.0[k].get_or_insert_with(MeshBuilder::with_extents).add_box(xf, size);
    }

    /// Adds one mesh node per group that got any bars, with that group's material.
    fn finish(self, root: &mut Gd<Node3D>, mats: &[Gd<ShaderMaterial>]) {
        for (k, mb) in self.0.into_iter().enumerate() {
            if let Some(mb) = mb {
                root.add_child(&mesh_instance(&mb.finish().upcast(), &mats[k]));
            }
        }
    }
}

/// An unshadowed MeshInstance3D of `mesh` with `mat`; not yet parented.
fn mesh_instance(mesh: &Gd<Mesh>, mat: &Gd<ShaderMaterial>) -> Gd<MeshInstance3D> {
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(mesh);
    node.set_material_override(&mat.clone().upcast::<Material>());
    node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node
}

/// The floor: one big dark plane below the track, fading off into the dark (`floor.gdshader`).
fn build_floor(root: &mut Gd<Node3D>) {
    let (near, far) = FLOOR_Z;
    let mut plane = PlaneMesh::new_gd();
    plane.set_size(Vector2::new(FLOOR_HALF_X * 2.0, near - far));
    let mut mat = shader_material("floor.gdshader");
    mat.set_shader_parameter("line_x", &SIDE_LINE_X.to_variant());
    mat.set_shader_parameter("ring_h", &(RING_Y - FLOOR_Y).to_variant());
    if let Some(noise) = texture("noise.png") {
        mat.set_shader_parameter("noise_tex", &noise.to_variant());
    }
    let mut node = mesh_instance(&plane.upcast(), &mat);
    node.set_name("Floor");
    node.set_position(Vector3::new(0.0, FLOOR_Y, (near + far) * 0.5));
    root.add_child(&node);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_when_quiet_blazing_at_the_peak() {
        let quiet = peak_brightness(0.0, 0.0, false);
        let verse = peak_brightness(0.3, 0.0, false);
        let build = peak_brightness(0.6, 0.1, false);
        let climax = peak_brightness(1.0, 0.8, true);
        assert!(quiet < 0.08, "quiet should be nearly black: {quiet}");
        assert!(verse < 0.1, "verse should stay dark: {verse}");
        assert!(build > 0.3 && build < 1.0, "build-up should be coming up: {build}");
        assert!(climax >= 2.0, "peak should overdrive: {climax}");
        assert_eq!(scene_lift(0.2), 0.0);
        assert_eq!(scene_lift(1.0), 1.0);
    }

    #[test]
    fn projector_beams_cross_the_track_high_up() {
        for sign in [-1.0_f32, 1.0] {
            let origin = Vector3::new(sign * FIXTURE_X, FIXTURE_Y, -21.0);
            for k in 0..=20 {
                let sweep = k as f32 / 10.0 - 1.0;
                for b in 0..FIXTURE_BEAMS {
                    let u = (b as f32 + 0.5) / FIXTURE_BEAMS as f32 - 0.5;
                    let target = fixture_target(origin, sign, u, sweep);
                    // Height where the beam is over the track's edge nearest the projector, and
                    // over the centre line, if it gets there.
                    for x in [sign * TRACK_HALF_X, 0.0] {
                        let k = (x - origin.x) / (target.x - origin.x);
                        if (0.0..=1.0).contains(&k) {
                            let y = origin.y + k * (target.y - origin.y);
                            assert!(y > 4.0, "sign {sign} sweep {sweep} beam {b}: {y:.2} m over x = {x}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rave_flashes_on_kicks_only_when_on_and_loud() {
        let palette = Palette::from_hands([[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        let kick = |r: &mut RaveState, on: bool, e: f32| {
            r.step(on, e, 0.0, 0.0, 0.0, 0.01, &palette);
            r.step(on, e, 1.0, 0.0, 0.0, 0.01, &palette)
        };
        let mut r = RaveState::default();
        assert!(kick(&mut r, true, 1.0).strength > 0.5);
        let mut r = RaveState::default();
        assert_eq!(kick(&mut r, false, 1.0).strength, 0.0);
        let mut r = RaveState::default();
        assert_eq!(kick(&mut r, true, 0.2).strength, 0.0);
    }
}
