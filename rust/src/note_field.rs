//! M3–M5: notes, bombs, chains, walls and arcs fly in on the beat; notes get cut by the sabers
//! and split in two.
//!
//! Notes, chain links and bombs share one pool (no node allocation during play). Each frame the
//! field:
//! 1. spawns the objects whose half jump has started (song clock, never frame time),
//! 2. sweeps each blade's motion since last frame against every live object's hitbox in
//!    note-local space ([`cut::sweep`]) and judges colour and direction ([`cut::judge`]);
//!    chain links take any direction, and a bomb goes off at any touch,
//! 3. turns missed notes into misses (bombs that fly past are fine),
//! 4. rates the swings of recent good cuts (pre-swing at the cut, follow-through over the next
//!    frames, [`swing`]) and adds their points to the [`ScoreKeeper`], and
//! 5. animates the halves of cut notes (split by the real cut plane, [`Polyhedron::split`]),
//!    and the Jell-O wobble of cubes and halves ([`JellyBody`], drawn by the jelly shaders),
//! 6. moves the walls ([`WallField`]): the head going into one breaks the combo, and every
//!    second inside drains energy; a blade in a wall buzzes,
//! 7. redraws the arcs ([`ArcField`]), which only guide the swing.
//!
//! Chains: the head note is worth up to 85 (pre-swing + accuracy, scored at the cut) and each
//! link a flat 20 once the right saber touches it ([`chain`]).
//!
//! M8: every cube is a [`JellyBody`]. A cube in flight sways with its own acceleration (it brakes
//! as it rises to its row, then jiggles when it stops); a cut half gets a kick along the swing
//! and a dent where the blade came out of the cut face. The springs run here and the vertex
//! shaders bend the meshes (`res://assets/shaders/jelly*.gdshader*`), so a cube's arrow
//! bends with its face. Cut faces show the jelly interior. Bombs aren't jelly: they burst into sparks (M9).
//!
//! M9: the cubes are translucent jelly (`jelly_body.gdshader` traces each view ray through the
//! box, so it needs the jelly's size and, for a cut half, its cut plane as instance uniforms).
//! A cut throws gel droplets that splat on the floor, and a bomb bursts into sparks
//! ([`GelFx`]).
//!
//! Looks: by default the notes are reflective anodized metallic blocks under an optical glass coat
//! (`note_body.gdshader`, `note_cap.gdshader`) with the arrow's wide side at the edge the swing
//! starts from, no wobble, and a spray of sparks on a cut. Mods (such as Jell-O Mode,
//! `Rolandjg/fossaber-jello-mode`) can enable translucent wobbling Jell-O cubes and gel splats via `notes.set_jelly`.
//!
//! M6: the modifiers (No Bombs / Walls / Arrows, Ghost Notes, No Fail) and the NJS override
//! come in with [`FieldOptions`] when a chart is loaded; colours and calm debris can change any time.
//!
//! A seek re-syncs the live notes to the new time and marks the run as
//! practice, so it isn't saved as a high score. Running out of energy fails the level: the
//! remaining notes vanish and [`NoteField::score`] reports `failed`.

use godot::classes::audio_stream_player_3d::AttenuationModel;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    ArrayMesh, AudioStreamPlayer, AudioStreamPlayer3D, INode3D, Material, MeshInstance3D, Node3D, Shader, ShaderMaterial,
    StandardMaterial3D,
};
use godot::prelude::*;

use crate::game::jump::{JumpParams, NjsCurve, NoteJumps};
use crate::game::modifiers::Modifiers;
use crate::arcs::ArcField;
use crate::arena::{TRACK_HALF_X, TRACK_Z};
use crate::audio::HitSound;
use crate::hit_sounds::HitSounds;
use crate::game::score::{max_score, ScoreKeeper, CHAIN_HEAD_MAX, CHAIN_LINK_POINTS, NOTE_MAX};
use crate::game::swing::{self, CutScore, PostSwing};
use crate::gel_fx::GelFx;
use crate::cut_flash::CutFlash;
use crate::gameplay::cut::{self, Blade, Contact, Verdict, BAD_HITBOX_HALF, DOT_HITBOX_HALF, HITBOX_HALF};
use crate::gameplay::arc::ArcCurve;
use crate::gameplay::chain;
use crate::gameplay::grid::{lane_x, layer_y, note_roll, roll_to_direction, NotePath, HIT_Z};
use crate::gameplay::wall::WallBox;
use crate::hit_popups::{score_color, HitPopups, Mark, PopupId, BAD_COLOR, PENDING_COLOR};
use crate::jelly::body::{JellyBody, HALF_JELLY, NOTE_JELLY};
use crate::jelly::rounded::RoundedBox;
use crate::jelly::slicer::{SplitScratch, TriHull};
use crate::jelly::tessellate;
use crate::maps::model::{Beatmap, CutDirection, DifficultyInfo, Hand};
use crate::mods::{self, CutMode, NoteInfo};
use crate::saber::Saber;
use crate::saber_hand::SaberHand;
use crate::score_hud::ScoreHud;
use crate::song_player::{PlayState, SongPlayer};
use crate::walls::WallField;

/// Default note colours, [left, right].
pub const LEFT_COLOR: Color = Color::from_rgb(1.0, 0.15, 0.25);
pub const RIGHT_COLOR: Color = Color::from_rgb(0.15, 0.45, 1.0);

/// Half the cube's size: 0.48 m blocks, 12 cm apart on the 0.6 m grid, a hair inside the hitbox.
const CUBE_HALF: f32 = 0.24;
/// Chain links are thin slices along the chain.
const LINK_HALF: Vector3 = Vector3::new(CUBE_HALF, 0.07, CUBE_HALF);
/// Chain link hitbox half-extents (m): thin along Y like the link.
const LINK_HITBOX: Vector3 = Vector3::new(HITBOX_HALF.x, 0.15, HITBOX_HALF.z);
/// The swing direction is also judged over this much of the blade's recent motion (s), so one
/// jittery tracking frame can't turn a good cut into a bad one.
const SWING_SMOOTH_WINDOW: f64 = 0.035;
/// The bomb: a sea mine. A round core with blunt spikes poking out (along the 6 axes and the
/// 8 cube diagonals), each spike ending in a small glowing cap.
const BOMB_CORE_RADIUS: f32 = 0.12;
const BOMB_SPIKE_BASE: f32 = 0.034;
const BOMB_SPIKE_TIP: f32 = 0.013;
/// Spike tips, from the centre.
const BOMB_RADIUS: f32 = 0.18;
/// Any blade inside this box (bomb-local) sets the bomb off.
const BOMB_HITBOX: Vector3 = Vector3::splat(0.18);
/// The head counts as a small sphere around the eyes.
const HEAD_RADIUS: f32 = 0.08;
/// Where the energy bar's centre sits (field space): under the track, below the bottom row.
const ENERGY_BAR_AT: Vector3 = Vector3::new(0.0, 0.42, -1.5);
/// The head can be inside a wall this long (s) before it counts: brushing one is forgiven.
const WALL_GRACE: f64 = 0.35;
/// The music goes under water at this rate (1/s) when the head enters a wall, and back out at this.
const UNDERWATER_IN: f32 = 9.0;
const UNDERWATER_OUT: f32 = 4.0;
/// A blade riding an arc buzzes this often (s).
const ARC_BUZZ: f64 = 0.04;
/// A blade in a wall buzzes this often (s).
const WALL_BUZZ: f64 = 0.1;
/// Note visuals made up front; more are allocated only if a chart needs them.
const NOTE_POOL: usize = 64;
/// Cut-half pool cap, and a half's lifetime and final shrink-out time (s).
const DEBRIS_POOL_MAX: usize = 48;
const DEBRIS_LIFETIME: f32 = 0.9;
const DEBRIS_SHRINK: f32 = 0.3;
/// A cut face cools from plasma-seared white-hot with this time constant (s).
const CUT_HEAT_TIME: f32 = 0.13;
/// Downward acceleration on cut halves (m/s²), lighter than real gravity.
const DEBRIS_GRAVITY: f32 = 7.0;
/// Keep halves chunky: the visual split never strays further than this from the centre.
const MAX_SLICE_OFFSET: f32 = 0.12;
/// The clock jumping back further than this without a seek (an audio stall) re-syncs the notes.
const JUMP_THRESHOLD: f64 = 0.5;
/// How often the HUD text is refreshed (Hz).
const HUD_HZ: f64 = 10.0;
/// Ghost Notes: cubes vanish at this fraction of their approach, arrows and dots at the second.
const GHOST_BODY_AT: f32 = 0.4;
const GHOST_MARK_AT: f32 = 0.75;
/// Shader paths for the classic and jelly looks.
const BODY_SHADER: &str = "res://assets/shaders/note_body.gdshader";
const CAP_SHADER: &str = "res://assets/shaders/note_cap.gdshader";
const JELLY_BODY_SHADER: &str = "res://assets/shaders/jelly_body.gdshader";
const JELLY_CAP_SHADER: &str = "res://assets/shaders/jelly_cap.gdshader";
const MARK_SHADER: &str = "res://assets/shaders/jelly_mark.gdshader";
/// How bright the white inlaid marks glow on the front face (calibrated so pure white stays crisp
/// without blowing out MSAA coverage along diagonal arrow edges).
const CLASSIC_MARK_GAIN: f32 = 1.24;
const JELLY_MARK_GAIN: f32 = 1.30;
/// Outward feather collar width (m) on mark meshes for analytical screen-space edge anti-aliasing.
const MARK_AA_SKIRT: f32 = 0.008;
/// Where the arrow and dot sit on a cube (cube space): just off the front face, in its middle.
/// The arrow meshes carry their own offset up the face.
const ARROW_AT: Vector3 = Vector3::new(0.0, 0.0, CUBE_HALF + 0.005);
const DOT_AT: Vector3 = Vector3::new(0.0, 0.0, CUBE_HALF + 0.005);
/// The classic arrow: a wide, flat white chevron pointing along +Y, its wide side flat against
/// the edge the swing starts from (just inside the face's recessed panel) and its tip pointing
/// into the face, the way the blade travels. About 70% of the face wide.
/// Width, tip and base height (cube space).
const ARROW_WIDTH: f32 = 0.36;
/// The classic arrow's corners are rounded off with this radius (m).
const ARROW_ROUND: f32 = 0.014;
const ARROW_TIP_Y: f32 = -0.043;
const ARROW_BASE_Y: f32 = -0.165;
/// Dot mark radius (m), and the mark fill colour.
const DOT_RADIUS: f32 = 0.07;
const MARK_FILL: Color = Color::from_rgba(1.0, 1.0, 1.0, 1.0);
/// Alpha 0 tells the mark shader not to boost the rim.
const MARK_RIM: Color = Color::from_rgba(0.03, 0.03, 0.05, 0.0);
/// Cube edges are rounded with this radius (m), in this many steps per 45°.
const BEVEL_RADIUS: f32 = 0.04;
const BEVEL_STEPS: usize = 4;
/// …and then swollen into a squircle with this exponent: high enough that it reads as a cube with
/// crisp rounded edges and near-flat faces, with a hint of bow left in the edges (higher is
/// boxier; 5 looked like a pebble, 12 like a plain box).
const SQUIRCLE_POWER: f32 = 9.0;
/// The flat middle of each face is cut into this many pieces per edge for the wobble.
const CUBE_SUBDIVISIONS: usize = 3;
/// Cut halves: no tessellated triangle edge is longer than this (m), up to this many pieces.
const HALF_MAX_EDGE: f32 = 0.1;
const HALF_MAX_DIVISIONS: usize = 4;
/// Song time step for a cube's acceleration (central difference over its path).
const ACCEL_STEP: f64 = 1.0 / 120.0;
/// A cube pops in with this upward fling of its outer parts (m/s).
const SPAWN_KICK: f32 = 0.5;
/// A cut half's outer parts follow the blade at this speed (m/s), half as much with calm debris.
const HALF_KICK: f32 = 2.0;
/// …and the cut face dents in this fast (m/s) where the blade left it.
const HALF_POKE: f32 = 1.5;
/// Gel droplets thrown by a good and a bad cut; sparks from a bomb.
const GOOD_DROPS: usize = 12;
const BAD_DROPS: usize = 7;
const BOMB_SPARKS: usize = 36;
const SPARK_COLOR: Color = Color::from_rgb(1.6, 1.4, 2.2);
/// Hit-stop: a good cut's halves hang where they were cut for this long (s), longer for a harder
/// swing, before they fly. Only the halves: the song and the other notes never stop.
const HIT_STOP: (f32, f32) = (0.025, 0.045);

/// How hard a swing was, 0 (a lazy flick) to 1 (a full swing), from the blade's speed across the
/// note at contact (m/s). Everything about a cut scales with it.
fn swing_power(speed: f32) -> f32 {
    ((speed - 1.5) / 7.5).clamp(0.0, 1.0)
}

/// A cheap repeatable 0..1 from a contact, to vary the halves' spin cut to cut.
fn contact_jitter(contact: &Contact) -> f32 {
    // The classic sin-fract shader hash.
    let seed = contact.point.x * 91.37 + contact.point.y * 79.19 + contact.plane_offset * 53.3;
    (seed.sin() * 43758.547).fract().abs()
}

/// A cut half's launch: how fast it flies off and spins (rad/s), from the swing.
fn half_launch(swing: Vector3, normal: Vector3, sign: f32, njs: f32, power: f32, calm: bool) -> (Vector3, f32) {
    if calm {
        // Just drift apart and drop.
        return (Vector3::new(0.0, 0.2, njs * 0.25) + normal * (0.5 * sign), 0.0);
    }
    let velocity = Vector3::new(0.0, 0.4, njs * 0.25) + swing * (0.8 + 4.2 * power) + normal * (sign * (0.6 + 1.0 * power));
    (velocity, 4.0 + 10.0 * power)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Where a note is in its life: still flying, or judged.
enum NoteState {
    Pending,
    Good,
    Bad,
    Missed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// What a pooled object is.
enum Kind {
    Note,
    ChainHead,
    Link,
    Bomb,
}

impl Kind {
    /// Best score before the multiplier (0: not scored).
    fn max_points(self) -> u32 {
        match self {
            Kind::Note => NOTE_MAX,
            Kind::ChainHead => CHAIN_HEAD_MAX,
            Kind::Link => CHAIN_LINK_POINTS,
            Kind::Bomb => 0,
        }
    }

    /// Counts toward the score and note totals (everything but bombs).
    fn scored(self) -> bool {
        self != Kind::Bomb
    }

    /// Swung at on purpose (the autoplayer aims for these; links come along with their head).
    fn is_target(self) -> bool {
        matches!(self, Kind::Note | Kind::ChainHead)
    }
}

/// One object from the chart, with its flight path and current state.
struct NoteSpec {
    path: NotePath,
    /// Meaningless for bombs.
    hand: Hand,
    kind: Kind,
    dot: bool,
    /// Rotation about +Z that points local +Y along the cut direction.
    roll: f32,
    state: NoteState,
    visual: Option<usize>,
    /// Chain heads: how far past the head the links reach (m).
    reach: f32,
    /// How far the cube is turned as it flies in (roll, pitch, yaw; radians): it settles onto its
    /// real angle early in its jump ([`NotePath::settle`]).
    tilt: Vector3,
    /// Picks which of a mod's note models it wears ([`mods::NoteStyle::variant_index`]): its
    /// place in the chart, shared by a chain's links with their head so a chain is all one model.
    seed: u32,
}

impl NoteSpec {
    /// The cube's real orientation (for cutting).
    fn basis(&self) -> Basis {
        Basis::from_axis_angle(Vector3::BACK, self.roll)
    }

    /// How it's drawn at `t`: still turning into place while it arrives.
    fn visual_basis(&self, t: f64) -> Basis {
        let w = self.path.settle(t);
        if w.abs() < 1e-4 {
            return self.basis();
        }
        let tilt = self.tilt * w;
        Basis::from_axis_angle(Vector3::BACK, self.roll + tilt.x)
            * Basis::from_axis_angle(Vector3::RIGHT, tilt.y)
            * Basis::from_axis_angle(Vector3::UP, tilt.z)
    }
}

/// A note's arrival tilt, the same every run (from its index in the chart).
fn arrival_tilt(i: usize) -> Vector3 {
    let mut h = (i as u32).wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    let mut next = || {
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        (h >> 8) as f32 / (1u32 << 24) as f32
    };
    let side = if next() < 0.5 { -1.0 } else { 1.0 };
    // Kept small: a hint of the cube settling, not a spin.
    let roll = side * (5.0 + 5.0 * next());
    let pitch = -2.0 - 3.0 * next();
    let yaw = (next() - 0.5) * 6.0;
    Vector3::new(roll.to_radians(), pitch.to_radians(), yaw.to_radians())
}

/// A pooled note's scene nodes: one of each mesh, shown or hidden per kind.
struct NoteVisual {
    root: Gd<Node3D>,
    body: Gd<MeshInstance3D>,
    arrow: Gd<MeshInstance3D>,
    dot: Gd<MeshInstance3D>,
    bomb: Gd<MeshInstance3D>,
    /// A mod's model for this note ([`mods::NoteStyle`]), shown instead of the body.
    model: Gd<MeshInstance3D>,
    /// The mod model's transform in the note, and whether it stays upright.
    model_local: Option<(Transform3D, bool)>,
    jelly: JellyBody,
    /// The shaders were last handed a non-zero wobble.
    wobbling: bool,
}

impl NoteVisual {
    /// Hand the wobble to the cube's shaders (body, arrow and dot all bend together).
    fn upload_jelly(&mut self) {
        let settled = self.jelly.is_settled();
        if settled && !self.wobbling {
            return;
        }
        let (sway, dent) = if settled { (Vector3::ZERO, Vector4::ZERO) } else { (self.jelly.sway(), self.jelly.dent()) };
        let (sway, dent) = (sway.to_variant(), dent.to_variant());
        for node in [&mut self.body, &mut self.arrow, &mut self.dot] {
            node.set_instance_shader_parameter("jelly_sway", &sway);
            node.set_instance_shader_parameter("jelly_dent", &dent);
        }
        self.wobbling = !settled;
    }
}

/// A pooled cut half in flight.
struct Debris {
    node: Gd<MeshInstance3D>,
    position: Vector3,
    rotation: Basis,
    velocity: Vector3,
    spin_axis: Vector3,
    spin: f32,
    jelly: JellyBody,
    wobbling: bool,
    age: f32,
    /// Hit-stop left (s): the piece hangs still until it runs out.
    hold: f32,
    live: bool,
    /// Mesh space → piece space (a mod model's half carries its model transform).
    local: Transform3D,
}

/// Meshes and materials shared by every note, built once in `ready`.
struct Resources {
    /// Rounded cube and chain link: their shapes (for cutting) and meshes (for drawing).
    cube: RoundedBox,
    link: RoundedBox,
    cube_hull: TriHull,
    link_hull: TriHull,
    box_mesh: Gd<ArrayMesh>,
    link_mesh: Gd<ArrayMesh>,
    /// Surface 0 the core and spikes, surface 1 the glowing tips; the materials are on the mesh.
    bomb_mesh: Gd<ArrayMesh>,
    classic: Look,
    jelly: Look,
}

/// How the notes look: the classic solid blocks, or Jello mode's wobbly translucent cubes.
struct Look {
    arrow_mesh: Gd<ArrayMesh>,
    dot_mesh: Gd<ArrayMesh>,
    /// The arrow and dot (`jelly_mark.gdshader`).
    mark_mat: Gd<ShaderMaterial>,
    /// [left, right]
    body_mat: [Gd<ShaderMaterial>; 2],
    cap_mat: [Gd<ShaderMaterial>; 2],
}

impl Resources {
    /// The jelly look when Jello mode is on, else the classic one.
    fn look(&self, jelly: bool) -> &Look {
        if jelly { &self.jelly } else { &self.classic }
    }
}

/// A good cut whose follow-through is still being rated.
struct PendingCut {
    side: Hand,
    post: PostSwing,
    /// Saber-history time of the last blade sample fed to `post`.
    fed_until: f64,
    pre: u32,
    acc: u32,
    multiplier: u32,
    popup: PopupId,
}

/// How a chart is played: picked in the menus before the song starts.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FieldOptions {
    pub modifiers: Modifiers,
    /// Note jump speed for every chart instead of its own.
    pub njs_override: Option<f32>,
}

/// What the autoplayer should swing at next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwingTarget {
    pub hit_time: f64,
    /// Where the note(s) cross the hit plane (field space).
    pub position: Vector3,
    /// Swing direction across the note face.
    pub direction: Vector2,
    /// Half the distance spanned by notes cut in this one swing (or how far a chain reaches).
    pub spread: f32,
    /// Seconds until this hand's next note after this swing.
    pub next_gap: f64,
}

/// The gameplay field: spawns, cuts, scores and animates everything that flies at the player.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct NoteField {
    #[export]
    left_hand: Option<Gd<SaberHand>>,
    #[export]
    right_hand: Option<Gd<SaberHand>>,
    /// The player's head (the XR camera), kept out of walls.
    #[export]
    head: Option<Gd<Node3D>>,

    song: Option<Gd<SongPlayer>>,
    notes: Vec<NoteSpec>,
    jump: Option<JumpParams>,
    spawn_cursor: usize,
    /// Longest time any note is on screen before its hit (s): how far `spawn` looks ahead.
    spawn_lead: f64,
    /// Indices into `notes` that have a visual.
    active: Vec<usize>,
    visuals: Vec<NoteVisual>,
    free_visuals: Vec<usize>,
    debris: Vec<Debris>,
    split_scratch: SplitScratch,
    mesh_verts: Vec<Vector3>,
    mesh_normals: Vec<Vector3>,
    subdiv_scratch: Vec<[Vector3; 3]>,
    res: Option<Resources>,
    walls: Option<WallField>,
    arcs: Option<ArcField>,
    gel: Option<GelFx>,
    flash: Option<CutFlash>,
    sounds: Option<HitSounds>,
    hit_style: crate::hit_styles::HitStyle,
    /// Notes and chain links (everything but bombs).
    scorable: usize,
    /// The head has been in a wall for longer than [`WALL_GRACE`] (it counted).
    head_in_wall: bool,
    /// How long the head has been inside walls without leaving (s).
    wall_time: f64,
    /// Song time of each blade's last in-wall buzz.
    wall_buzz: [f64; 2],
    /// The head is inside a wall this frame (no grace).
    head_in_wall_now: bool,
    /// How far under water the music sounds (0..1), easing toward the head being in a wall.
    underwater: f32,
    /// When each hand last buzzed for riding an arc (song s).
    arc_buzz: [f64; 2],
    /// Looping harmonic hum while each hand rides an arc.
    arc_hum: [Option<Gd<AudioStreamPlayer3D>>; 2],
    /// Smoothed arc-ride strength per hand for audio fade.
    arc_hum_level: [f32; 2],
    /// Looping deep electromagnetic barrier hum while the head stays inside a wall.
    wall_hum: Option<Gd<AudioStreamPlayer>>,
    /// Cooldown for the subtle low-energy heartbeat pulse.
    danger_timer: f32,

    score: ScoreKeeper,
    pending: Vec<PendingCut>,
    popups: HitPopups,
    /// The song was seeked: not a real run.
    practice: bool,
    /// Song time the run starts at: notes before it never come, and walls before it don't hurt
    /// (the run-up to a start point or checkpoint).
    start_floor: f64,
    options: FieldOptions,
    /// [left, right] note colours.
    #[init(val = [LEFT_COLOR, RIGHT_COLOR])]
    colors: [Color; 2],
    /// Cut halves fall without spinning (reduce motion).
    calm_debris: bool,
    /// `SongPlayer::seek_count` as of the last frame.
    seen_seeks: u32,
    hud: Option<ScoreHud>,
    hud_timer: f64,
    last_time: f64,
    last_state: Option<PlayState>,
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for NoteField {
    /// Build the shared meshes, sub-systems, hum players, note pool and HUD.
    fn ready(&mut self) {
        // After the sabers have recorded this frame's blade positions.
        self.base_mut().set_process_priority(10);
        self.res = Some(build_resources(self.colors));
        let mut walls = WallField::new();
        walls.set_colors(self.colors);
        self.walls = Some(walls);
        let mut base = self.base().clone().upcast::<Node3D>();
        self.arcs = Some(ArcField::new(&mut base, self.colors));
        let mut gel = GelFx::new(&mut base);
        // Gel splats on the track; anything that misses it falls into the void.
        gel.set_floor_area((-TRACK_HALF_X, TRACK_HALF_X), TRACK_Z);
        self.gel = Some(gel);
        self.flash = Some(CutFlash::new(&mut base));
        let mut sounds = HitSounds::new(&mut base);
        sounds.set_style(self.hit_style);
        self.sounds = Some(sounds);
        let arc_stream = crate::audio::arc_hum_loop();
        for k in 0..2 {
            let mut p = AudioStreamPlayer3D::new_alloc();
            p.set_bus(crate::audio::SFX_BUS);
            p.set_stream(&arc_stream);
            p.set_attenuation_model(AttenuationModel::INVERSE_DISTANCE);
            p.set_unit_size(2.6);
            p.set_panning_strength(0.75);
            p.set_attenuation_filter_db(0.0);
            base.add_child(&p);
            self.arc_hum[k] = Some(p);
        }
        let mut wall_hum = AudioStreamPlayer::new_alloc();
        wall_hum.set_name("WallHum");
        wall_hum.set_bus(crate::audio::SFX_BUS);
        wall_hum.set_stream(&crate::audio::wall_loop());
        wall_hum.set_volume_db(-80.0);
        base.add_child(&wall_hum);
        self.wall_hum = Some(wall_hum);
        for _ in 0..NOTE_POOL {
            let i = self.new_visual();
            self.free_visuals.push(i);
        }
        self.build_hud();
    }

    /// Per-frame step, driven by the song clock (see the module docs for the order).
    fn process(&mut self, delta: f64) {
        let Some(song) = self.song.clone() else { return };
        for c in mods::take_score_commands() {
            if self.score.failed {
                break;
            }
            match c {
                mods::ScoreCommand::AddScore(n) => self.score.mod_points(n),
                mods::ScoreCommand::AddEnergy(e) => self.score.mod_energy(e),
            }
        }
        let (t, paused, state, seeks) = {
            let s = song.bind();
            (s.time(), s.is_paused(), s.state(), s.seek_count())
        };

        if state == PlayState::Idle || self.score.failed {
            self.clear_active();
            self.head_in_wall_now = false;
            self.silence_arc_hum();
        } else {
            if seeks != self.seen_seeks {
                self.seen_seeks = seeks;
                self.start_floor = f64::NEG_INFINITY;
                self.rewind(t);
                self.practice = true;
            } else if t < self.last_time - JUMP_THRESHOLD {
                // The clock stalled and snapped back: pick up from there (not the player's doing).
                self.rewind(t);
            }
            self.spawn(t);
            let song_dt = if !paused && t > self.last_time { t - self.last_time } else { 0.0 };
            if song_dt > 0.0 {
                self.detect_cuts(self.last_time, t);
            }
            self.update_notes(t, song_dt as f32);
            self.update_walls(t, song_dt);
            self.update_arcs(t, song_dt);
        }
        let advancing = state == PlayState::Playing || state == PlayState::LeadIn;
        if paused || !advancing {
            self.finish_all_pending();
        } else {
            self.update_pending();
        }
        if paused {
            self.silence_arc_hum();
        }
        if state == PlayState::Finished && self.last_state != Some(PlayState::Finished) {
            self.log_summary("song finished");
        }
        self.last_state = Some(state);
        self.last_time = t;
        let dt = if paused { 0.0 } else { delta as f32 };
        self.update_debris(dt);
        let floor = -self.base().get_global_position().y;
        if let Some(gel) = self.gel.as_mut() {
            gel.set_floor(floor);
            gel.step(dt);
        }
        if let Some(f) = self.flash.as_mut() {
            f.step(dt);
        }
        self.popups.step(dt);
        if let Some(hud) = self.hud.as_mut() {
            hud.step(&self.score, delta as f32);
        }
        self.update_underwater(delta as f32, state == PlayState::Playing && !paused);
        // Subtle low-energy warning heartbeat pulse while critically low on energy.
        let can_fail = !self.score.failed && !self.score.no_fail;
        let low_energy = state == PlayState::Playing && !paused && can_fail && self.score.energy < 0.25;
        if low_energy {
            self.danger_timer -= delta as f32;
            if self.danger_timer <= 0.0 {
                let urgency = (1.0 - self.score.energy / 0.25).clamp(0.0, 1.0);
                self.danger_timer = 1.05 - 0.35 * urgency;
                if let Some(s) = self.sounds.as_mut() {
                    s.play_danger_pulse(ENERGY_BAR_AT, urgency);
                }
            }
        } else {
            self.danger_timer = 0.2;
        }

        self.hud_timer -= delta;
        if self.hud_timer <= 0.0 {
            self.hud_timer = 1.0 / HUD_HZ;
            self.update_hud();
        }
    }
}

impl NoteField {
    /// The song player whose clock drives the field.
    pub fn set_song(&mut self, song: Gd<SongPlayer>) {
        self.song = Some(song);
    }

    /// Replace the chart. `bpm` is the song's base BPM from Info.dat.
    pub fn load(&mut self, map: &Beatmap, bpm: f64, diff: &DifficultyInfo, options: FieldOptions) {
        self.clear_active();
        if let Some(gel) = self.gel.as_mut() {
            gel.clear();
        }
        if let Some(f) = self.flash.as_mut() {
            f.clear();
        }
        self.options = options;
        let m = options.modifiers;
        let njs = options.njs_override.map_or(diff.njs, f64::from);
        let jump = JumpParams::new(bpm, njs, diff.offset, diff.difficulty);
        // The map's speed changes, unless the player fixed the speed.
        let curve = if options.njs_override.is_some() { NjsCurve::default() } else { NjsCurve::new(&map.njs_events) };
        let jumps = NoteJumps::new(jump, curve);
        let secs = |beat: f64| map.timing.beat_to_seconds(beat);
        // `jump_beat`: the beat whose speed it flies at (its own; a chain link takes its head's).
        let spec = |beat: f64, jump_beat: f64, x: f32, y: f32, hand: Hand, kind: Kind, dot: bool, roll: f32, seed: usize| NoteSpec {
            path: {
                let (njs, hjs) = jumps.at(jump_beat);
                NotePath::at(secs(beat), x, y, njs, hjs)
            },
            hand,
            kind,
            dot,
            roll,
            state: NoteState::Pending,
            visual: None,
            reach: 0.0,
            tilt: Vector3::ZERO,
            seed: seed as u32,
        };

        let mut notes: Vec<NoteSpec> = map
            .notes
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let (x, y) = (lane_x(n.lane), layer_y(n.layer));
                let roll = note_roll(n.direction, n.angle_offset);
                spec(n.beat, n.beat, x, y, n.hand, Kind::Note, n.direction == CutDirection::Any || m.no_arrows, roll, k)
            })
            .collect();
        // Chains: the matching note becomes the head (or one is made from the chain), then the links.
        for (c, head) in map.chains.iter().zip(chain::match_heads(&map.notes, &map.chains)) {
            let i = head.unwrap_or_else(|| {
                let (x, y) = (lane_x(c.lane), layer_y(c.layer));
                let dot = c.direction == CutDirection::Any || m.no_arrows;
                let seed = notes.len();
                notes.push(spec(c.beat, c.beat, x, y, c.hand, Kind::Note, dot, note_roll(c.direction, 0.0), seed));
                notes.len() - 1
            });
            notes[i].kind = Kind::ChainHead;
            notes[i].reach = chain::chain_reach(c);
            let seed = notes[i].seed as usize;
            for l in chain::chain_links(c) {
                notes.push(spec(l.beat, c.beat, l.x, l.y, c.hand, Kind::Link, true, l.roll, seed));
            }
        }
        for b in map.bombs.iter().filter(|_| !m.no_bombs) {
            let seed = notes.len();
            notes.push(spec(b.beat, b.beat, lane_x(b.lane), layer_y(b.layer), Hand::Left, Kind::Bomb, false, 0.0, seed));
        }
        notes.sort_by(|a, b| a.path.hit_time.total_cmp(&b.path.hit_time));
        for (i, n) in notes.iter_mut().enumerate() {
            n.tilt = arrival_tilt(i);
        }
        self.spawn_lead = notes.iter().map(|n| n.path.hit_time - n.path.spawn_time()).fold(0.0, f64::max);
        self.notes = notes;
        self.scorable = self.notes.iter().filter(|n| n.kind.scored()).count();

        let walls = map
            .walls
            .iter()
            .filter(|_| !m.no_walls)
            .map(|w| {
                let (njs, hjs) = jumps.at(w.beat);
                WallBox::new(w, secs(w.beat), secs(w.beat + w.duration), njs, hjs)
            })
            .collect();
        if let Some(f) = self.walls.as_mut() {
            f.load(walls);
        }
        let arcs = map.arcs.iter().map(|a| (ArcCurve::new(a, secs(a.head.beat), secs(a.tail.beat)), a.hand, jumps.at(a.head.beat))).collect();
        if let Some(f) = self.arcs.as_mut() {
            f.load(arcs);
        }

        let count = |k: Kind| self.notes.iter().filter(|n| n.kind == k).count();
        godot_print!(
            "[NoteField] {} notes ({} chain heads + {} links), {} bombs, {} walls, {} arcs | NJS {:.1}, half jump {:.2} beats = {:.2} s / {:.1} m",
            self.scorable,
            count(Kind::ChainHead),
            count(Kind::Link),
            count(Kind::Bomb),
            self.walls.as_ref().map_or(0, WallField::len),
            self.arcs.as_ref().map_or(0, ArcField::len),
            jump.njs,
            jump.half_jump_beats,
            jump.half_jump_seconds,
            jump.half_jump_distance
        );
        if jumps.varies() {
            godot_print!("[NoteField] {} NJS changes; longest half jump {:.2} s", map.njs_events.len(), jumps.max_half_jump_seconds());
        }
        let best = max_score(self.notes.iter().filter(|n| n.kind.scored()).map(|n| n.kind.max_points()));
        godot_print!("[NoteField] best possible score {best}");
        self.jump = Some(jump);
        self.spawn_cursor = 0;
        self.start_floor = f64::NEG_INFINITY;
        self.reset_stats();
    }

    /// Start a fresh run (call right after `SongPlayer::play_from`): nothing before `floor`
    /// comes, `practice` runs aren't saved, and `tolerance` scales the health (practice mode).
    pub fn begin_run(&mut self, floor: f64, practice: bool, tolerance: Option<f32>) {
        self.start_floor = floor;
        self.reset_stats();
        self.practice = practice;
        if let Some(t) = tolerance {
            self.score.set_tolerance(t);
        }
        self.update_hud();
    }

    /// When the first object (note or wall) appears, in song time.
    pub fn first_spawn_time(&self) -> Option<f64> {
        let note = self.notes.iter().map(|n| n.path.spawn_time()).reduce(f64::min);
        let wall = self.walls.as_ref().and_then(WallField::first_spawn);
        match (note, wall) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Lead-in needed so the first object can fly its whole half jump (at least `min` seconds).
    pub fn required_lead_in(&self, min: f64) -> f64 {
        let note = self.notes.iter().map(|n| n.path.spawn_time()).fold(f64::INFINITY, f64::min);
        let wall = self.walls.as_ref().and_then(WallField::first_spawn).unwrap_or(f64::INFINITY);
        // Half a second of margin before the earliest spawn (spawn times before 0 are negative).
        min.max(-note.min(wall) + 0.5)
    }

    /// Track the player's head from `head` instead (the desktop autoplayer's stand-in).
    pub fn track_head(&mut self, head: Gd<Node3D>) {
        self.head = Some(head);
    }

    /// Would a blade from `base` to `tip` (field space) touch a live bomb at any moment in
    /// [`t0`, `t1`], with `margin` to spare?
    pub fn bomb_near(&self, base: Vector3, tip: Vector3, t0: f64, t1: f64, margin: f32) -> bool {
        let half = BOMB_HITBOX + Vector3::splat(margin);
        let start = self.notes.partition_point(|n| n.path.hit_time < t0 - 0.5);
        self.notes[start..]
            .iter()
            .take_while(|n| n.path.spawn_time() <= t1)
            .filter(|n| n.kind == Kind::Bomb && n.state == NoteState::Pending)
            .any(|n| {
                (0..=3).any(|k| {
                    let c = n.path.position(t0 + (t1 - t0) * k as f64 / 3.0);
                    crate::gameplay::geom::segment_hits_box(base - c, tip - c, half).is_some()
                })
            })
    }

    /// Would a head at `p` (field space) be inside a wall at any moment in [`t0`, `t1`]?
    pub fn wall_covers(&self, p: Vector3, t0: f64, t1: f64) -> bool {
        self.walls.as_ref().is_some_and(|w| w.covers_during(p, HEAD_RADIUS, t0, t1))
    }

    /// Start a fresh run from the song's current time (call right after `SongPlayer::play`).
    pub fn reset_stats(&mut self) {
        if self.judged() > 0 {
            self.log_summary("reset");
        }
        self.pending.clear();
        self.popups.clear();
        self.score = ScoreKeeper::new(self.options.modifiers.no_fail);
        self.practice = false;
        self.head_in_wall = false;
        self.wall_time = 0.0;
        self.wall_buzz = [f64::NEG_INFINITY; 2];
        self.arc_buzz = [f64::NEG_INFINITY; 2];
        for n in &mut self.notes {
            n.state = NoteState::Pending;
        }
        let t = self.song_time();
        self.seen_seeks = self.song.as_ref().map_or(0, |s| s.bind().seek_count());
        self.rewind(t);
        self.last_time = t;
        self.update_hud();
    }

    /// The current run's score.
    pub fn score(&self) -> &ScoreKeeper {
        &self.score
    }

    /// The run was seeked, so it doesn't count.
    pub fn is_practice(&self) -> bool {
        self.practice
    }

    /// Note, saber-trail and arc colours, [left, right].
    pub fn set_colors(&mut self, colors: [Color; 2]) {
        self.colors = colors;
        if let Some(res) = self.res.as_mut() {
            for k in 0..2 {
                paint_body(&mut res.classic.body_mat[k], colors[k]);
                paint_cap(&mut res.classic.cap_mat[k], colors[k]);
                paint_jelly_body(&mut res.jelly.body_mat[k], colors[k]);
                paint_cap(&mut res.jelly.cap_mat[k], colors[k]);
            }
        }
        if let Some(a) = self.arcs.as_mut() {
            a.set_colors(colors);
        }
        if let Some(w) = self.walls.as_mut() {
            w.set_colors(colors);
        }
    }

    /// Reduce motion: cut halves drift and drop instead of spinning off.
    pub fn set_calm_debris(&mut self, on: bool) {
        self.calm_debris = on;
    }

    /// Pick the hit sound set.
    pub fn set_hit_style(&mut self, style: crate::hit_styles::HitStyle) {
        self.hit_style = style;
        if let Some(s) = self.sounds.as_mut() {
            s.set_style(style);
        }
    }

    /// Notes judged so far (good + bad + missed).
    fn judged(&self) -> usize {
        (self.score.good + self.score.bad + self.score.missed) as usize
    }

    /// The song clock (s), 0 without a song.
    pub fn song_time(&self) -> f64 {
        self.song.as_ref().map_or(0.0, |s| s.bind().time())
    }

    /// The song is playing (or in its lead-in), not paused, and the run hasn't failed.
    pub fn is_running(&self) -> bool {
        self.song.as_ref().is_some_and(|s| {
            let s = s.bind();
            !s.is_paused() && matches!(s.state(), PlayState::LeadIn | PlayState::Playing)
        }) && !self.score.failed
    }

    /// The next swing for `hand`: the first pending note no older than `window` seconds,
    /// grouped with same-hand notes due at (nearly) the same moment.
    pub fn autoplay_target(&self, hand: Hand, t: f64, window: f64) -> Option<SwingTarget> {
        const GROUP: f64 = 0.06;
        let start = self.notes.partition_point(|n| n.path.hit_time < t - window);
        let mut mine = self.notes[start..]
            .iter()
            .filter(|n| n.kind.is_target() && n.hand == hand && n.state == NoteState::Pending);
        let first = mine.next()?;
        let mut sum = Vector2::new(first.path.x, first.path.y);
        let mut points = vec![sum];
        let mut next_gap = f64::INFINITY;
        for n in mine {
            if n.path.hit_time - first.path.hit_time <= GROUP {
                let p = Vector2::new(n.path.x, n.path.y);
                sum += p;
                points.push(p);
            } else {
                next_gap = n.path.hit_time - first.path.hit_time;
                break;
            }
        }
        let centre = sum / points.len() as f32;
        let spread = points.iter().map(|p| (*p - centre).length()).fold(first.reach, f32::max);
        let direction = if first.dot {
            Vector2::new(0.0, -1.0)
        } else {
            let (x, y) = roll_to_direction(first.roll);
            Vector2::new(x, y)
        };
        Some(SwingTarget {
            hit_time: first.path.hit_time,
            position: Vector3::new(centre.x, centre.y, HIT_Z),
            direction,
            spread,
            next_gap,
        })
    }

    /// The saber hand node for `hand`, if wired up.
    pub fn hand_node(&self, hand: Hand) -> Option<Gd<SaberHand>> {
        match hand {
            Hand::Left => self.left_hand.clone(),
            Hand::Right => self.right_hand.clone(),
        }
    }

    // ---- per-frame steps ----

    /// Song time jumped: drop live notes and pick up from `t`.
    fn rewind(&mut self, t: f64) {
        self.clear_active();
        let t = t.max(self.start_floor);
        self.spawn_cursor = self.notes.partition_point(|n| n.path.hit_time < t);
        for n in &mut self.notes[self.spawn_cursor..] {
            n.state = NoteState::Pending;
        }
    }

    /// Give a visual to every pending note whose half jump has begun by `t`. Notes are in hit
    /// order, but with NJS changes a slow note can appear before a faster one due earlier, so
    /// this looks ahead as far as the longest lead and moves the cursor past the front run of
    /// notes that have appeared.
    fn spawn(&mut self, t: f64) {
        let mut j = self.spawn_cursor;
        let mut front = true;
        while let Some(n) = self.notes.get(j) {
            if n.path.hit_time - self.spawn_lead > t {
                break;
            }
            let due = n.path.spawn_time() <= t;
            if due && n.state == NoteState::Pending && n.visual.is_none() {
                self.activate(j);
            }
            front &= due;
            if front {
                self.spawn_cursor = j + 1;
            }
            j += 1;
        }
    }

    /// Turn notes that flew past into misses, then place, wobble and ghost the live ones.
    fn update_notes(&mut self, t: f64, dt: f32) {
        let hook = mods::has_note_hook();
        let jelly = mods::jelly_options();
        let to_world = self.base().get_global_transform();
        let mut k = 0;
        while k < self.active.len() {
            let i = self.active[k];
            if self.notes[i].state == NoteState::Pending && self.notes[i].path.is_missed(t) {
                self.notes[i].state = NoteState::Missed;
                if self.notes[i].kind == Kind::Bomb {
                    // Dodged.
                    self.release(i);
                    self.active.swap_remove(k);
                    continue;
                }
                let prev_combo = self.score.combo;
                self.score.miss(self.notes[i].kind.max_points());
                let p = &self.notes[i].path;
                let at = Vector3::new(p.x, p.y, HIT_Z);
                let mut base = self.base().clone().upcast::<Node3D>();
                self.popups.spawn_mark(&mut base, at, Mark::Miss);
                if let Some(s) = self.sounds.as_mut() {
                    s.play_mod_slot("miss", at);
                    if prev_combo >= 10 {
                        s.play_combo_break(at);
                    }
                }
                mods::emit(mods::Event::NoteMiss(self.note_info(i)));
            }
            if self.notes[i].state != NoteState::Pending {
                self.release(i);
                self.active.swap_remove(k);
                continue;
            }
            // A mod may move, turn, scale or hide the note as it flies.
            let adjust = if hook {
                let n = &self.notes[i];
                mods::note_update(&self.note_info(i), n.path.progress(t), to_world * n.path.position(t))
            } else {
                None
            };
            let n = &self.notes[i];
            let mut scale = n.path.appear_scale(t).max(0.001);
            let mut basis = n.visual_basis(t);
            let mut pos = n.path.position(t);
            // The mod's turn (kept apart so an upright model still turns by it).
            let mut turn = Basis::IDENTITY;
            if let Some(a) = adjust {
                pos += a.offset;
                turn = Basis::from_euler(godot::builtin::EulerOrder::YXZ, a.rotation);
                basis = basis * turn;
                scale *= a.scale.max(0.001);
            }
            let xf = Transform3D::new(basis.scaled(Vector3::splat(scale)), pos);
            if let Some(v) = n.visual {
                let vis = &mut self.visuals[v];
                vis.root.set_transform(xf);
                if let Some(a) = adjust {
                    vis.root.set_visible(a.visible);
                }
                if let Some((local, true)) = vis.model_local {
                    // Upright: undo the note's roll for the model (the arrow still turns), but
                    // keep a mod's turn from `note_update`.
                    vis.model.set_transform(Transform3D::new(basis.transposed() * turn, Vector3::ZERO) * local);
                }
                // (Not while flying in: its hard braking would shake the jelly to pieces.)
                if dt > 0.0 && n.kind != Kind::Bomb && n.path.progress(t) > 0.0 {
                    if let Some(j) = jelly {
                        if j.wobble > 0.0 {
                            // The path's acceleration in cube space (the rise braking onto its row).
                            let p = |dt: f64| n.path.position(t + dt);
                            let h = ACCEL_STEP as f32;
                            let accel = (p(ACCEL_STEP) - p(0.0) * 2.0 + p(-ACCEL_STEP)) / (h * h);
                            vis.jelly.step(dt, n.basis().transposed() * accel * j.wobble, &NOTE_JELLY);
                        }
                    }
                }
                vis.upload_jelly();
                if self.options.modifiers.ghost_notes && n.kind != Kind::Bomb {
                    let p = n.path.progress(t);
                    vis.body.set_visible(p < GHOST_BODY_AT);
                    let mark = p < GHOST_MARK_AT && n.kind != Kind::Link;
                    vis.arrow.set_visible(mark && !n.dot);
                    vis.dot.set_visible(mark && n.dot);
                }
            }
            k += 1;
        }
    }

    /// Sweep both blades' motion over [`t0`, `t1`] against every live note and bomb.
    fn detect_cuts(&mut self, t0: f64, t1: f64) {
        let to_field = self.base().get_global_transform().affine_inverse();
        // Per saber: last frame's blade, this frame's, the frame time, and the blade a little
        // further back with its age (for the smoothed swing direction).
        let blades: [Option<(Blade, Blade, f32, Blade, f32)>; 2] = [Hand::Left, Hand::Right].map(|h| {
            let hand = self.hand_node(h)?;
            if !hand.is_visible_in_tree() {
                return None;
            }
            let saber = hand.bind().saber()?;
            let s = saber.bind();
            let (prev, cur) = (*s.history().previous()?, *s.history().latest()?);
            let old = *s.history().sample_before(SWING_SMOOTH_WINDOW)?;
            let dt = (cur.time - prev.time) as f32;
            // Blades in field space.
            (dt > 0.0).then(|| {
                let b = |base, tip| Blade { base: to_field * base, tip: to_field * tip };
                (b(prev.base, prev.tip), b(cur.base, cur.tip), dt, b(old.base, old.tip), (cur.time - old.time) as f32)
            })
        });
        if blades.iter().all(Option::is_none) {
            return;
        }

        let mut cuts = Vec::new();
        for &i in &self.active {
            let n = &self.notes[i];
            if n.state != NoteState::Pending {
                continue;
            }
            let inv = n.basis().transposed();
            let (c0, c1) = (n.path.position(t0), n.path.position(t1));
            let local = |b: Blade, c: Vector3| Blade { base: inv * (b.base - c), tip: inv * (b.tip - c) };
            if n.kind == Kind::Bomb {
                // Any touch, however slow, by either saber.
                for side in [Hand::Left, Hand::Right] {
                    let Some((prev, cur, dt, _, _)) = blades[side as usize] else { continue };
                    if let Some(contact) = cut::sweep(local(prev, c0), local(cur, c1), dt, BOMB_HITBOX) {
                        cuts.push((i, side, contact, None));
                        break;
                    }
                }
                continue;
            }
            let (half, any_direction) = match n.kind {
                Kind::Link => (LINK_HITBOX, true),
                _ if n.dot => (DOT_HITBOX_HALF, true),
                _ => (HITBOX_HALF, false),
            };
            // Try the matching colour first so a two-saber touch counts as the right one.
            let order = match n.hand {
                Hand::Left => [Hand::Left, Hand::Right],
                Hand::Right => [Hand::Right, Hand::Left],
            };
            for side in order {
                let Some((prev, cur, dt, old, old_dt)) = blades[side as usize] else { continue };
                let (lp, lc) = (local(prev, c0), local(cur, c1));
                let right_color = side == n.hand;
                // Good cuts get the generous box; a wrong saber only counts on the cube itself.
                let box_half = if right_color { half } else { BAD_HITBOX_HALF };
                let Some(contact) = cut::sweep(lp, lc, dt, box_half) else { continue };
                // The same blade point's motion over the last few frames (note space: the note
                // only rolls about Z, so its own flight drops out with Z).
                let smooth = if old_dt > dt {
                    let v = inv * ((cur.at(contact.blade_s) - old.at(contact.blade_s)) / old_dt);
                    Vector2::new(v.x, v.y)
                } else {
                    contact.swing
                };
                let Some(verdict) = cut::judge_any(&[contact.swing, smooth], right_color, any_direction) else { continue };
                if !verdict.is_good() && right_color && cut::sweep(lp, lc, dt, BAD_HITBOX_HALF).is_none() {
                    // A wrong-way swing through the outer zone (a wind-up, a recovery): ignore
                    // it, the real swing may still come.
                    continue;
                }
                cuts.push((i, side, contact, Some(verdict)));
                break;
            }
        }
        for (i, side, contact, verdict) in cuts {
            match verdict {
                Some(v) => self.resolve_cut(i, side, contact, v, t1),
                None => self.explode_bomb(i, side, t1),
            }
        }
    }

    /// Judge and score a cut, then play its sound, haptics, halves, sparks and streak.
    fn resolve_cut(&mut self, i: usize, side: Hand, contact: Contact, verdict: Verdict, t: f64) {
        let good = verdict.is_good();
        let n = &mut self.notes[i];
        n.state = if good { NoteState::Good } else { NoteState::Bad };
        let (hand, kind, basis, centre, njs, seed) = (n.hand, n.kind, n.basis(), n.path.position(t), n.path.njs, n.seed);
        let style = mods::note_style(hand as usize);

        let sound = match (good, kind) {
            (false, _) => HitSound::BadCut,
            (true, Kind::Link) => HitSound::Link,
            (true, _) => HitSound::Slash,
        };
        if let Some(s) = self.sounds.as_mut() {
            s.play_for(sound, Some(hand), centre, contact.swing.length());
        }
        {
            let to_world = self.base().get_global_transform();
            let swing_world = (to_world.basis * (basis * Vector3::new(contact.swing.x, contact.swing.y, 0.0))).normalized_or_zero();
            mods::emit(mods::Event::NoteCut(mods::CutInfo {
                note: self.note_info(i),
                good,
                reason: match verdict {
                    Verdict::WrongColor => "wrong_color",
                    _ if good => "good",
                    _ => "wrong_direction",
                },
                at: to_world * centre,
                swing: swing_world,
                speed: contact.swing.length(),
                saber: side,
            }));
        }
        let mut base = self.base().clone().upcast::<Node3D>();
        let prev_mult = self.score.multiplier.value();
        let prev_combo = self.score.combo;
        if !good {
            self.score.bad_cut(kind.max_points());
            let mark = if matches!(verdict, Verdict::WrongColor) { Mark::WrongColor } else { Mark::WrongDirection };
            self.popups.spawn_mark(&mut base, centre, mark);
            if prev_combo >= 10 {
                if let Some(s) = self.sounds.as_mut() {
                    s.play_combo_break(centre);
                }
            }
        } else if kind == Kind::Link {
            let multiplier = self.score.good_cut();
            self.score.finish_link(multiplier);
            if let Some(s) = self.sounds.as_mut() {
                if multiplier > prev_mult {
                    s.play_multiplier_up(multiplier, centre);
                }
                s.play_combo_milestone(self.score.combo, centre);
            }
        } else {
            let multiplier = self.score.good_cut();
            let acc = swing::accuracy_points(contact.plane_offset);
            if let Some(s) = self.sounds.as_mut() {
                if acc >= 13 {
                    s.play_perfect_cut(centre, acc);
                }
                if multiplier > prev_mult {
                    s.play_multiplier_up(multiplier, centre);
                }
                s.play_combo_milestone(self.score.combo, centre);
            }
            let saber = self.hand_node(side).and_then(|h| h.bind().saber());
            self.start_rating(saber, side, basis, centre, contact, multiplier, kind);
        }

        let power = swing_power(contact.swing.length());
        if let Some(mut h) = self.hand_node(side) {
            // A good cut is a short hard knock (contact), not a buzz; harder for a harder swing.
            let (amp, dur) = match (good, kind) {
                (true, Kind::Link) => (0.3 + 0.2 * power as f64, 0.02),
                (true, _) => (0.7 + 0.3 * power as f64, 0.025),
                (false, _) => (1.0, 0.15),
            };
            h.bind_mut().pulse(amp, dur);
            if let Some(mut s) = h.bind().saber() {
                s.bind_mut().flash(if good { 0.7 } else { 1.0 });
            }
        }
        let jelly = mods::jelly_options();
        match style.as_ref() {
            Some(st) => {
                if st.cut == CutMode::Split {
                    let v = &st.variants[st.variant_index(seed)];
                    self.spawn_model_halves(st, v, kind == Kind::Link, basis, centre, njs, contact, good, power);
                }
            }
            None => {
                let mats = {
                    let res = self.res.as_ref().unwrap();
                    let look = res.look(jelly.is_some());
                    (look.body_mat[hand as usize].clone().upcast(), look.cap_mat[hand as usize].clone().upcast())
                };
                self.spawn_halves(mats, jelly, kind == Kind::Link, basis, centre, njs, contact, good, power);
            }
        }

        let swing = (basis * Vector3::new(contact.swing.x, contact.swing.y, 0.0)).normalized_or_zero();
        let normal = (basis * contact.plane_normal).normalized_or_zero();
        // A soft cut gives a puff, a full swing a shower thrown hard along the swing.
        let drops = match (good, kind) {
            (true, Kind::Link) => GOOD_DROPS / 3,
            (true, _) => GOOD_DROPS,
            (false, _) => BAD_DROPS,
        };
        let drops = ((drops as f32) * (0.5 + 1.2 * power)).round().max(2.0) as usize;
        let color = self.colors[hand as usize];
        let speed = (if self.calm_debris { 0.5 } else { 1.0 }) * (0.6 + 0.8 * power);
        let (sparks, flash) = style.as_ref().map_or((true, true), |s| (s.sparks, s.flash));
        if let Some(gel) = self.gel.as_mut().filter(|_| sparks) {
            if jelly.is_some_and(|j| j.splats) {
                gel.burst(centre, swing, normal, color, drops, speed);
            } else {
                // Classic: a fan of sparks in the note's colour sprayed out of the cut along the
                // swing, plus a few slow embers; they bounce along the track and burn out,
                // nothing left on the floor.
                let hot = Color::from_rgb(color.r * 1.2 + 0.25, color.g * 1.2 + 0.25, color.b * 1.2 + 0.25);
                gel.cut_sparks(centre, swing, normal, hot, drops * 3, speed, power);
            }
        }
        // The streak of light along the cut (not for bad cuts: those shouldn't feel rewarding).
        if good && flash {
            let power = if kind == Kind::Link { power * 0.4 } else { power };
            if let Some(f) = self.flash.as_mut() {
                f.cut(centre, swing, color, power);
            }
        }
    }

    /// A blade touched bomb `i`: penalty, sound, haptics and a spark burst.
    fn explode_bomb(&mut self, i: usize, side: Hand, t: f64) {
        let n = &mut self.notes[i];
        n.state = NoteState::Bad;
        let centre = n.path.position(t);
        self.score.bomb();
        let p = self.notes[i].path;
        godot_print!("[NoteField] bomb at {:.2} s ({:.1}, {:.2}) hit by the {side:?} saber, {:.2} s from its beat", p.hit_time, p.x, p.y, t - p.hit_time);
        self.play_sound(HitSound::Bomb, centre, 0.0);
        let at = self.base().get_global_transform() * centre;
        mods::emit(mods::Event::BombHit(self.note_info(i), at));
        let mut base = self.base().clone().upcast::<Node3D>();
        self.popups.spawn(&mut base, centre, "BOMB", BAD_COLOR, true);
        if let Some(mut h) = self.hand_node(side) {
            h.bind_mut().pulse(1.0, 0.25);
            if let Some(mut s) = h.bind().saber() {
                s.bind_mut().flash(1.0);
            }
        }
        if let Some(gel) = self.gel.as_mut() {
            gel.sparks(centre, SPARK_COLOR, BOMB_SPARKS);
        }
        if let Some(f) = self.flash.as_mut() {
            f.bomb(centre);
        }
    }

    // ---- walls and arcs ----

    /// Move the walls; penalise the head inside one (after a grace) and buzz blades in them.
    fn update_walls(&mut self, t: f64, song_dt: f64) {
        let to_field = self.base().get_global_transform().affine_inverse();
        let mut base = self.base().clone().upcast::<Node3D>();
        let head = self.head.as_ref().filter(|h| h.is_inside_tree()).map(|h| to_field * h.get_global_position());
        let blades = [Hand::Left, Hand::Right].map(|h| {
            let hand = self.hand_node(h).filter(|n| n.is_visible_in_tree())?;
            let saber = hand.bind().saber()?;
            let s = saber.bind();
            Some((hand.clone(), to_field * s.blade_base(), to_field * s.blade_tip()))
        });
        let Some(walls) = self.walls.as_mut() else { return };
        walls.update(&mut base, t);
        let inside = t >= self.start_floor && head.is_some_and(|p| walls.head_inside(p, HEAD_RADIUS, t));
        walls.step_alarm(inside, song_dt.max(0.0) as f32);
        self.head_in_wall_now = inside;
        let mut buzz = [false; 2];
        for (k, blade) in blades.iter().enumerate() {
            let due = !(self.wall_buzz[k]..self.wall_buzz[k] + WALL_BUZZ).contains(&t);
            buzz[k] = due && blade.as_ref().is_some_and(|(_, base, tip)| walls.blade_inside(*base, *tip, t));
        }

        self.wall_time = if inside { self.wall_time + song_dt } else { 0.0 };
        let counts = self.wall_time >= WALL_GRACE;
        if counts {
            if !self.head_in_wall {
                let prev_combo = self.score.combo;
                self.score.wall_hit();
                mods::emit(mods::Event::WallHit);
                if let (Some(s), Some(p)) = (self.sounds.as_mut(), head) {
                    s.play_mod_slot("wall", p);
                    if prev_combo >= 10 {
                        s.play_combo_break(p);
                    }
                }
                if let Some(p) = head {
                    self.popups.spawn(&mut base, Vector3::new(p.x, p.y, HIT_Z), "WALL", BAD_COLOR, true);
                }
                for (hand, _, _) in blades.iter().flatten() {
                    hand.clone().bind_mut().pulse(0.6, 0.12);
                }
            }
            self.score.wall(song_dt as f32);
        }
        self.head_in_wall = counts;
        for (k, (blade, buzz)) in blades.into_iter().zip(buzz).enumerate() {
            if let (Some((mut hand, base, tip)), true) = (blade, buzz) {
                hand.bind_mut().pulse(0.2, 0.04);
                if let Some(s) = self.sounds.as_mut() {
                    s.play_wall_graze((base + tip) * 0.5);
                }
                self.wall_buzz[k] = t;
            }
        }
    }

    /// Muffle the music and swell the force-field barrier hum while the head is in a wall:
    /// quick to go under, a bit slower to come up.
    fn update_underwater(&mut self, dt: f32, playing: bool) {
        let target = if playing && self.head_in_wall_now { 1.0 } else { 0.0 };
        let rate = if target > self.underwater { UNDERWATER_IN } else { UNDERWATER_OUT };
        let next = self.underwater + (target - self.underwater) * (rate * dt).min(1.0);
        let next = if (next - target).abs() < 0.003 { target } else { next };
        if next != self.underwater {
            self.underwater = next;
            crate::audio::set_underwater(next);
            if let Some(hum) = self.wall_hum.as_mut() {
                if next > 0.015 {
                    hum.set_volume_db(-11.0 + 20.0 * next.log10());
                    if !hum.is_playing() {
                        hum.play();
                    }
                } else if hum.is_playing() {
                    hum.stop();
                }
            }
        }
    }

    /// Redraw the arcs, and buzz a hand while its blade rides along one of its arcs.
    fn update_arcs(&mut self, t: f64, song_dt: f64) {
        let to_field = self.base().get_global_transform().affine_inverse();
        let eye = self
            .base()
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .map_or(Vector3::new(0.0, 1.7, 0.0), |c| to_field * c.get_global_position());
        let blades = [Hand::Left, Hand::Right].map(|h| {
            let hand = self.hand_node(h).filter(|n| n.is_visible_in_tree())?;
            let saber = hand.bind().saber()?;
            let s = saber.bind();
            Some((hand.clone(), to_field * s.blade_base(), to_field * s.blade_tip()))
        });
        let Some(arcs) = self.arcs.as_mut() else { return };
        let mut ride = [0.0_f32; 2];
        for (k, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            if let Some((_, base, tip)) = blades[k].as_ref() {
                ride[k] = arcs.riding(hand, *base, *tip, t);
            }
        }
        arcs.set_riding(ride, song_dt as f32);
        arcs.update(t, eye);
        for (k, blade) in blades.into_iter().enumerate() {
            let target = if song_dt > 0.0 { ride[k] } else { 0.0 };
            let dt = song_dt as f32;
            let rate = if target > self.arc_hum_level[k] { 18.0 } else { 9.0 };
            self.arc_hum_level[k] += (target - self.arc_hum_level[k]) * (rate * dt).min(1.0);
            if let Some(p) = self.arc_hum[k].as_mut() {
                if self.arc_hum_level[k] > 0.02 {
                    if let Some((_, base, tip)) = blade.as_ref() {
                        p.set_position((*base + *tip) * 0.5);
                    }
                    let lv = self.arc_hum_level[k];
                    p.set_volume_db(-28.0 + 18.0 * lv);
                    p.set_pitch_scale(0.92 + 0.34 * lv);
                    if !p.is_playing() {
                        p.play();
                    }
                } else if p.is_playing() {
                    p.stop();
                }
            }
            let Some((mut hand, _, _)) = blade else { continue };
            let buzz_due = !(self.arc_buzz[k]..self.arc_buzz[k] + ARC_BUZZ).contains(&t);
            if ride[k] > 0.0 && song_dt > 0.0 && buzz_due {
                // A soft, steady hum while on the line, firmer the closer the blade is.
                hand.bind_mut().pulse((0.12 + 0.28 * ride[k]) as f64, ARC_BUZZ * 1.3);
                self.arc_buzz[k] = t;
            }
        }
    }

    /// Stop both arc hums at once.
    fn silence_arc_hum(&mut self) {
        self.arc_hum_level = [0.0; 2];
        for p in self.arc_hum.iter_mut().flatten() {
            if p.is_playing() {
                p.stop();
            }
        }
    }

    /// Two sabers collided in world space: a silent spark burst (bigger on first contact).
    pub fn on_saber_clash(&mut self, world_pos: Vector3, strength: f32, initial: bool) {
        let local = self.base().get_global_transform().affine_inverse() * world_pos;
        if let Some(gel) = self.gel.as_mut() {
            let count = if initial { (8.0 + 10.0 * strength.clamp(0.0, 1.0)) as usize } else { 3 };
            gel.sparks(local, Color::from_rgb(2.0, 1.8, 2.3), count);
        }
    }

    // ---- swing rating ----

    /// Rate the pre-swing and accuracy now, and start following the swing through.
    fn start_rating(
        &mut self,
        saber: Option<Gd<Saber>>,
        side: Hand,
        note_basis: Basis,
        centre: Vector3,
        contact: Contact,
        multiplier: u32,
        kind: Kind,
    ) {
        // A new cut by the same saber ends the previous one's follow-through.
        if let Some(k) = self.pending.iter().position(|p| p.side == side) {
            self.finish_pending(k);
        }
        let acc = swing::accuracy_points(contact.plane_offset);
        let world = self.base().get_global_transform().basis * note_basis;
        let normal = (world * contact.plane_normal).normalized_or_zero();
        let (pre_deg, start) = match saber.as_ref() {
            Some(s) => {
                let s = s.bind();
                let h = s.history();
                let dirs = h.iter().rev().map(|b| ((b.tip - b.base).normalized_or_zero(), b.time));
                (swing::pre_swing_angle(dirs, normal), h.latest().map(|b| ((b.tip - b.base).normalized_or_zero(), b.time)))
            }
            None => (0.0, None),
        };
        let pre = swing::pre_points(pre_deg);
        let mut base = self.base().clone().upcast::<Node3D>();
        let popup = self.popups.spawn(&mut base, centre, &(pre + acc).to_string(), PENDING_COLOR, false);
        let start = start.filter(|_| kind == Kind::Note);
        let Some((dir, time)) = start else {
            // A chain head has no follow-through (or there's no blade history to follow): score
            // what we have.
            self.score.finish_cut(CutScore { pre, post: 0, acc }, multiplier, kind.max_points());
            self.popups.update(popup, &(pre + acc).to_string(), score_color(pre + acc), true);
            return;
        };
        self.pending.push(PendingCut {
            side,
            post: PostSwing::new(normal, dir),
            fed_until: time,
            pre,
            acc,
            multiplier,
            popup,
        });
    }

    /// Feed each follow-through this frame's blade direction; score the finished ones.
    fn update_pending(&mut self) {
        let mut k = 0;
        while k < self.pending.len() {
            let p = &self.pending[k];
            let latest = self
                .hand_node(p.side)
                .filter(|h| h.is_visible_in_tree())
                .and_then(|h| h.bind().saber())
                .and_then(|s| s.bind().history().latest().copied());
            let Some(sample) = latest else {
                self.finish_pending(k);
                continue;
            };
            let p = &mut self.pending[k];
            if sample.time > p.fed_until {
                let dt = sample.time - p.fed_until;
                p.fed_until = sample.time;
                if p.post.feed((sample.tip - sample.base).normalized_or_zero(), dt) {
                    self.finish_pending(k);
                    continue;
                }
                let partial = p.pre + p.acc + swing::post_points(p.post.angle);
                let id = p.popup;
                self.popups.update(id, &partial.to_string(), PENDING_COLOR, false);
            }
            k += 1;
        }
    }

    /// Score pending cut `k` with the follow-through it has so far.
    fn finish_pending(&mut self, k: usize) {
        let p = self.pending.swap_remove(k);
        let cut = CutScore { pre: p.pre, post: swing::post_points(p.post.angle), acc: p.acc };
        self.score.finish_cut(cut, p.multiplier, CutScore::MAX);
        self.popups.update(p.popup, &cut.total().to_string(), score_color(cut.total()), true);
    }

    /// Score every pending cut now (pause, end of song).
    fn finish_all_pending(&mut self) {
        while !self.pending.is_empty() {
            self.finish_pending(self.pending.len() - 1);
        }
    }

    /// Split a rounded cube (or chain link) by the cut plane and throw the two halves.
    /// Zero per-face heap allocations: splits directly into reusable scratch buffers and uploads
    /// each surface in one bulk `PackedVector3Array` copy.
    #[allow(clippy::too_many_arguments)]
    fn spawn_halves(
        &mut self,
        mats: (Gd<Material>, Gd<Material>),
        jelly: Option<mods::JellyOptions>,
        is_link: bool,
        basis: Basis,
        centre: Vector3,
        njs: f32,
        contact: Contact,
        good: bool,
        power: f32,
    ) {
        let (rounded, plane_n, offset) = {
            let res = self.res.as_ref().unwrap();
            let (rounded, hull) = if is_link { (res.link, &res.link_hull) } else { (res.cube, &res.cube_hull) };
            let half = rounded.half;
            let limit = MAX_SLICE_OFFSET * half.x.min(half.y).min(half.z).max(0.1) / CUBE_HALF;
            let offset = contact.plane_offset.clamp(-limit, limit);
            let Some(plane_n) = hull.split(contact.plane_normal, offset, &mut self.split_scratch) else {
                return;
            };
            (rounded, plane_n, offset)
        };
        let half = rounded.half;
        let normal = basis * contact.plane_normal;
        let swing = (basis * Vector3::new(contact.swing.x, contact.swing.y, 0.0)).normalized_or_zero();
        // The blade's way across the cube, in cube space: the jelly gets dragged along it.
        let drag = Vector3::new(contact.swing.x, contact.swing.y, 0.0).normalized_or_zero();
        let tessellate = jelly.is_some();
        let jitter = contact_jitter(&contact);
        let hold = if good { HIT_STOP.0 + (HIT_STOP.1 - HIT_STOP.0) * power } else { 0.0 };

        let cap_centre_orig = self.split_scratch.cap.iter().fold(Vector3::ZERO, |s, &p| s + p)
            / self.split_scratch.cap.len() as f32;

        for is_front in [true, false] {
            let sign = if is_front { 1.0_f32 } else { -1.0_f32 };
            let (pivot, mesh) = {
                let outer = if is_front { &self.split_scratch.front_tris } else { &self.split_scratch.back_tris };
                let cap = &self.split_scratch.cap;
                let mut sum = Vector3::ZERO;
                let mut count = 0usize;
                for t in outer {
                    sum += t[0] + t[1] + t[2];
                    count += 3;
                }
                for &p in cap {
                    sum += p;
                    count += 1;
                }
                let pivot = if count == 0 { Vector3::ZERO } else { sum / count as f32 };
                let cap_n = if is_front { -plane_n } else { plane_n };
                let mesh = build_piece_mesh(
                    outer,
                    cap,
                    is_front,
                    cap_n,
                    pivot,
                    tessellate,
                    &rounded,
                    &mut self.mesh_verts,
                    &mut self.mesh_normals,
                    &mut self.subdiv_scratch,
                );
                (pivot, mesh)
            };
            let cap_centre = cap_centre_orig - pivot;
            let (velocity, spin) = half_launch(swing, normal, sign, njs, power, self.calm_debris);
            // Mostly tumbling over the swing, tipped a little differently each cut.
            let wobble = swing * ((jitter - 0.5) * 0.8 * sign);
            let spin_axis = (normal.cross(swing) + wobble).try_normalized().unwrap_or(Vector3::RIGHT) * sign;
            let (body, cap_mat) = mats.clone();
            let d = self.acquire_debris();
            let d = &mut self.debris[d];
            d.local = Transform3D::IDENTITY;
            d.node.set_material_override(Gd::null_arg());
            d.node.set_instance_shader_parameter("clip_plane", &Vector4::ZERO.to_variant());
            d.node.set_mesh(&mesh);
            d.node.set_surface_override_material(0, &body);
            d.node.set_surface_override_material(1, &cap_mat);
            d.position = centre + basis * pivot;
            d.rotation = basis;
            d.velocity = velocity;
            d.spin_axis = spin_axis;
            d.spin = spin * (0.8 + 0.4 * jitter);
            d.hold = hold;
            let calm = if self.calm_debris { 0.5 } else { 1.0 };
            d.jelly.reset();
            if let Some(j) = jelly.filter(|j| j.wobble > 0.0) {
                // The blade drags the outer parts along and dents the cut face where it left.
                let k = calm * j.wobble;
                d.jelly.kick(drag * (HALF_KICK * k));
                d.jelly.poke(cap_centre + drag * 0.08, HALF_POKE * k);
                d.wobbling = true;
            } else {
                if d.wobbling {
                    d.node.set_instance_shader_parameter("jelly_sway", &Vector3::ZERO.to_variant());
                    d.node.set_instance_shader_parameter("jelly_dent", &Vector4::ZERO.to_variant());
                    d.wobbling = false;
                }
            }
            // The translucent outside traces its view rays through the old cube and the cut
            // plane: `n·p ≥ offset` is the front piece, in this piece's own space.
            let n = plane_n * sign;
            let cut = Vector4::new(n.x, n.y, n.z, n.dot(pivot) - offset * sign);
            d.node.set_instance_shader_parameter("jelly_core", &(-pivot).to_variant());
            d.node.set_instance_shader_parameter("jelly_half", &half.to_variant());
            d.node.set_instance_shader_parameter("jelly_cut", &cut.to_variant());
            d.age = 0.0;
            d.live = true;
            d.node.set_instance_shader_parameter("cut_heat", &1.0f32.to_variant());
            d.node.set_transform(Transform3D::new(d.rotation, d.position));
            d.node.set_visible(true);
        }
    }

    /// A mod model cut in two: the same model twice, each showing only its side of the cut
    /// plane (the shader discards the rest and fills the inside with the cap colour).
    #[allow(clippy::too_many_arguments)]
    fn spawn_model_halves(
        &mut self,
        style: &mods::NoteStyle,
        variant: &mods::NoteVariant,
        is_link: bool,
        basis: Basis,
        centre: Vector3,
        njs: f32,
        contact: Contact,
        good: bool,
        power: f32,
    ) {
        let jitter = contact_jitter(&contact);
        let hold = if good { HIT_STOP.0 + (HIT_STOP.1 - HIT_STOP.0) * power } else { 0.0 };
        let mut local = variant.local;
        if is_link {
            local = Transform3D::new(Basis::from_scale(Vector3::splat(0.5)), Vector3::ZERO) * local;
        }
        if style.upright {
            local = Transform3D::new(basis.transposed(), Vector3::ZERO) * local;
        }
        // The cut plane n·p = offset (note space) in the model's own space.
        let n_mesh = local.basis.transposed() * contact.plane_normal;
        let d_mesh = contact.plane_offset - local.origin.dot(contact.plane_normal);
        let normal = basis * contact.plane_normal;
        let swing = (basis * Vector3::new(contact.swing.x, contact.swing.y, 0.0)).normalized_or_zero();
        for sign in [1.0_f32, -1.0] {
            // Keep n·p ≥ offset for the front piece: discard the other side.
            let clip = Vector4::new(-n_mesh.x * sign, -n_mesh.y * sign, -n_mesh.z * sign, -d_mesh * sign);
            let calm = self.calm_debris;
            let k = self.acquire_debris();
            let d = &mut self.debris[k];
            d.node.set_mesh(&variant.model.mesh);
            d.node.set_material_override(&variant.model.material);
            d.node.set_instance_shader_parameter("clip_plane", &clip.to_variant());
            d.local = local;
            d.position = centre + normal * (0.02 * sign);
            d.rotation = basis;
            let (velocity, spin) = half_launch(swing, normal, sign, njs, power, calm);
            d.velocity = velocity;
            let wobble = swing * ((jitter - 0.5) * 0.8 * sign);
            d.spin_axis = (normal.cross(swing) + wobble).try_normalized().unwrap_or(Vector3::RIGHT) * sign;
            d.spin = spin * (0.8 + 0.4 * jitter);
            d.hold = hold;
            d.jelly.reset();
            d.wobbling = false;
            d.age = 0.0;
            d.live = true;
            d.node.set_transform(Transform3D::new(d.rotation, d.position) * d.local);
            d.node.set_visible(true);
        }
    }

    /// Fly, spin, cool and shrink the live cut halves; retire the expired ones.
    fn update_debris(&mut self, dt: f32) {
        for d in self.debris.iter_mut().filter(|d| d.live) {
            d.age += dt;
            if d.age >= DEBRIS_LIFETIME {
                d.live = false;
                d.node.set_visible(false);
                continue;
            }
            // Hit-stop: hang still (the jelly still quivers), then fly.
            let held = d.hold > 0.0;
            d.hold -= dt;
            if !held {
                d.velocity.y -= DEBRIS_GRAVITY * dt;
                d.position += d.velocity * dt;
            }
            // The cut face starts white-hot and cools to the note's colour.
            // Upload until one frame past 4 time constants, ending on an exact 0.
            let cool_end = CUT_HEAT_TIME * 4.0;
            if d.age - dt < cool_end {
                let heat = if d.age < cool_end { (-d.age / CUT_HEAT_TIME).exp() } else { 0.0 };
                d.node.set_instance_shader_parameter("cut_heat", &heat.to_variant());
            }
            if dt > 0.0 && !held {
                d.rotation = (Basis::from_axis_angle(d.spin_axis, d.spin * dt) * d.rotation).orthonormalized();
            }
            // In free fall the jelly feels no push of its own: skip shader uploads once settled.
            if d.wobbling {
                d.jelly.step(dt, Vector3::ZERO, &HALF_JELLY);
                let settled = d.jelly.is_settled();
                let (sway, dent) = if settled { (Vector3::ZERO, Vector4::ZERO) } else { (d.jelly.sway(), d.jelly.dent()) };
                d.node.set_instance_shader_parameter("jelly_sway", &sway.to_variant());
                d.node.set_instance_shader_parameter("jelly_dent", &dent.to_variant());
                d.wobbling = !settled;
            }
            let left = DEBRIS_LIFETIME - d.age;
            let scale = (left / DEBRIS_SHRINK).min(1.0).max(0.001);
            let basis = d.rotation * Basis::from_scale(Vector3::splat(scale));
            d.node.set_transform(Transform3D::new(basis, d.position) * d.local);
        }
    }

    /// Play a hit sound at `at` (field space), if sounds are set up.
    fn play_sound(&mut self, sound: HitSound, at: Vector3, swing: f32) {
        if let Some(s) = self.sounds.as_mut() {
            s.play(sound, at, swing);
        }
    }

    // ---- pools ----

    /// Create a hidden note visual (all meshes) under the field and return its pool index.
    fn new_visual(&mut self) -> usize {
        let res = self.res.as_ref().unwrap();
        let mut root = Node3D::new_alloc();
        root.set_visible(false);

        let mut body = MeshInstance3D::new_alloc();
        body.set_mesh(&res.box_mesh);
        body.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&body);

        // Arrow chevron on the face toward the player, pointing along local +Y.
        let mut arrow = MeshInstance3D::new_alloc();
        arrow.set_mesh(&res.classic.arrow_mesh);
        arrow.set_material_override(&res.classic.mark_mat);
        arrow.set_position(ARROW_AT);
        arrow.set_instance_shader_parameter("jelly_origin", &ARROW_AT.to_variant());
        arrow.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&arrow);

        let mut dot = MeshInstance3D::new_alloc();
        dot.set_mesh(&res.classic.dot_mesh);
        dot.set_material_override(&res.classic.mark_mat);
        dot.set_position(DOT_AT);
        dot.set_instance_shader_parameter("jelly_origin", &DOT_AT.to_variant());
        dot.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&dot);

        let mut bomb = MeshInstance3D::new_alloc();
        bomb.set_mesh(&res.bomb_mesh);
        bomb.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&bomb);

        let mut model = MeshInstance3D::new_alloc();
        model.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        model.set_visible(false);
        root.add_child(&model);

        self.base_mut().add_child(&root);
        self.visuals.push(NoteVisual { root, body, arrow, dot, bomb, model, model_local: None, jelly: JellyBody::default(), wobbling: true });
        self.visuals.len() - 1
    }

    /// Give note `i` a pooled visual set up for its kind, look and any mod model.
    fn activate(&mut self, i: usize) {
        let v = match self.free_visuals.pop() {
            Some(v) => v,
            None => self.new_visual(),
        };
        let (side, dot, kind, seed) = (self.notes[i].hand as usize, self.notes[i].dot, self.notes[i].kind, self.notes[i].seed);
        let jelly = mods::jelly_options();
        let res = self.res.as_ref().unwrap();
        let look = res.look(jelly.is_some());
        let mat = look.body_mat[side].clone();
        let (arrow_mesh, dot_mesh, mark_mat) = (look.arrow_mesh.clone(), look.dot_mesh.clone(), look.mark_mat.clone());
        let mesh = if kind == Kind::Link { res.link_mesh.clone() } else { res.box_mesh.clone() };
        let vis = &mut self.visuals[v];
        vis.arrow.set_mesh(&arrow_mesh);
        vis.dot.set_mesh(&dot_mesh);
        vis.arrow.set_material_override(&mark_mat);
        vis.dot.set_material_override(&mark_mat);
        let bomb = kind == Kind::Bomb;
        vis.body.set_visible(!bomb);
        vis.bomb.set_visible(bomb);
        if !bomb {
            vis.body.set_mesh(&mesh);
            vis.body.set_material_override(&mat);
            let half = if kind == Kind::Link { LINK_HALF } else { Vector3::splat(CUBE_HALF) };
            vis.body.set_instance_shader_parameter("jelly_half", &half.to_variant());
            // Which mark illuminates the recessed front metallic face: 1 arrow, 2 cube dot, 3 link dot.
            let mark: f32 = if !dot { 1.0 } else if kind == Kind::Link { 3.0 } else { 2.0 };
            vis.body.set_instance_shader_parameter("note_mark", &mark.to_variant());
        }
        vis.arrow.set_visible(!bomb && !dot);
        vis.dot.set_visible(!bomb && dot);
        vis.arrow.set_position(ARROW_AT);
        vis.dot.set_position(DOT_AT);
        vis.dot.set_scale(Vector3::splat(if kind == Kind::Link { 0.55 } else { 1.0 }));
        // A mod's model instead of the cube (or bomb).
        let slot = if bomb { mods::BOMB_SLOT } else { side };
        match mods::note_style(slot) {
            Some(style) => {
                let variant = &style.variants[style.variant_index(seed)];
                let local = if kind == Kind::Link { Transform3D::new(Basis::from_scale(Vector3::splat(0.5)), Vector3::ZERO) * variant.local } else { variant.local };
                vis.body.set_visible(false);
                vis.bomb.set_visible(false);
                vis.model.set_mesh(&variant.model.mesh);
                vis.model.set_material_override(&variant.model.material);
                vis.model.set_transform(local);
                vis.model.set_visible(true);
                vis.model_local = Some((local, style.upright));
                let front = model_front(&variant.model, &local) + 0.005;
                vis.arrow.set_position(Vector3::new(0.0, 0.0, front));
                vis.dot.set_position(Vector3::new(0.0, 0.0, front));
                vis.dot.set_scale(Vector3::ONE);
                vis.arrow.set_visible(style.arrow && !bomb && !dot && kind != Kind::Link);
                vis.dot.set_visible(style.arrow && !bomb && dot && kind != Kind::Link);
            }
            None => {
                vis.model.set_visible(false);
                vis.model_local = None;
            }
        }
        vis.root.set_scale(Vector3::splat(0.001));
        vis.root.set_visible(true);
        vis.jelly.reset();
        if !bomb {
            if let Some(j) = jelly.filter(|j| j.wobble > 0.0) {
                vis.jelly.kick(Vector3::new(0.0, SPAWN_KICK * j.wobble, 0.0));
            }
        }
        vis.upload_jelly();
        self.notes[i].visual = Some(v);
        self.active.push(i);
        mods::emit(mods::Event::NoteSpawn(self.note_info(i)));
    }

    /// What mods are told about note `i`.
    fn note_info(&self, i: usize) -> NoteInfo {
        let n = &self.notes[i];
        NoteInfo {
            id: i,
            hand: n.hand,
            kind: match n.kind {
                Kind::Note => "note",
                Kind::ChainHead => "chain_head",
                Kind::Link => "link",
                Kind::Bomb => "bomb",
            },
            time: n.path.hit_time,
            x: n.path.x,
            y: n.path.y,
            direction: (!n.dot && n.kind != Kind::Bomb).then(|| roll_to_direction(n.roll)),
            variant: mods::note_variant(if n.kind == Kind::Bomb { mods::BOMB_SLOT } else { n.hand as usize }, n.seed),
        }
    }

    /// Hide note `i`'s visual and return it to the pool.
    fn release(&mut self, i: usize) {
        if let Some(v) = self.notes[i].visual.take() {
            self.visuals[v].root.set_visible(false);
            self.free_visuals.push(v);
        }
    }

    /// Release every live note and clear the walls and arcs.
    fn clear_active(&mut self) {
        for k in 0..self.active.len() {
            let i = self.active[k];
            self.release(i);
        }
        self.active.clear();
        if let Some(w) = self.walls.as_mut() {
            w.clear();
        }
        if let Some(a) = self.arcs.as_mut() {
            a.clear();
        }
    }

    /// A free debris slot: an idle one, a new one, or the oldest when the pool is full.
    fn acquire_debris(&mut self) -> usize {
        if let Some(i) = self.debris.iter().position(|d| !d.live) {
            return i;
        }
        if self.debris.len() >= DEBRIS_POOL_MAX {
            // Recycle the oldest piece.
            let (i, _) = self.debris.iter().enumerate().max_by(|a, b| a.1.age.total_cmp(&b.1.age)).unwrap();
            return i;
        }
        let mut node = MeshInstance3D::new_alloc();
        node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        node.set_visible(false);
        self.base_mut().add_child(&node);
        self.debris.push(Debris {
            node,
            position: Vector3::ZERO,
            rotation: Basis::IDENTITY,
            velocity: Vector3::ZERO,
            spin_axis: Vector3::RIGHT,
            spin: 0.0,
            jelly: JellyBody::default(),
            wobbling: false,
            age: 0.0,
            hold: 0.0,
            live: false,
            local: Transform3D::IDENTITY,
        });
        self.debris.len() - 1
    }

    /// Populate `parent` with tiny sub-pixel meshes covering every gameplay shader and vertex
    /// attribute layout so Vulkan compiles all pipelines during startup instead of hitching on
    /// the first note, cut, wall, arc or gel particle.
    pub fn populate_warmup(&self, parent: &mut Gd<Node3D>) {
        use godot::classes::multi_mesh::TransformFormat;
        use godot::classes::{BoxMesh, Mesh, MultiMesh, MultiMeshInstance3D, PlaneMesh, SphereMesh};

        let add = |parent: &mut Gd<Node3D>, mesh: &Gd<Mesh>, mat: Option<&Gd<Material>>| {
            let mut n = MeshInstance3D::new_alloc();
            n.set_mesh(mesh);
            if let Some(m) = mat {
                n.set_material_override(m);
            }
            n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            parent.add_child(&n);
        };

        if let Some(f) = self.flash.as_ref() {
            f.warmup(parent);
        }
        {
            let hud_bar_mat: Gd<Material> = crate::mesh_build::shader_material("hud_bar.gdshader").upcast();
            let quad = godot::classes::QuadMesh::new_gd().upcast::<Mesh>();
            add(parent, &quad, Some(&hud_bar_mat));
        }
        if let Some(res) = self.res.as_ref() {
            // Non-indexed VERTEX+NORMAL triangle mesh matching cut-half debris layout.
            let mut arrays = VarArray::new();
            arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
            let tri_v = [Vector3::ZERO, Vector3::new(0.01, 0.0, 0.0), Vector3::new(0.0, 0.01, 0.0)];
            let tri_n = [Vector3::BACK; 3];
            arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(tri_v.as_slice()).to_variant());
            arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(tri_n.as_slice()).to_variant());
            let mut non_idx = ArrayMesh::new_gd();
            non_idx.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
            let non_idx = non_idx.upcast::<Mesh>();
            let box_m = res.box_mesh.clone().upcast::<Mesh>();

            for look in [&res.classic, &res.jelly] {
                let body: Gd<Material> = look.body_mat[0].clone().upcast();
                let cap: Gd<Material> = look.cap_mat[0].clone().upcast();
                let mark: Gd<Material> = look.mark_mat.clone().upcast();
                // Whole note (indexed) and cut half (non-indexed) pipelines.
                add(parent, &box_m, Some(&body));
                add(parent, &non_idx, Some(&body));
                add(parent, &non_idx, Some(&cap));
                add(parent, &look.arrow_mesh.clone().upcast(), Some(&mark));
            }
            add(parent, &res.bomb_mesh.clone().upcast(), None);
        }

        if let Some(walls) = self.walls.as_ref() {
            let mut box_m = BoxMesh::new_gd();
            box_m.set_size(Vector3::ONE);
            let mat: Gd<Material> = walls.material().upcast();
            add(parent, &box_m.upcast(), Some(&mat));
        }

        if let Some(arcs) = self.arcs.as_ref() {
            let mut arrays = VarArray::new();
            arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
            let vs = [Vector3::ZERO, Vector3::new(0.01, 0.0, 0.0), Vector3::new(0.0, 0.01, 0.0)];
            let cs = [Color::WHITE; 3];
            let uvs = [Vector2::ZERO; 3];
            let idx = [0i32, 1, 2];
            arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(vs.as_slice()).to_variant());
            arrays.set(ArrayType::COLOR.ord() as usize, &PackedColorArray::from(cs.as_slice()).to_variant());
            arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(uvs.as_slice()).to_variant());
            arrays.set(ArrayType::TEX_UV2.ord() as usize, &PackedVector2Array::from(uvs.as_slice()).to_variant());
            arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(idx.as_slice()).to_variant());
            let mut arc_mesh = ArrayMesh::new_gd();
            arc_mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
            let mat: Gd<Material> = arcs.material().upcast();
            add(parent, &arc_mesh.upcast(), Some(&mat));
        }

        if let Some(gel) = self.gel.as_ref() {
            let (drop_m, spark_m, splat_m) = gel.materials();
            let mut sphere = SphereMesh::new_gd();
            sphere.set_radial_segments(8);
            sphere.set_rings(4);
            let sphere = sphere.upcast::<Mesh>();
            let quad = PlaneMesh::new_gd().upcast::<Mesh>();
            for (mesh, mat, custom) in [(&sphere, drop_m, false), (&sphere, spark_m, false), (&quad, splat_m, true)] {
                let mut mm = MultiMesh::new_gd();
                mm.set_transform_format(TransformFormat::TRANSFORM_3D);
                mm.set_use_colors(true);
                mm.set_use_custom_data(custom);
                mm.set_mesh(mesh);
                mm.set_instance_count(1);
                mm.set_instance_transform(0, Transform3D::IDENTITY);
                mm.set_instance_color(0, Color::WHITE);
                if custom {
                    mm.set_instance_custom_data(0, Color::from_rgba(0.5, 1.0, 0.0, 0.0));
                }
                let mut n = MultiMeshInstance3D::new_alloc();
                n.set_multimesh(&mm);
                n.set_material_override(&mat);
                n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
                parent.add_child(&n);
            }
        }
    }

    // ---- HUD ----

    /// Create the score HUD around the energy bar.
    fn build_hud(&mut self) {
        // Everything sits round the energy bar: under the track, below the bottom row of notes,
        // tilted up to face the player's eyes so it's always in view while looking at the notes.
        let mut anchor = Node3D::new_alloc();
        anchor.set_name("Hud");
        let pitch = -(1.7_f32 - ENERGY_BAR_AT.y).atan2(-ENERGY_BAR_AT.z);
        anchor.set_transform(Transform3D::new(Basis::from_axis_angle(Vector3::RIGHT, pitch), ENERGY_BAR_AT));
        self.base_mut().add_child(&anchor);
        self.hud = Some(ScoreHud::new(&mut anchor));
    }

    /// Push the score to the HUD.
    fn update_hud(&mut self) {
        let judged = self.judged();
        if let Some(hud) = self.hud.as_mut() {
            hud.update(&self.score, judged);
        }
    }

    /// Print the run's stats to the log.
    fn log_summary(&self, why: &str) {
        let s = &self.score;
        let avg = s.average();
        godot_print!(
            "[NoteField] {why}: score {} ({:.2}%, {}) | {} good, {} bad, {} missed of {} notes | {} bombs, {} walls hit | max combo {} | avg cut {} = {} + {} + {}{}{}",
            s.score,
            s.fraction() * 100.0,
            s.rank().label(),
            s.good,
            s.bad,
            s.missed,
            self.scorable,
            s.bombs_hit,
            s.walls_hit,
            s.max_combo,
            avg.total(),
            avg.pre,
            avg.post,
            avg.acc,
            if s.failed { " | FAILED" } else { "" },
            if self.practice { " | practice" } else { "" },
        );
    }
}

/// How far in front of the note's centre (+Z, toward the player) a mod model reaches.
fn model_front(model: &mods::Model, local: &Transform3D) -> f32 {
    let a = model.aabb;
    (0..8)
        .map(|i| {
            // Corner `i` of the AABB: bits 0, 1, 2 pick the far side in x, y, z.
            let x = if i & 1 != 0 { a.size.x } else { 0.0 };
            let y = if i & 2 != 0 { a.size.y } else { 0.0 };
            let z = if i & 4 != 0 { a.size.z } else { 0.0 };
            (*local * (a.position + Vector3::new(x, y, z))).z
        })
        .fold(f32::MIN, f32::max)
        .max(0.0)
}

/// A classic block's outside (`note_body.gdshader`).
fn paint_body(m: &mut Gd<ShaderMaterial>, c: Color) {
    m.set_shader_parameter("color", &c.to_variant());
}

/// A Jell-O cube's outside (`jelly_body.gdshader`): dimmed albedo, full-colour glow.
fn paint_jelly_body(m: &mut Gd<ShaderMaterial>, c: Color) {
    m.set_shader_parameter("albedo", &(c * 0.75).to_variant());
    m.set_shader_parameter("emission", &c.to_variant());
}

/// The inside of a cut (`note_cap.gdshader`, or the jelly interior in `jelly_cap.gdshader`).
fn paint_cap(m: &mut Gd<ShaderMaterial>, c: Color) {
    m.set_shader_parameter("color", &c.to_variant());
}

/// The arrow and dot: crisp white with analytical edge anti-aliasing (`jelly_mark.gdshader`),
/// drawn right after the block surface (`render_priority = 1`).
fn mark_material(gain: f32) -> Gd<ShaderMaterial> {
    let mut m = shader_material(MARK_SHADER);
    m.set_shader_parameter("fill_gain", &gain.to_variant());
    m.set_render_priority(1);
    m
}

/// A shader material for `path`; logs and returns a blank one if the shader fails to load.
fn shader_material(path: &str) -> Gd<ShaderMaterial> {
    let mut m = ShaderMaterial::new_gd();
    match try_load::<Shader>(path) {
        Ok(shader) => m.set_shader(&shader),
        Err(e) => godot_error!("[NoteField] {path}: {e}"),
    }
    m
}

/// Build the cube, link and bomb meshes and both looks' materials in `colors`.
fn build_resources(colors: [Color; 2]) -> Resources {
    let cube = RoundedBox::new(Vector3::splat(CUBE_HALF), BEVEL_RADIUS, BEVEL_STEPS).with_power(SQUIRCLE_POWER);
    let link = RoundedBox::new(LINK_HALF, BEVEL_RADIUS, 2).with_power(SQUIRCLE_POWER);
    // The marks hug the domed front face, just off it (ARROW_AT / DOT_AT are the face's middle).
    let lift = |p: Vector2| cube.front_height(p.x, p.y) - CUBE_HALF;

    let arrow = |width: f32, base: f32, tip: f32| {
        [Vector2::new(-width * 0.5, base), Vector2::new(width * 0.5, base), Vector2::new(0.0, tip)]
    };
    let disc = |radius: f32| -> Vec<Vector2> {
        (0..24)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 24.0;
                Vector2::new(a.cos(), a.sin()) * radius
            })
            .collect()
    };
    let mats = |shader: &str, paint: fn(&mut Gd<ShaderMaterial>, Color)| {
        colors.map(|c| {
            let mut m = shader_material(shader);
            paint(&mut m, c);
            m
        })
    };
    let classic_arrow = rounded_triangle(arrow(ARROW_WIDTH, ARROW_BASE_Y, ARROW_TIP_Y), ARROW_ROUND);
    let mut classic = Look {
        arrow_mesh: mark_mesh(&classic_arrow.1, 0.0, &lift),
        dot_mesh: mark_mesh(&disc(DOT_RADIUS), 0.0, &lift),
        // White-hot: the body adds the coloured glow around it.
        mark_mat: mark_material(CLASSIC_MARK_GAIN),
        body_mat: mats(BODY_SHADER, paint_body),
        cap_mat: mats(CAP_SHADER, paint_cap),
    };
    // The body draws the mark's glow, so it needs the mark's shape.
    for m in classic.body_mat.iter_mut() {
        let [a, b, c] = classic_arrow.0;
        m.set_shader_parameter("arrow_a", &a.to_variant());
        m.set_shader_parameter("arrow_b", &b.to_variant());
        m.set_shader_parameter("arrow_c", &c.to_variant());
        m.set_shader_parameter("arrow_round", &ARROW_ROUND.to_variant());
        m.set_shader_parameter("dot_radius", &DOT_RADIUS.to_variant());
    }
    // Jello mode wears the very same arrow and dot as the classic blocks.
    let jelly = Look {
        arrow_mesh: classic.arrow_mesh.clone(),
        dot_mesh: classic.dot_mesh.clone(),
        mark_mat: mark_material(JELLY_MARK_GAIN),
        body_mat: mats(JELLY_BODY_SHADER, paint_jelly_body),
        cap_mat: mats(JELLY_CAP_SHADER, paint_cap),
    };

    // Bombs: dark brushed gunmetal with a pulsing crimson danger rim (`bomb.gdshader`) and
    // hot crimson-white glowing spike tips so hazards pop unmistakably against the dark hall.
    let bomb_mat = crate::mesh_build::shader_material("bomb.gdshader");
    let mut tip_mat = StandardMaterial3D::new_gd();
    tip_mat.set_shading_mode(godot::classes::base_material_3d::ShadingMode::UNSHADED);
    tip_mat.set_albedo(Color::from_rgb(1.9, 0.65, 0.72));
    let mut bomb_mesh = bomb_model().to_mesh();
    bomb_mesh.surface_set_material(0, &bomb_mat);
    bomb_mesh.surface_set_material(1, &tip_mat);

    // Cut-half slicer hull uses 2 bevel steps and 3 face steps (588 tris vs 1200) matching the
    // whole cube's domed face profile while keeping analytical smooth normals from the full
    // squircle — indistinguishable on tumbling halves and ~30× faster to slice.
    let cube_slicer = RoundedBox::new(Vector3::splat(CUBE_HALF), BEVEL_RADIUS, 2).with_power(SQUIRCLE_POWER);
    let link_slicer = RoundedBox::new(LINK_HALF, BEVEL_RADIUS, 2).with_power(SQUIRCLE_POWER);
    Resources {
        box_mesh: grid_mesh(&cube, CUBE_SUBDIVISIONS),
        link_mesh: grid_mesh(&link, CUBE_SUBDIVISIONS),
        cube_hull: cube_slicer.tri_hull(3),
        link_hull: link_slicer.tri_hull(2),
        cube,
        link,
        bomb_mesh,
        classic,
        jelly,
    }
}

/// Indexed triangles with smooth normals.
#[derive(Default)]
struct Surface {
    vertices: Vec<Vector3>,
    normals: Vec<Vector3>,
    indices: Vec<i32>,
}

impl Surface {
    /// Add a vertex and return its index.
    fn vertex(&mut self, p: Vector3, n: Vector3) -> i32 {
        self.vertices.push(p);
        self.normals.push(n);
        self.vertices.len() as i32 - 1
    }

    /// A triangle facing along `out` (wound the way Godot draws front faces).
    fn tri(&mut self, a: i32, b: i32, c: i32, out: Vector3) {
        let [pa, pb, pc] = [a, b, c].map(|i| self.vertices[i as usize]);
        if (pb - pa).cross(pc - pa).dot(out) > 0.0 {
            self.indices.extend([a, c, b]);
        } else {
            self.indices.extend([a, b, c]);
        }
    }

    /// The surface as Godot mesh arrays.
    fn arrays(&self) -> VarArray {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(self.vertices.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(self.normals.as_slice()).to_variant());
        arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(self.indices.as_slice()).to_variant());
        arrays
    }
}

/// The bomb's two surfaces: the body (core and spikes) and the spike tips.
struct BombModel {
    body: Surface,
    tips: Surface,
}

impl BombModel {
    /// Both surfaces as one two-surface mesh.
    fn to_mesh(&self) -> Gd<ArrayMesh> {
        let mut mesh = ArrayMesh::new_gd();
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &self.body.arrays());
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &self.tips.arrays());
        mesh
    }
}

/// The 14 spike directions: the 6 axes and the 8 cube diagonals.
fn bomb_spike_dirs() -> Vec<Vector3> {
    let mut dirs = vec![Vector3::RIGHT, Vector3::LEFT, Vector3::UP, Vector3::DOWN, Vector3::BACK, Vector3::FORWARD];
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                dirs.push(Vector3::new(x, y, z).normalized());
            }
        }
    }
    dirs
}

/// The sea-mine bomb: a UV-sphere core with capped conical spikes.
fn bomb_model() -> BombModel {
    const SEGMENTS: usize = 24;
    const RINGS: usize = 14;
    const SIDES: usize = 10;
    let mut body = Surface::default();
    let mut tips = Surface::default();

    // The core: a UV sphere.
    let mut grid = vec![vec![0; SEGMENTS + 1]; RINGS + 1];
    for (r, row) in grid.iter_mut().enumerate() {
        let lat = std::f32::consts::PI * r as f32 / RINGS as f32;
        for (s, v) in row.iter_mut().enumerate() {
            let lon = std::f32::consts::TAU * s as f32 / SEGMENTS as f32;
            let n = Vector3::new(lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin());
            *v = body.vertex(n * BOMB_CORE_RADIUS, n);
        }
    }
    for r in 0..RINGS {
        for s in 0..SEGMENTS {
            let (a, b, c, d) = (grid[r][s], grid[r][s + 1], grid[r + 1][s], grid[r + 1][s + 1]);
            let out = body.normals[a as usize] + body.normals[d as usize];
            if r > 0 {
                body.tri(a, b, d, out);
            }
            if r + 1 < RINGS {
                body.tri(a, d, c, out);
            }
        }
    }

    // The spikes: truncated cones from inside the core out to the tips, capped with a disc.
    let start = BOMB_CORE_RADIUS * 0.85;
    let slope = (BOMB_SPIKE_BASE - BOMB_SPIKE_TIP) / (BOMB_RADIUS - start);
    for dir in bomb_spike_dirs() {
        let side = if dir.x.abs() < 0.9 { Vector3::RIGHT } else { Vector3::UP };
        let u = dir.cross(side).normalized();
        let v = dir.cross(u);
        let ring = |k: usize| {
            let a = std::f32::consts::TAU * k as f32 / SIDES as f32;
            u * a.cos() + v * a.sin()
        };
        let mut base = Vec::with_capacity(SIDES + 1);
        let mut top = Vec::with_capacity(SIDES + 1);
        for k in 0..=SIDES {
            let radial = ring(k);
            let n = (radial + dir * slope).normalized();
            base.push(body.vertex(dir * start + radial * BOMB_SPIKE_BASE, n));
            top.push(body.vertex(dir * BOMB_RADIUS + radial * BOMB_SPIKE_TIP, n));
        }
        for k in 0..SIDES {
            let out = ring(k) + ring(k + 1);
            body.tri(base[k], base[k + 1], top[k + 1], out);
            body.tri(base[k], top[k + 1], top[k], out);
        }
        let centre = tips.vertex(dir * BOMB_RADIUS, dir);
        let rim: Vec<i32> = (0..=SIDES).map(|k| tips.vertex(dir * BOMB_RADIUS + ring(k) * BOMB_SPIKE_TIP, dir)).collect();
        for k in 0..SIDES {
            tips.tri(centre, rim[k], rim[k + 1], dir);
        }
    }
    BombModel { body, tips }
}

/// The triangle `tri` (counter-clockwise) with its corners rounded off to radius `r`: the
/// triangle shrunk by `r` (whose outline at distance `r` this is; the body shader draws the glow
/// from it) and the outline itself, counter-clockwise.
fn rounded_triangle(tri: [Vector2; 3], r: f32) -> ([Vector2; 3], Vec<Vector2>) {
    const STEPS: usize = 6;
    let edge_normal = |i: usize| {
        let d = (tri[(i + 1) % 3] - tri[i]).normalized();
        Vector2::new(d.y, -d.x)
    };
    let mut inner = tri;
    let mut outline = Vec::with_capacity(3 * (STEPS + 1));
    for i in 0..3 {
        let (a, b) = (edge_normal((i + 2) % 3), edge_normal(i));
        let bisector = (a + b).normalized();
        inner[i] = tri[i] - bisector * (r / bisector.dot(b));
        // The arc around the shrunk corner, from the incoming edge's normal to the outgoing one's.
        let (from, sweep) = (a.y.atan2(a.x), a.cross(b).atan2(a.dot(b)));
        for k in 0..=STEPS {
            let t = from + sweep * k as f32 / STEPS as f32;
            outline.push(inner[i] + Vector2::new(t.cos(), t.sin()) * r);
        }
    }
    (inner, outline)
}

/// A mark facing +Z (the arrow or the dot): the convex outline `points` (counter-clockwise),
/// filled white, inside a dark rim `outline` wide (none at 0). Placed relative to the mark's own
/// origin, so the jelly shader can put it on the cube with a plain offset; `lift` gives each
/// point's height, so the mark hugs the domed face under it.
fn mark_mesh(points: &[Vector2], outline: f32, lift: &dyn Fn(Vector2) -> f32) -> Gd<ArrayMesh> {
    // Grow the outline evenly by moving each edge out and meeting the neighbours. Always build at
    // least a thin AA feather skirt (`MARK_AA_SKIRT`) so `jelly_mark.gdshader` can smoothly
    // anti-alias the perimeter in screen space via `UV.x` (inward signed distance in metres).
    let n = points.len();
    let edge_normals: Vec<Vector2> = (0..n)
        .map(|i| {
            let d = (points[(i + 1) % n] - points[i]).normalized_or_zero();
            Vector2::new(d.y, -d.x)
        })
        .collect();
    let skirt = if outline > 0.0 { outline } else { MARK_AA_SKIRT };
    let outer: Vec<Vector2> = (0..n)
        .map(|i| {
            let (a, b) = (edge_normals[(i + n - 1) % n], edge_normals[i]);
            let bisector = (a + b).normalized_or_zero();
            // Mitred, but sharp corners don't grow spikes more than twice the skirt's width.
            points[i] + bisector * (skirt / bisector.dot(b).max(0.5))
        })
        .collect();
    // Exact inward signed distance (m) from the convex perimeter (> 0 inside, 0 on edge, < 0 on skirt).
    let inward_dist = |p: Vector2| -> f32 {
        let mut max_out = f32::NEG_INFINITY;
        for i in 0..n {
            if edge_normals[i].length_squared() < 1e-6 {
                continue;
            }
            let d = (p - points[i]).dot(edge_normals[i]);
            if d > max_out {
                max_out = d;
            }
        }
        if max_out.is_finite() { -max_out } else { 0.0 }
    };
    let mut verts = PackedVector3Array::new();
    let mut colors = PackedColorArray::new();
    let mut uvs = PackedVector2Array::new();
    let mut small = Vec::new();
    let mut push = |tri: [Vector2; 3], c: Color| {
        // Cut into small pieces so they can follow the face's curve.
        let tri = tri.map(|p| Vector3::new(p.x, p.y, 0.0));
        small.clear();
        tessellate::subdivide(tri, tessellate::divisions(tri, 0.02, 8), &mut small);
        for t in &small {
            // Godot's front faces are clockwise as seen from +Z: reverse the counter-clockwise order.
            for p in [t[0], t[2], t[1]] {
                let p2 = Vector2::new(p.x, p.y);
                verts.push(Vector3::new(p.x, p.y, lift(p2)));
                colors.push(c);
                uvs.push(Vector2::new(inward_dist(p2), 0.0));
            }
        }
    };
    let centre = points.iter().fold(Vector2::ZERO, |s, &p| s + p) / n as f32;
    for i in 0..n {
        push([centre, points[i], points[(i + 1) % n]], MARK_FILL);
    }
    let collar_color = if outline > 0.0 { MARK_RIM } else { MARK_FILL };
    for i in 0..n {
        let j = (i + 1) % n;
        push([points[i], outer[i], outer[j]], collar_color);
        push([points[i], outer[j], points[j]], collar_color);
    }
    let normals = PackedVector3Array::from(vec![Vector3::BACK; verts.len()].as_slice());
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &uvs.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &colors.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// A whole rounded cube with smooth normals; `middle`: grid steps across each flat part.
fn grid_mesh(shape: &RoundedBox, middle: usize) -> Gd<ArrayMesh> {
    let m = shape.mesh(middle);
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(m.vertices.as_slice()).to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(m.normals.as_slice()).to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &PackedInt32Array::from(m.indices.as_slice()).to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

/// Build a cut-half `ArrayMesh` directly from split outer triangles (CCW) and cap polygon (CCW
/// around `+plane_n`), writing into reusable scratch buffers and uploading in one bulk copy.
/// Surface 0: outside faces (smooth analytical normals); surface 1: cut cap (flat normal).
#[allow(clippy::too_many_arguments)]
fn build_piece_mesh(
    outer_tris: &[[Vector3; 3]],
    cap: &[Vector3],
    is_front: bool,
    cap_normal: Vector3,
    pivot: Vector3,
    tessellate: bool,
    rounded: &RoundedBox,
    verts: &mut Vec<Vector3>,
    normals: &mut Vec<Vector3>,
    subdiv: &mut Vec<[Vector3; 3]>,
) -> Gd<ArrayMesh> {
    let mut mesh = ArrayMesh::new_gd();

    // Surface 0: outer shell (convert CCW [a, b, c] to Godot clockwise front-face [a, c, b]).
    verts.clear();
    normals.clear();
    for &[a, b, c] in outer_tris {
        let tri = [a - pivot, c - pivot, b - pivot];
        if tessellate {
            let parts = tessellate::divisions(tri, HALF_MAX_EDGE, HALF_MAX_DIVISIONS);
            if parts > 1 {
                subdiv.clear();
                tessellate::subdivide(tri, parts, subdiv);
                for st in subdiv.iter() {
                    for &p in st {
                        verts.push(p);
                        normals.push(rounded.normal_at(p + pivot));
                    }
                }
                continue;
            }
        }
        for p in tri {
            verts.push(p);
            normals.push(rounded.normal_at(p + pivot));
        }
    }
    if !verts.is_empty() {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(verts.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(normals.as_slice()).to_variant());
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    }

    // Surface 1: flat cut cap.
    verts.clear();
    normals.clear();
    if cap.len() >= 3 {
        let p0 = cap[0] - pivot;
        for i in 1..cap.len() - 1 {
            let p1 = cap[i] - pivot;
            let p2 = cap[i + 1] - pivot;
            // `cap` is CCW around +plane_n (outward for back piece). Godot front faces are CW:
            // back piece uses [p0, p2, p1], front piece (reversed) uses [p0, p1, p2].
            let tri = if is_front { [p0, p1, p2] } else { [p0, p2, p1] };
            if tessellate {
                let parts = tessellate::divisions(tri, HALF_MAX_EDGE, HALF_MAX_DIVISIONS);
                if parts > 1 {
                    subdiv.clear();
                    tessellate::subdivide(tri, parts, subdiv);
                    for st in subdiv.iter() {
                        verts.extend_from_slice(st);
                        normals.extend_from_slice(&[cap_normal; 3]);
                    }
                    continue;
                }
            }
            verts.extend_from_slice(&tri);
            normals.extend_from_slice(&[cap_normal; 3]);
        }
    }
    if !verts.is_empty() {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(verts.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(normals.as_slice()).to_variant());
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle is wound to face outward (away from the bomb's centre).
    #[test]
    fn bomb_faces_point_out() {
        let m = bomb_model();
        for s in [&m.body, &m.tips] {
            assert!(!s.indices.is_empty());
            for t in s.indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| s.vertices[i as usize]);
                // Godot's front faces are clockwise: the edge cross product points inward.
                let facing = -(b - a).cross(c - a);
                assert!(facing.dot((a + b + c) / 3.0) > 0.0, "inward triangle at {a:?}");
            }
            assert!(s.vertices.iter().all(|p| p.length() <= BOMB_RADIUS + 0.02));
        }
    }
}

