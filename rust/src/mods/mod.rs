//! Mods: Lua scripts that change how the game looks, sounds and plays.
//!
//! A mod is a folder with a `mod.json` (its id, name, version, author, description) and a
//! `main.lua`, the entry point, plus whatever it brings along (sounds, textures, glTF models,
//! more Lua). Mods live in `user://mods/` (installed from the *Browse* list ([`catalog`]), from a
//! typed GitHub repo, or by hand); a build can also ship some in `res://mods/`. See
//! `docs/modding.md` for the Lua API.
//!
//! How it fits together:
//! - [`host::ModHost`] (a node in the main scene) finds the mods, remembers which are on
//!   (`user://mods.json`), runs each enabled one in its own sandboxed Lua state
//!   ([`runtime`]), installs from GitHub, fetches the [`catalog`], and every frame hands the
//!   mods the game's events.
//! - The game never waits on Lua and Lua never touches the game's Rust nodes directly. Mods
//!   write *overrides* into the shared [`State`] here (note models, saber models, sounds,
//!   colours, hidden scenery), which the game reads where it needs them, and the game pushes
//!   [`Event`]s, which the host dispatches after the note field's frame. The only synchronous
//!   calls into Lua are the chart hook (when a song starts) and the per-note update hook, and
//!   the API functions they may call only touch this state and the mods' own nodes, so nothing
//!   is ever borrowed twice.
//! - Several mods at once: the enabled list is a priority order, and each override belongs to a
//!   [`features::Feature`] (notes, sabers, world, …). An exclusive feature goes to the highest
//!   mod that adds it and has it switched on; the rest of the mods' calls for it are ignored.
//! - Mods can add full-screen shader passes to the end of the rendering pipeline ([`render`]).
//! - Turning a mod on or off reloads every mod from scratch: the state is reset, the mods'
//!   nodes are freed, and [`State::generation`] goes up so the sabers, notes and scenery
//!   rebuild themselves.

pub mod catalog;
pub mod host;
pub mod install;
pub mod manifest;
mod api;
pub mod features;
mod fx;
mod model;
pub mod render;
mod runtime;
pub mod settings;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use godot::classes::{AudioStream, DirectionalLight3D, Environment, Node3D};
use godot::prelude::*;

use crate::maps::model::{Beatmap, Hand, LightEffect};

pub use model::Model;
pub use runtime::{note_update, transform_chart};

/// The Lua API version this game speaks (`api` in `mod.json`).
pub const API_VERSION: u32 = 1;

/// Note look slots: [left, right, bomb].
pub const NOTE_SLOTS: usize = 3;
pub const BOMB_SLOT: usize = 2;

/// What happens to a note with a mod's model when it's cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutMode {
    /// Two halves of the model fly apart along the cut (the inside shows in the cap colour).
    Split,
    /// The model just disappears (use particles for the effect).
    Vanish,
}

/// A burst of little models flying out from a point (food drops, feathers, confetti).
#[derive(Clone)]
pub struct Burst {
    pub models: Vec<Model>,
    pub count: u32,
    /// Launch speed (m/s), and how much of it is random.
    pub speed: f32,
    pub spread: f32,
    /// Extra upward launch speed (m/s).
    pub up: f32,
    pub gravity: f32,
    pub lifetime: f32,
    /// Scale of each piece.
    pub size: f32,
    /// Spin speed (rad/s).
    pub spin: f32,
    /// How much speed survives a bounce off the floor (0 = stick).
    pub bounce: f32,
    /// The floor's height (m, world).
    pub floor: f32,
}

impl Default for Burst {
    /// A small, short-lived burst with earth gravity.
    fn default() -> Self {
        Self { models: Vec::new(), count: 8, speed: 2.0, spread: 0.6, up: 1.5, gravity: 9.8, lifetime: 1.5, size: 1.0, spin: 6.0, bounce: 0.35, floor: 0.0 }
    }
}

/// Native translucent wobbly Jell-O note look, toggled by mods (`notes.set_jelly`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JellyOptions {
    /// Scales the soft-body spring kicks, inertia and wobble amplitude (1.0 = default).
    pub wobble: f32,
    /// True: cuts burst translucent gel droplets that splat on the track; false: sparks.
    pub splats: bool,
}

impl Default for JellyOptions {
    /// Default wobble, gel splats on.
    fn default() -> Self {
        Self { wobble: 1.0, splats: true }
    }
}

/// One of the models a kind of note can wear (`notes.set_model` with a list).
#[derive(Clone)]
pub struct NoteVariant {
    pub model: Model,
    /// Model space → note space (the fit to the note size, the mod's rotation and offset).
    pub local: Transform3D,
    /// How often it's picked, relative to the others.
    pub weight: f32,
    /// Its own cut particles (else the style's).
    pub particles: Option<Burst>,
}

/// A mod's look for one kind of note.
#[derive(Clone)]
pub struct NoteStyle {
    /// At least one. Each note wears one, picked by [`pick_variant`] from its seed.
    pub variants: Vec<NoteVariant>,
    /// Stays upright instead of turning with the arrow.
    pub upright: bool,
    /// Show the arrow (or dot) on the front.
    pub arrow: bool,
    pub cut: CutMode,
    /// The built-in cut effects.
    pub sparks: bool,
    pub flash: bool,
    pub particles: Option<Burst>,
}

impl NoteStyle {
    /// The variant a note with this seed wears (index into `variants`).
    pub fn variant_index(&self, seed: u32) -> usize {
        pick_variant(seed, self.variants.iter().map(|v| v.weight))
    }

    /// The cut particles for variant `k`: its own, else the style's.
    pub fn particles_for(&self, k: usize) -> Option<&Burst> {
        self.variants.get(k).and_then(|v| v.particles.as_ref()).or(self.particles.as_ref())
    }
}

/// Pick an index from `weights` with a stable hash of `seed`, so a note wears the same model
/// on every play of the chart. Non-positive weights are never picked (unless all are).
pub fn pick_variant(seed: u32, weights: impl Iterator<Item = f32> + Clone) -> usize {
    let total: f32 = weights.clone().map(|w| w.max(0.0)).sum();
    if total <= 0.0 {
        return 0;
    }
    // Integer avalanche hash (lowbias32), then the top 24 bits as 0..1.
    let mut h = seed.wrapping_add(0x9e37_79b9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    let mut x = (h >> 8) as f32 / (1u32 << 24) as f32 * total;
    let mut last = 0;
    for (k, w) in weights.enumerate() {
        let w = w.max(0.0);
        if w <= 0.0 {
            continue;
        }
        last = k;
        if x < w {
            return k;
        }
        x -= w;
    }
    last
}

/// A mod's model for one saber.
#[derive(Clone)]
pub struct SaberLook {
    pub model: Model,
    /// Model space → saber space (grip at the origin, the blade along −Z).
    pub local: Transform3D,
    pub trail: bool,
    /// The light the blade throws on things (0 = none, 1 = a light saber's).
    pub light: f32,
}

/// What happened in the game this frame (the host turns these into Lua events).
#[derive(Debug, Clone)]
pub enum Event {
    /// A song started (or restarted) from the top.
    SongStart,
    NoteSpawn(NoteInfo),
    NoteCut(CutInfo),
    NoteMiss(NoteInfo),
    BombHit(NoteInfo, Vector3),
    WallHit,
}

/// A note, as mods see it.
#[derive(Debug, Clone, Copy)]
pub struct NoteInfo {
    /// Index in the chart (stable for the song).
    pub id: usize,
    pub hand: Hand,
    /// "note", "chain_head", "link" or "bomb".
    pub kind: &'static str,
    /// When it reaches the player (song seconds).
    pub time: f64,
    /// Its spot on the grid (m, x right, y up, field space).
    pub x: f32,
    pub y: f32,
    /// Swing direction on its face, or `None` for dots.
    pub direction: Option<(f32, f32)>,
    /// Which of the mod's note models it wears (index into [`NoteStyle::variants`]), if a mod
    /// gave this kind of note a model.
    pub variant: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct CutInfo {
    pub note: NoteInfo,
    pub good: bool,
    /// "good", "wrong_color" or "wrong_direction".
    pub reason: &'static str,
    /// Where (world).
    pub at: Vector3,
    /// The swing's direction (world, unit) and speed (m/s).
    pub swing: Vector3,
    pub speed: f32,
    pub saber: Hand,
}

/// What a note-update hook asks for this frame.
#[derive(Debug, Clone, Copy)]
pub struct NoteAdjust {
    pub offset: Vector3,
    /// Euler angles (radians).
    pub rotation: Vector3,
    pub scale: f32,
    pub visible: bool,
}

impl Default for NoteAdjust {
    /// No change: zero offset/rotation, unit scale, visible.
    fn default() -> Self {
        Self { offset: Vector3::ZERO, rotation: Vector3::ZERO, scale: 1.0, visible: true }
    }
}

/// Things mods ask the note field to do (applied at the start of its next frame).
#[derive(Debug, Clone, Copy)]
pub enum ScoreCommand {
    AddScore(i64),
    AddEnergy(f32),
}

/// The game as mods read it, refreshed by the host every frame.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub phase: &'static str,
    pub time: f64,
    pub beat: f64,
    pub bpm: f64,
    pub song: Option<SongInfo>,
    pub score: u64,
    pub combo: u32,
    pub multiplier: u32,
    pub energy: f32,
    pub good: u32,
    pub bad: u32,
    pub missed: u32,
    pub accuracy: f64,
    /// The light show's groups now: back, ring, left, right, centre.
    pub lights: [Color; crate::maps::model::LightGroup::COUNT],
    /// The music's lows, mids and highs (0..~1).
    pub bands: [f32; 3],
    pub head: Vector3,
    /// [left, right] blade base and tip (world).
    pub blades: [(Vector3, Vector3); 2],
    /// [left, right] trigger, grip, primary (A/X), secondary (B/Y).
    pub buttons: [[bool; 4]; 2],
    pub frame_dt: f64,
    /// The colours in use ([left, right]).
    pub colors: [Color; 2],
}

#[derive(Debug, Clone, Default)]
pub struct SongInfo {
    pub title: String,
    pub artist: String,
    pub mapper: String,
    pub difficulty: String,
    pub characteristic: String,
    pub bpm: f64,
    pub duration: f64,
}

/// The built-in scenery a mod can hide, by name → node path under the main scene.
pub const HIDEABLE: [(&str, &str); 4] = [("arena", "Arena"), ("track", "Lane"), ("hall", "Arena/Hall"), ("floor", "Arena/Floor")];

/// When a mod's scene object shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    Song,
    Menu,
}

/// Everything mods have changed, plus the traffic between them and the game.
#[derive(Default)]
pub struct State {
    /// Goes up whenever the mods reload: anything built from overrides rebuilds.
    pub generation: u64,
    /// Goes up when a mod changes the colours (they can change mid-song, cheaply).
    pub colors_generation: u64,
    pub colors: Option<[Color; 2]>,
    pub notes: [Option<NoteStyle>; NOTE_SLOTS],
    pub jelly: Option<JellyOptions>,
    pub sabers: [Option<SaberLook>; 2],
    /// Sound slot ("cut_left", "bomb", …) → takes (one is picked at random).
    pub sounds: HashMap<String, Vec<Gd<AudioStream>>>,
    pub hidden: HashSet<String>,
    /// A mod set the environment: the arena leaves the ambient light alone.
    pub env_override: bool,
    pub events: Vec<Event>,
    pub score_commands: Vec<ScoreCommand>,
    /// (hand index, strength, seconds)
    pub pulses: Vec<(usize, f32, f32)>,
    pub snap: Snapshot,
    /// Where mods' objects live (a child of the main scene, at the world origin).
    pub scene_root: Option<Gd<Node3D>>,
    /// Each mod's branch of `scene_root` (shown only for the mod that has the world).
    pub mod_roots: HashMap<String, Gd<Node3D>>,
    /// Objects that only show in songs or only in the menus.
    pub phased: Vec<(Gd<Node3D>, When)>,
    pub environment: Option<Gd<Environment>>,
    pub key_light: Option<Gd<DirectionalLight3D>>,
    pub sky: Option<Gd<Node3D>>,
    /// The playing chart's lighting events (song seconds, sorted), for `on("light")`.
    pub light_events: Vec<TimedLight>,
    /// They were made from the notes because the map has no lighting of its own.
    pub lights_generated: bool,
    /// The next event to send, and the song time they were sent up to.
    pub light_cursor: usize,
    pub light_sent_to: f64,
}

/// A lighting event at a song time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedLight {
    pub time: f64,
    pub beat: f64,
    pub effect: LightEffect,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Run `f` on the shared state. Keep it short and never call Lua inside.
pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

// ---- what the game asks ----

/// Reload counter; rebuild anything made from overrides when it changes.
pub fn generation() -> u64 {
    with(|s| s.generation)
}

/// Colour-change counter; re-tint when it changes.
pub fn colors_generation() -> u64 {
    with(|s| s.colors_generation)
}

/// The note/saber colours a mod set, if any.
pub fn mod_colors() -> Option<[Color; 2]> {
    with(|s| s.colors)
}

/// The note/saber colours: a mod's, or the settings'.
pub fn hand_colors(settings: &crate::game::settings::Settings) -> [Color; 2] {
    if let Some(colors) = with(|s| s.colors) {
        return colors;
    }
    settings.hand_colors().map(|[r, g, b]| Color::from_rgb(r, g, b))
}

/// The mod's look for a note slot ([`NOTE_SLOTS`]), if any.
pub fn note_style(slot: usize) -> Option<NoteStyle> {
    with(|s| s.notes.get(slot).cloned().flatten())
}

/// Jell-O note options, if a mod turned them on.
pub fn jelly_options() -> Option<JellyOptions> {
    with(|s| s.jelly)
}

/// The mod's model for the left or right saber, if any.
pub fn saber_look(left: bool) -> Option<SaberLook> {
    let idx = if left { 0 } else { 1 };
    with(|s| s.sabers[idx].clone())
}

/// A take for a sound slot, if a mod replaced it (`pick` chooses among several).
pub fn sound(slot: &str, pick: f32) -> Option<Gd<AudioStream>> {
    sound_pick(slot, pick, None).map(|(s, _)| s)
}

/// Like [`sound`], also returning the chosen index and avoiding `avoid` when multiple takes exist.
pub fn sound_pick(slot: &str, pick: f32, avoid: Option<usize>) -> Option<(Gd<AudioStream>, usize)> {
    with(|s| {
        let takes = s.sounds.get(slot)?;
        if takes.is_empty() {
            return None;
        }
        // `pick` is 0..1; clamp so pick == 1.0 still lands on the last take.
        let mut idx = ((pick * takes.len() as f32) as usize).min(takes.len() - 1);
        if takes.len() > 1 && avoid == Some(idx) {
            idx = (idx + 1) % takes.len();
        }
        Some((takes[idx].clone(), idx))
    })
}

/// Whether a mod hid this built-in scenery ([`HIDEABLE`] name).
pub fn is_hidden(name: &str) -> bool {
    with(|s| s.hidden.contains(name))
}

/// Whether a mod set its own environment.
pub fn env_overridden() -> bool {
    with(|s| s.env_override)
}

/// Queue a game event for the mods.
pub fn emit(e: Event) {
    with(|s| s.events.push(e));
}

/// Drain the score/energy changes mods asked for.
pub fn take_score_commands() -> Vec<ScoreCommand> {
    with(|s| std::mem::take(&mut s.score_commands))
}

/// The arena's light colours this frame (for `game.lights()`).
pub fn set_lights(lights: [Color; crate::maps::model::LightGroup::COUNT]) {
    with(|s| s.snap.lights = lights);
}

/// The mod's look for a note slot, if any, and the variant a note with `seed` wears.
pub fn note_variant(slot: usize, seed: u32) -> Option<usize> {
    with(|s| s.notes.get(slot).and_then(|n| n.as_ref()).map(|st| st.variant_index(seed)))
}

/// The chart about to play: keep its lighting events (the map's own, or ones made from its
/// notes, as the arena shows them) for `on("light")`.
pub fn set_light_events(map: &Beatmap) {
    let (events, generated) = crate::game::lightshow::events_for_map(map);
    let timed = events.iter().map(|e| TimedLight { time: map.timing.beat_to_seconds(e.beat), beat: e.beat, effect: e.effect }).collect();
    with(|s| {
        s.light_events = timed;
        s.lights_generated = generated;
        s.light_cursor = 0;
        s.light_sent_to = f64::NEG_INFINITY;
    });
}

/// The lighting events to send now that the song is at `time`: everything since the last call.
/// A seek (backwards, or more than [`LIGHT_SKIP`] ahead) moves on without sending what was skipped.
pub fn take_light_events(time: f64) -> Vec<TimedLight> {
    with(|s| {
        let jumped = time < s.light_sent_to || time - s.light_sent_to > LIGHT_SKIP;
        let end = s.light_events.partition_point(|e| e.time <= time);
        let start = if jumped { end } else { s.light_cursor.min(end) };
        s.light_cursor = end;
        // The first call of a song counts as a jump, so only arm it (lead-in times are negative).
        s.light_sent_to = time;
        s.light_events[start..end].to_vec()
    })
}

/// How far ahead the song may move between frames before it counts as a seek (s).
pub const LIGHT_SKIP: f64 = 0.5;

/// Whether any mod watches every note every frame (the note field skips the call otherwise).
pub fn has_note_hook() -> bool {
    runtime::has_note_hook()
}

/// Whether any mod rewrites charts.
pub fn has_chart_hook() -> bool {
    runtime::has_chart_hook()
}

/// Run the chart hooks over `map` (when a song starts), or leave it alone.
pub fn chart_for_play(map: &Beatmap, bpm: f64) -> Option<Beatmap> {
    if has_chart_hook() { transform_chart(map, bpm) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn variants_are_stable_and_follow_weights() {
        let w = [1.0f32, 3.0];
        let mut counts = [0usize; 2];
        for seed in 0..4000u32 {
            let k = pick_variant(seed, w.iter().copied());
            assert_eq!(k, pick_variant(seed, w.iter().copied()), "same seed, same pick");
            counts[k] += 1;
        }
        // About 1 : 3.
        assert!((800..1200).contains(&counts[0]), "{counts:?}");
        // Zero weights are never picked; a single model is always 0.
        let w = [0.0f32, 1.0, 0.0];
        assert!((0..500u32).all(|seed| pick_variant(seed, w.iter().copied()) == 1));
        assert!((0..50u32).all(|seed| pick_variant(seed, [2.0f32].into_iter()) == 0));
    }

    #[test]
    fn light_events_are_sent_once_and_seeks_skip() {
        use crate::maps::model::LightEffect;
        let at = |t: f64| TimedLight { time: t, beat: t * 2.0, effect: LightEffect::RingSpin };
        with(|s| {
            s.light_events = vec![at(0.0), at(0.1), at(0.2), at(5.0), at(5.1)];
            s.light_cursor = 0;
            s.light_sent_to = f64::NEG_INFINITY;
        });
        let times = |v: Vec<TimedLight>| v.iter().map(|e| e.time).collect::<Vec<_>>();
        assert!(take_light_events(-1.0).is_empty(), "the first call only arms it");
        assert_eq!(times(take_light_events(-0.9)), Vec::<f64>::new());
        // A long frame from the lead-in: still in reach, everything due goes.
        assert_eq!(times(take_light_events(-0.5)), Vec::<f64>::new());
        assert_eq!(times(take_light_events(-0.1)), Vec::<f64>::new());
        assert_eq!(times(take_light_events(0.15)), vec![0.0, 0.1]);
        assert_eq!(times(take_light_events(0.25)), vec![0.2]);
        assert!(take_light_events(0.3).is_empty());
        // Seek ahead past 5.0: skipped, then normal again.
        assert!(take_light_events(5.05).is_empty());
        assert_eq!(times(take_light_events(5.2)), vec![5.1]);
        // Restart from the top: nothing replays at once, then it plays again.
        assert!(take_light_events(-0.2).is_empty());
        assert_eq!(times(take_light_events(0.05)), vec![0.0]);
    }

    #[test]
    fn sway_weights_go_by_height_within_a_part() {
        let mut b = model::Builder::new();
        // A rooted part, then a swaying blade 0..2 m high.
        b.quad([Vector3::new(0.0, 1.0, 0.0), Vector3::new(1.0, 1.0, 0.0), Vector3::new(1.0, 0.0, 0.0), Vector3::ZERO], [0.0, 0.0, 1.0, 1.0], Color::WHITE);
        assert!(!b.has_sway());
        let start = b.vertex_count();
        b.quad([Vector3::new(0.0, 2.0, 0.0), Vector3::new(1.0, 2.0, 0.0), Vector3::new(1.0, 0.0, 0.0), Vector3::ZERO], [0.0, 0.0, 1.0, 1.0], Color::WHITE);
        b.sway_by_height(start, 0.5);
        assert!(b.has_sway());
        let w = b.sway_weights();
        assert!(w[..start].iter().all(|&x| x == 0.0), "the first part stays rooted");
        // Quad vertices: tl, tr, br | tl, br, bl → top at 0.5, bottom at 0.
        assert_eq!(&w[start..], &[0.5, 0.5, 0.0, 0.5, 0.0, 0.0]);
        let mut copy = model::Builder::new();
        copy.append(&b, Transform3D::IDENTITY, Color::WHITE);
        assert!(copy.has_sway(), "appending keeps the weights");
    }

    /// Loads the Jell-O Mode mod (a checkout of `Rolandjg/fossaber-jello-mode`) against a mock
    /// API and fires its callbacks:
    /// `JELLO_MOD_DIR=/path/to/fossaber-jello-mode cargo test jello_mode -- --ignored`
    #[test]
    #[ignore]
    fn jello_mode_manifest_and_lua_validate() {
        let dir = std::env::var("JELLO_MOD_DIR").expect("set JELLO_MOD_DIR to a checkout of the Jell-O Mode mod");
        let root = Path::new(&dir);
        let text = std::fs::read_to_string(root.join("mod.json")).expect("jello_mode mod.json");
        let m = manifest::parse(&text).expect("valid jello_mode manifest");
        assert_eq!(m.id, "jello_mode");
        assert!(m.api <= API_VERSION);

        let lua = mlua::Lua::new();
        for rel in ["main.lua", "lib/util.lua", "lib/models.lua", "lib/sfx.lua"] {
            let src = std::fs::read_to_string(root.join(rel)).expect(rel);
            lua.load(&src).set_name(rel).into_function().unwrap_or_else(|e| panic!("{rel}: {e}"));
        }

        // Execute the entire Jell-O Mode mod (`main.lua`, `lib/models.lua`, `lib/sfx.lua`,
        // `lib/util.lua`) against a full mock runtime and exercise its event/setting callbacks.
        let pkg: mlua::Table = lua.globals().get("package").unwrap();
        let preload: mlua::Table = pkg.get("preload").unwrap();
        for (mod_name, rel) in [("lib.util", "lib/util.lua"), ("lib.models", "lib/models.lua"), ("lib.sfx", "lib/sfx.lua")] {
            let src = std::fs::read_to_string(root.join(rel)).unwrap();
            let f = lua.load(&src).set_name(rel).into_function().unwrap();
            preload.set(mod_name, f).unwrap();
        }
        let harness = r#"
            local state = { settings = {}, handlers = {}, jelly = nil, bursts = 0, sounds_set = {} }
            log = function() end
            settings = {
              header = function() end,
              text = function() end,
              choice = function(o) state.settings[o.id] = o.default or o.options[1]; return state.settings[o.id] end,
              slider = function(o) state.settings[o.id] = o.default or o.min; return state.settings[o.id] end,
              toggle = function(o) state.settings[o.id] = o.default or false; return state.settings[o.id] end,
              get = function(id) return state.settings[id] end,
              set = function(id, v) state.settings[id] = v; return v end,
            }
            colors = {
              set = function() end,
              reset = function() end,
              get = function() return { left = { r = 1, g = 0.15, b = 0.25 }, right = { r = 0.15, g = 0.45, b = 1 } } end,
            }
            models = {
              builder = function()
                local n = 0
                return {
                  box = function(self, opts) assert(opts.size or opts.from); n = n + 12 end,
                  build = function(self) assert(n > 0); return { tris = n } end,
                }
              end,
              box = function(opts) assert(opts.size); return { tris = 12 } end,
            }
            notes = {
              set_jelly = function(on, opts) state.jelly = { on = on, opts = opts } end,
              set_model = function(target, m) assert(target and m) end,
              reset = function() end,
            }
            sabers = {
              set_model = function(hand, m) assert(hand and m) end,
              reset = function() end,
            }
            local function make_obj()
              return {
                set_visible = function() end,
                set_scale = function() end,
                set_rotation = function() end,
                set_position = function() end,
              }
            end
            scene = {
              group = function() return make_obj() end,
              spawn = function(m) assert(m); return make_obj() end,
            }
            fx = { burst = function(o) assert(o.at and (o.model or o.models)); state.bursts = state.bursts + 1 end }
            game = {
              bands = function() return { low = 0.6, mid = 0.4, high = 0.3 } end,
              score = function() return { combo = 25, score = 10000 } end,
            }
            on = function(ev, fn)
              state.handlers[ev] = state.handlers[ev] or {}
              table.insert(state.handlers[ev], fn)
            end
            return state
        "#;
        let state: mlua::Table = lua.load(harness).eval().expect("mock harness");
        let sounds = lua.create_table().unwrap();
        sounds
            .set(
                "generate",
                lua.create_function(|_, opts: mlua::Table| {
                    let dur: f64 = opts.get("duration")?;
                    let rate: f64 = opts.get("rate")?;
                    let f: mlua::Function = opts.get("sample")?;
                    let n = (dur * rate) as usize;
                    let mut peak = 0.0_f64;
                    for i in 0..n {
                        let v: f64 = f.call((i as f64 / rate, i))?;
                        assert!(v.is_finite(), "non-finite sample at {i}");
                        peak = peak.max(v.abs());
                    }
                    assert!(peak > 0.1 && peak <= 1.0, "bad peak {peak}");
                    Ok(n)
                })
                .unwrap(),
            )
            .unwrap();
        let state_clone = state.clone();
        sounds
            .set(
                "set",
                lua.create_function(move |_, (slot, v): (String, mlua::Value)| {
                    let t: mlua::Table = state_clone.get("sounds_set")?;
                    t.set(slot, !v.is_nil())?;
                    Ok(())
                })
                .unwrap(),
            )
            .unwrap();
        sounds.set("play", lua.create_function(|_, _: mlua::MultiValue| Ok(())).unwrap()).unwrap();
        lua.globals().set("sounds", sounds).unwrap();

        let main_src = std::fs::read_to_string(root.join("main.lua")).unwrap();
        lua.load(&main_src).set_name("main.lua").exec().expect("jello_mode main.lua failed");

        // Verify `notes.set_jelly` was enabled and every sound slot was populated.
        let jelly: mlua::Table = state.get("jelly").expect("set_jelly called");
        assert!(jelly.get::<bool>("on").unwrap());
        let sset: mlua::Table = state.get("sounds_set").unwrap();
        for slot in ["cut", "link", "bad_cut", "miss", "bomb"] {
            assert!(sset.get::<bool>(slot).unwrap_or(false), "missing sound slot {slot}");
        }

        // Exercise callbacks: song_start, beat, update, good cut (combo 25 milestone), bomb_hit, setting changes.
        let exercise = r#"
            local state = ...
            local function fire(ev, ...)
              for _, fn in ipairs(state.handlers[ev] or {}) do fn(...) end
            end
            fire("song_start", { title = "Test", bpm = 128 })
            fire("beat", 1)
            fire("beat", 2)
            fire("update", 0.016)
            fire("note_cut", {
              good = true, kind = "note", color = "left", saber = "left", speed = 8.5,
              position = { x = -0.3, y = 1.2, z = -0.6 }, direction = { x = 0, y = -1, z = 0 },
            })
            fire("bomb_hit", { position = { x = 0.3, y = 1.1, z = -0.6 } })
            for _, sab in ipairs({ "Gummy Blades", "Default", "Dessert Spoons" }) do
              fire("setting", "sabers", sab)
            end
            fire("setting", "wobble", 160)
            fire("setting", "splats", false)
            fire("setting", "bomb", false)
            fire("setting", "arena", false)
            fire("setting", "sfx", false)
            assert(state.bursts >= 4, "expected note + milestone + bomb bursts, got " .. tostring(state.bursts))
        "#;
        lua.load(exercise).call::<()>(state).expect("jello_mode callbacks failed");
    }
}
