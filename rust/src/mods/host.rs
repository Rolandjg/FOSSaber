//! [`ModHost`]: the node that runs the mods.
//!
//! - **Finding mods**: every folder in `user://mods/` (installed) and `res://mods/` (shipped
//!   with a build, if any) with a `mod.json` and a `main.lua`. An installed mod with the same id
//!   as a shipped one replaces it.
//! - **Which are on**: `user://mods.json` (`{"enabled": ["id", …], "order": "priority", "off":
//!   {"id": ["sabers", …]}, "known": {…}}`). `enabled` is the priority order, top first; `off`
//!   is the features the player switched off per mod, `known` what each mod used last time (see
//!   [`super::features`]). Files from before priorities (no `order`) listed the winner last and
//!   are read reversed. Everything starts off.
//! - **(Re)loading**: any change reloads all mods from scratch (see the module docs in
//!   [`super`]): overrides cleared, the mods' scene emptied, the environment put back, then each
//!   enabled mod's `main.lua` runs again, lowest priority first so the top mod's overrides land
//!   last. If that load showed a mod using a feature nobody knew it had and that changes who
//!   owns it, everything loads once more so the right mod has it from the start.
//! - **Every frame** (after the note field): refresh the snapshot mods read (`game.*`), turn
//!   phase changes into `pause` / `resume` / `song_end` / `menu`, send `beat`s, `update`, and the
//!   note field's events, then apply haptics the mods asked for and move their particles.
//! - **Installing**: `owner/repo` → GitHub zip → `user://mods/<id>/` (plus a note of where it
//!   came from) → on.
//! - **Catalog**: the index of installable mods ([`super::catalog`]), fetched when the Browse
//!   screen opens and cached in `user://mod_index.json` for when the game is offline.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use godot::classes::{
    DirAccess, DirectionalLight3D, Environment, INode3D, Node3D, ProjectSettings, RenderingServer, WorldEnvironment, XrCamera3D,
    XrController3D,
};
use godot::prelude::*;
use mlua::{Lua, MultiValue, Value};

use super::features::{self, Feature};
use super::manifest::{self, Manifest, ENTRY_FILE, MANIFEST_FILE};
use super::catalog::{self, CatalogMod, Source};
use super::{api, fx, install, render, runtime, with, Event, SongInfo, When};
use crate::game_session::{GameSession, Phase};
use crate::maps::model::Hand;
use crate::net::http::HttpLane;
use crate::note_field::NoteField;
use crate::saber_hand::SaberHand;

const SHIPPED_DIR: &str = "res://mods";
const USER_DIR: &str = "user://mods";
const ENABLED_FILE: &str = "user://mods.json";
const DATA_DIR: &str = "user://mod_data";
/// The last catalog fetched, for offline use.
const CATALOG_CACHE: &str = "user://mod_index.json";
/// Fetch the catalog again after this long (seconds) when the Browse screen reopens.
const CATALOG_MAX_AGE: f64 = 600.0;
/// GitHub zips can be big (repos with art); this is the most we'll fetch.
const DOWNLOAD_LIMIT: i32 = 128 * 1024 * 1024;

/// One mod the menu can list.
#[derive(Debug, Clone)]
pub struct ModEntry {
    pub manifest: Manifest,
    /// Its folder (`res://mods/x` or `user://mods/x`).
    pub root: String,
    /// Shipped with the game (can't be deleted).
    pub shipped: bool,
    pub enabled: bool,
    /// Why it won't load (bad manifest, newer API, Lua error).
    pub error: Option<String>,
    /// Where it was installed from (none for shipped, hand-copied or older installs).
    pub source: Option<Source>,
}

/// Where the catalog stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum CatalogState {
    #[default]
    Idle,
    Loading,
    Ready,
    /// The fetch failed (the list may still hold the cached copy).
    Failed(String),
}

/// What the original scene looked like, to put back when mods change it.
struct Saved {
    bg: Color,
    ambient: Color,
    ambient_energy: f32,
    sun_color: Color,
    sun_energy: f32,
    sun_xf: Transform3D,
    look: render::EnvLook,
}

/// One feature of a mod, for the load-order panel.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureInfo {
    pub feature: Feature,
    /// The player has it switched on for this mod.
    pub on: bool,
    /// Who has it (for an exclusive feature that's on here but another mod wins: that mod).
    pub owner: Option<String>,
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct ModHost {
    #[export]
    session: Option<Gd<GameSession>>,
    #[export]
    note_field: Option<Gd<NoteField>>,
    #[export]
    world_environment: Option<Gd<WorldEnvironment>>,
    #[export]
    key_light: Option<Gd<DirectionalLight3D>>,
    #[export]
    camera: Option<Gd<XrCamera3D>>,
    #[export]
    left_hand: Option<Gd<SaberHand>>,
    #[export]
    right_hand: Option<Gd<SaberHand>>,
    #[export]
    left_controller: Option<Gd<XrController3D>>,
    #[export]
    right_controller: Option<Gd<XrController3D>>,

    entries: Vec<ModEntry>,
    /// Enabled mods, highest priority first.
    enabled: Vec<String>,
    /// Features the player switched off, per mod.
    off: HashMap<String, features::Set>,
    /// What each mod used last time it loaded.
    known: HashMap<String, features::Set>,
    stage: render::Stage,
    scene: Option<Gd<Node3D>>,
    saved: Option<Saved>,
    started: bool,
    last_phase: Option<Phase>,
    last_beat: i64,
    http: Option<HttpLane<String>>,
    /// What the menu shows under the list (install progress, errors).
    status: String,
    /// Where the running install comes from, written next to the mod once it's in.
    installing: Option<Source>,
    catalog: Vec<CatalogMod>,
    catalog_state: CatalogState,
    /// Engine time (seconds) of the last successful catalog fetch.
    catalog_at: Option<f64>,
    /// `--mods` picked the mods: don't overwrite the player's saved choice.
    no_save: bool,
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for ModHost {
    /// Builds the mods' scene node and looks up the game nodes mods talk to.
    fn ready(&mut self) {
        // After the note field (10) and the sabers, before the menu (20).
        self.base_mut().set_process_priority(15);
        let mut scene = Node3D::new_alloc();
        scene.set_name("ModScene");
        self.base_mut().add_child(&scene);
        self.scene = Some(scene);
        let mut node = self.to_gd().upcast::<Node>();
        self.http = Some(HttpLane::new(&mut node, "ModDownload", 1, 120.0, DOWNLOAD_LIMIT).with_server("GitHub"));
        let _ = DirAccess::make_dir_recursive_absolute(USER_DIR);
        // `--mods=a,b`: run exactly these (in this order) for this session, without saving.
        // `--jello`: shorthand to enable the `jello_mode` mod (if installed) for this session.
        let saved = load_enabled();
        self.off = saved.off;
        self.known = saved.known;
        self.enabled = match crate::cmdline::value("--mods") {
            Some(list) => list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
            None => saved.order,
        };
        let jello_flag = crate::cmdline::flag("--jello");
        if jello_flag && !self.enabled.iter().any(|id| id == "jello_mode") {
            self.enabled.push("jello_mode".to_string());
        }
        self.no_save = crate::cmdline::value("--mods").is_some() || jello_flag;
    }

    /// Unloads every mod on shutdown.
    fn exit_tree(&mut self) {
        // Let go of every engine object the mods hold before the engine shuts down.
        runtime::dispatch("unload", &|_| Ok(MultiValue::new()));
        runtime::unload_all();
        fx::detach();
        with(|s| *s = super::State::default());
    }

    /// Per-frame driver: start-up, install progress, snapshot, events, effects.
    fn process(&mut self, delta: f64) {
        self.start();
        self.poll_install();
        self.update_snapshot(delta);
        self.phase_events();
        runtime::dispatch("update", &|_| Ok(MultiValue::from_iter([Value::Number(delta)])));
        let events = with(|s| std::mem::take(&mut s.events));
        for e in events {
            dispatch_event(&e);
        }
        let pulses = with(|s| std::mem::take(&mut s.pulses));
        for (k, strength, secs) in pulses {
            let hand = if k == 0 { self.left_hand.clone() } else { self.right_hand.clone() };
            if let Some(mut h) = hand {
                h.bind_mut().pulse(strength as f64, secs as f64);
            }
        }
        // The player changed things on a mod's settings panel.
        let mut reload = false;
        for (id, index, input) in super::settings::take_inputs() {
            let item = super::settings::items(&id).and_then(|i| i.get(index).cloned());
            if item.as_ref().is_some_and(|i| i.reload) {
                reload = true;
            } else {
                runtime::deliver_setting(&id, index, input);
            }
        }
        if reload {
            self.reload();
        }
        let paused = self.last_phase == Some(Phase::Paused);
        fx::step(if paused { 0.0 } else { delta as f32 });
        let (song_time, beat, bands, phase) = with(|s| (s.snap.time, s.snap.beat, s.snap.bands, s.snap.phase));
        // For swaying mod models: the music and the beat (0 outside songs).
        let music_beat = if phase == "playing" { beat } else { 0.0 };
        RenderingServer::singleton().global_shader_parameter_set("mod_music", &Vector4::new(bands[0], bands[1], bands[2], music_beat as f32).to_variant());
        self.stage.update(self.camera.as_ref(), song_time, beat, bands, phase != "menu" && !phase.is_empty());
        if features::take_dirty() {
            self.known = features::known();
            self.save_enabled();
        }
        // Errors a mod hits after loading show in the Mods menu too.
        for (id, err) in runtime::errors() {
            if let Some(e) = self.entries.iter_mut().find(|e| e.manifest.id == id && e.error.as_ref() != Some(&err)) {
                e.error = Some(err);
            }
        }
    }
}

impl ModHost {
    /// Find and run the mods (once). The main scene calls this at the end of its `ready`,
    /// once the environment exists and before any song can start.
    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.capture_scene();
        self.rescan();
        self.reload();
    }

    // ---- for the menu ----

    pub fn entries(&self) -> &[ModEntry] {
        &self.entries
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// Turn a mod on or off (reloads every mod). A mod turned on goes to the top.
    pub fn set_enabled(&mut self, id: &str, on: bool) {
        self.enabled.retain(|e| e != id);
        if on {
            self.enabled.insert(0, id.to_string());
        }
        self.save_enabled();
        self.rescan();
        self.reload();
    }

    /// The enabled mods, highest priority first.
    pub fn order(&self) -> &[String] {
        &self.enabled
    }

    /// Move the mod at `from` in the priority order to `to` (reloads every mod).
    pub fn move_mod(&mut self, from: usize, to: usize) {
        if from >= self.enabled.len() || from == to {
            return;
        }
        let id = self.enabled.remove(from);
        let to = to.min(self.enabled.len());
        self.enabled.insert(to, id);
        self.save_enabled();
        self.rescan();
        self.reload();
    }

    /// Switch one of a mod's features on or off (reloads every mod).
    pub fn set_feature(&mut self, id: &str, f: Feature, on: bool) {
        let set = self.off.entry(id.to_string()).or_default();
        let changed = if on { set.remove(&f) } else { set.insert(f) };
        if set.is_empty() {
            self.off.remove(id);
        }
        if changed {
            self.save_enabled();
            self.reload();
        }
    }

    /// What mod `id` adds, whether each part is on, and who has it.
    pub fn features_of(&self, id: &str) -> Vec<FeatureInfo> {
        features::used_by(id)
            .into_iter()
            .map(|f| {
                let on = !self.off.get(id).is_some_and(|o| o.contains(&f));
                let owner = if f.exclusive() { features::owner(f) } else if on { Some(id.to_string()) } else { None };
                FeatureInfo { feature: f, on, owner }
            })
            .collect()
    }

    /// Look for new or changed mods and run them all again (for modders editing their files).
    pub fn reload_all(&mut self) {
        self.rescan();
        self.reload();
        self.status = format!("Reloaded {} mods", self.entries.iter().filter(|e| e.enabled).count());
    }

    /// Delete an installed mod's folder.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let entry = self.entries.iter().find(|e| e.manifest.id == id).ok_or("no such mod")?;
        if entry.shipped {
            return Err("Shipped mods can't be deleted".into());
        }
        let path = PathBuf::from(globalize(&entry.root));
        std::fs::remove_dir_all(&path).map_err(|e| format!("Can't delete: {e}"))?;
        self.enabled.retain(|e| e != id);
        self.save_enabled();
        self.rescan();
        self.reload();
        self.status = "Deleted".into();
        Ok(())
    }

    /// Start installing `owner/repo` from GitHub.
    pub fn install(&mut self, spec: &str) {
        let spec = match install::parse_spec(spec) {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.status = format!("Downloading {}…", spec.label());
        godot_print!("[Mods] installing {} from {}", spec.label(), spec.zip_url());
        self.installing = Some(Source { repo: format!("{}/{}", spec.owner, spec.repo), reference: spec.reference.clone().unwrap_or_default() });
        if let Some(h) = self.http.as_mut() {
            h.cancel(&"install".to_string());
            h.get("install".to_string(), &spec.zip_url());
        }
    }

    // ---- the catalog ----

    /// The installable mods (empty until the first fetch or cache read).
    pub fn catalog(&self) -> &[CatalogMod] {
        &self.catalog
    }

    pub fn catalog_state(&self) -> &CatalogState {
        &self.catalog_state
    }

    /// Fetch the catalog unless a fresh copy is already here (`force`: fetch anyway). The cached
    /// copy shows meanwhile.
    pub fn fetch_catalog(&mut self, force: bool) {
        if self.catalog.is_empty() {
            if let Some(list) = crate::user_files::read(CATALOG_CACHE).and_then(|t| catalog::parse(&t).ok()) {
                self.catalog = list;
            }
        }
        let now = godot::classes::Time::singleton().get_ticks_msec() as f64 / 1000.0;
        let fresh = self.catalog_at.is_some_and(|t| now - t < CATALOG_MAX_AGE);
        if (fresh && !force) || self.catalog_state == CatalogState::Loading {
            return;
        }
        let url = crate::cmdline::value("--mod-index").unwrap_or_else(|| catalog::INDEX_URL.to_string());
        godot_print!("[Mods] fetching the catalog from {url}");
        self.catalog_state = CatalogState::Loading;
        if let Some(h) = self.http.as_mut() {
            h.get("catalog".to_string(), &url);
        }
    }

    /// The catalog download finished: use it and cache it, or keep what we had.
    fn finish_catalog(&mut self, result: Result<Vec<u8>, String>) {
        let parsed = result.and_then(|bytes| {
            let text = String::from_utf8(bytes).map_err(|_| "The mod list is damaged".to_string())?;
            catalog::parse(&text).map(|list| (list, text))
        });
        match parsed {
            Ok((list, text)) => {
                godot_print!("[Mods] catalog: {} mods", list.len());
                let _ = crate::user_files::write_atomic(CATALOG_CACHE, &text);
                self.catalog = list;
                self.catalog_state = CatalogState::Ready;
                self.catalog_at = Some(godot::classes::Time::singleton().get_ticks_msec() as f64 / 1000.0);
            }
            Err(e) => {
                godot_warn!("[Mods] catalog: {e}");
                self.catalog_state = CatalogState::Failed(e);
            }
        }
    }

    /// How catalog mod `m` stands against the installed mods.
    pub fn catalog_status(&self, m: &CatalogMod) -> catalog::Status {
        let installed = self.entries.iter().find(|e| e.manifest.id == m.id && !e.shipped);
        let installed = installed.map(|e| catalog::Installed { version: &e.manifest.version, source: e.source.as_ref() });
        catalog::status(m, installed, super::API_VERSION)
    }

    /// An install is downloading.
    pub fn is_installing(&self) -> bool {
        self.http.as_ref().is_some_and(|h| h.is_pending(&"install".to_string()))
    }

    /// Report download progress and finish a GitHub install once the zip arrives.
    fn poll_install(&mut self) {
        let Some(h) = self.http.as_mut() else { return };
        if let Some((got, total)) = h.progress(&"install".to_string()) {
            if got > 0 {
                let mb = got as f64 / 1_048_576.0;
                self.status = if total > 0 { format!("Downloading… {mb:.1} / {:.1} MB", total as f64 / 1_048_576.0) } else { format!("Downloading… {mb:.1} MB") };
            }
        }
        for r in h.poll() {
            if r.tag == "catalog" {
                self.finish_catalog(r.result);
                continue;
            }
            let source = self.installing.take();
            match r.result {
                Err(e) => self.status = format!("Download failed: {e}"),
                Ok(bytes) => match install::install_zip(&bytes, &PathBuf::from(globalize(USER_DIR))) {
                    Ok(m) => {
                        godot_print!("[Mods] installed {} ({})", m.name, m.id);
                        if let Some(src) = source {
                            let path = globalize(&format!("{USER_DIR}/{}/{}", m.id, catalog::SOURCE_FILE));
                            if let Err(e) = std::fs::write(&path, catalog::source_json(&src)) {
                                godot_warn!("[Mods] can't write {path}: {e}");
                            }
                        }
                        self.status = format!("Installed {}", m.name);
                        self.enabled.retain(|e| e != &m.id);
                        self.enabled.insert(0, m.id.clone());
                        self.save_enabled();
                        self.rescan();
                        self.reload();
                    }
                    Err(e) => self.status = format!("Install failed: {e}"),
                },
            }
        }
    }

    /// Persist the on-list unless saving is disabled (headless tests).
    fn save_enabled(&self) {
        if !self.no_save {
            save_enabled(&self.enabled, &self.off, &self.known);
        }
    }

    // ---- finding and loading ----

    /// Re-read every mod folder's manifest into `entries`; installed mods shadow shipped ones.
    fn rescan(&mut self) {
        let mut found: HashMap<String, ModEntry> = HashMap::new();
        for (dir, shipped) in [(SHIPPED_DIR, true), (USER_DIR, false)] {
            for name in list_dirs(dir) {
                let root = format!("{dir}/{name}");
                let Some(text) = crate::user_files::read(&format!("{root}/{MANIFEST_FILE}")) else { continue };
                let (manifest, mut error) = match manifest::parse(&text) {
                    Ok(m) => (m, None),
                    Err(e) => (
                        Manifest { id: manifest::make_id(&name), name: name.clone(), version: String::new(), author: String::new(), description: String::new(), api: 1, url: String::new() },
                        Some(e),
                    ),
                };
                if !godot::classes::FileAccess::file_exists(&format!("{root}/{ENTRY_FILE}")) {
                    error = Some(format!("no {ENTRY_FILE}"));
                }
                if manifest.api > super::API_VERSION {
                    error = Some(format!("needs a newer game (mod API {}, game API {})", manifest.api, super::API_VERSION));
                }
                let id = manifest.id.clone();
                let source = crate::user_files::read(&format!("{root}/{}", catalog::SOURCE_FILE)).and_then(|t| catalog::parse_source(&t));
                found.insert(id, ModEntry { manifest, root, shipped, enabled: false, error, source });
            }
        }
        let mut entries: Vec<ModEntry> = found.into_values().collect();
        for e in entries.iter_mut() {
            e.enabled = self.enabled.contains(&e.manifest.id);
        }
        // Enabled first in priority order, then the rest by name.
        entries.sort_by_key(|e| (self.enabled.iter().position(|id| id == &e.manifest.id).unwrap_or(usize::MAX), e.manifest.name.to_lowercase()));
        self.entries = entries;
    }

    /// Remember the environment and key light before any mod touches them.
    fn capture_scene(&mut self) {
        let env = self.world_environment.as_ref().and_then(|w| w.get_environment());
        if let Some(env) = env.as_ref() {
            let sun = self.key_light.as_ref();
            self.saved = Some(Saved {
                bg: env.get_bg_color(),
                ambient: env.get_ambient_light_color(),
                ambient_energy: env.get_ambient_light_energy(),
                sun_color: sun.map_or(Color::WHITE, |s| s.get_color()),
                sun_energy: sun.map_or(1.0, |s| s.get_param(godot::classes::light_3d::Param::ENERGY)),
                sun_xf: sun.map_or(Transform3D::IDENTITY, |s| s.get_transform()),
                look: render::EnvLook::capture(env),
            });
        }
        let (scene, light) = (self.scene.clone(), self.key_light.clone());
        with(|s| {
            s.scene_root = scene;
            s.environment = env;
            s.key_light = light;
        });
    }

    /// Put the environment and key light back as captured.
    fn restore_scene(&mut self) {
        let env: Option<Gd<Environment>> = with(|s| s.environment.clone());
        if let (Some(saved), Some(mut env)) = (self.saved.as_ref(), env) {
            env.set_bg_color(saved.bg);
            env.set_ambient_light_color(saved.ambient);
            env.set_ambient_light_energy(saved.ambient_energy);
            RenderingServer::singleton().set_default_clear_color(saved.bg);
            saved.look.restore(&mut env);
            if let Some(sun) = self.key_light.as_mut() {
                sun.set_color(saved.sun_color);
                sun.set_param(godot::classes::light_3d::Param::ENERGY, saved.sun_energy);
                sun.set_transform(saved.sun_xf);
            }
        }
        RenderingServer::singleton().global_shader_parameter_set("mod_fog_color", &Color::from_rgba(0.0, 0.0, 0.0, 0.0).to_variant());
        // Fresh scene root: everything the mods made goes with the old one.
        if let Some(mut old) = self.scene.take() {
            old.queue_free();
        }
        let mut scene = Node3D::new_alloc();
        scene.set_name("ModScene");
        self.base_mut().add_child(&scene);
        self.scene = Some(scene.clone());
        fx::attach(scene.clone());
        with(|s| {
            s.scene_root = Some(scene);
            s.mod_roots.clear();
            s.sky = None;
            s.phased.clear();
        });
    }

    /// Reload all enabled mods; runs a second pass if feature ownership shifted.
    fn reload(&mut self) {
        // Drop features the player switched off for mods that are gone.
        self.off.retain(|id, _| self.enabled.contains(id));
        self.load_pass();
        if features::finish_load(&self.loaded_ids()) {
            godot_print!("[Mods] a mod uses something new: loading again so the right one has it");
            self.known = features::known();
            self.load_pass();
            features::finish_load(&self.loaded_ids());
        }
        self.known = features::known();
        features::take_dirty();
        self.save_enabled();
        // Only the mod that has the world shows its objects.
        with(|s| {
            for (id, root) in s.mod_roots.iter_mut() {
                if root.is_instance_valid() {
                    root.set_visible(features::allowed(id, Feature::World));
                }
            }
        });
    }

    /// Enabled mods that loaded without error, in priority order.
    fn loaded_ids(&self) -> Vec<String> {
        let loaded_ok = |id: &&String| self.entries.iter().any(|e| &e.manifest.id == *id && e.error.is_none());
        self.enabled.iter().filter(loaded_ok).cloned().collect()
    }

    /// One full load: reset all mod state, then run each enabled mod lowest priority first.
    fn load_pass(&mut self) {
        runtime::dispatch("unload", &|_| Ok(MultiValue::new()));
        runtime::unload_all();
        super::settings::clear();
        render::clear();
        self.restore_scene();
        features::configure(&self.enabled, &self.off, &self.known);
        features::begin_load();
        with(|s| {
            s.colors = None;
            s.notes = Default::default();
            s.jelly = None;
            s.sabers = Default::default();
            s.sounds.clear();
            s.hidden.clear();
            s.env_override = false;
            s.events.clear();
            s.score_commands.clear();
            s.pulses.clear();
        });
        // Lowest priority first: the top mod's overrides land last.
        let to_load: Vec<(Manifest, String)> = self
            .enabled
            .iter()
            .rev()
            .filter_map(|id| self.entries.iter().find(|e| &e.manifest.id == id && e.error.is_none()))
            .map(|e| (e.manifest.clone(), e.root.clone()))
            .collect();
        let results = runtime::load_all(&to_load);
        for (id, err) in results {
            if let Some(e) = self.entries.iter_mut().find(|e| e.manifest.id == id) {
                e.error = err;
            }
        }
        with(|s| {
            s.generation += 1;
            s.colors_generation += 1;
        });
        // The objects made for one phase only start out right.
        self.last_phase = None;
        let loaded = to_load.len();
        if loaded > 0 {
            godot_print!("[Mods] {loaded} mod(s) running");
        }
    }

    // ---- every frame ----

    /// Refresh the `game.*` snapshot mods read this frame.
    fn update_snapshot(&mut self, delta: f64) {
        let mut snap = with(|s| std::mem::take(&mut s.snap));
        snap.frame_dt = delta;
        if let Some(session) = self.session.as_ref() {
            let session = session.bind();
            snap.phase = match session.phase() {
                Phase::Menu => "menu",
                Phase::Playing => "playing",
                Phase::Paused => "paused",
                Phase::Countdown => "countdown",
                Phase::Results => "results",
            };
            snap.colors = session.hand_colors();
            if let Some(song) = session.song() {
                let song = song.bind();
                snap.time = song.time();
                snap.beat = song.beat();
                snap.song = match (song.info(), song.difficulty()) {
                    (Some(info), Some(diff)) => {
                        snap.bpm = info.bpm;
                        Some(SongInfo {
                            title: info.title(),
                            artist: info.song_author.clone(),
                            mapper: info.mapper.clone(),
                            difficulty: diff.display_name(),
                            characteristic: diff.characteristic.clone(),
                            bpm: info.bpm,
                            duration: song.length(),
                        })
                    }
                    _ => None,
                };
            }
        }
        if let Some(field) = self.note_field.as_ref() {
            let f = field.bind();
            let s = f.score();
            snap.score = s.score;
            snap.combo = s.combo;
            snap.multiplier = s.multiplier.value();
            snap.energy = s.energy;
            snap.good = s.good;
            snap.bad = s.bad;
            snap.missed = s.missed;
            snap.accuracy = s.fraction();
        }
        if let Some(cam) = self.camera.as_ref() {
            snap.head = cam.get_global_position();
        }
        for (k, hand) in [self.left_hand.as_ref(), self.right_hand.as_ref()].into_iter().enumerate() {
            if let Some(saber) = hand.and_then(|h| h.bind().saber()) {
                let s = saber.bind();
                snap.blades[k] = (s.blade_base(), s.blade_tip());
            }
        }
        for (k, c) in [self.left_controller.as_ref(), self.right_controller.as_ref()].into_iter().enumerate() {
            if let Some(c) = c {
                snap.buttons[k] = ["trigger_click", "grip_click", "ax_button", "by_button"].map(|b| c.is_button_pressed(b));
            }
        }
        snap.bands = crate::audio::music_bands().unwrap_or([0.0; 3]);
        with(|s| s.snap = snap);
    }

    /// Turn session phase changes into pause/resume/song_end/menu events, and send beats.
    fn phase_events(&mut self) {
        let Some(phase) = self.session.as_ref().map(|s| s.bind().phase()) else { return };
        let (time, beat) = with(|s| (s.snap.time, s.snap.beat));
        if self.last_phase != Some(phase) {
            let from = self.last_phase.replace(phase);
            // Objects shown only in songs or only in the menus.
            let in_song = phase != Phase::Menu;
            with(|s| {
                s.phased.retain(|(n, _)| n.is_instance_valid());
                for (n, when) in s.phased.iter_mut() {
                    n.set_visible(match when {
                        When::Always => true,
                        When::Song => in_song,
                        When::Menu => !in_song,
                    });
                }
            });
            if let Some(from) = from {
                match (from, phase) {
                    (Phase::Playing, Phase::Paused) | (Phase::Countdown, Phase::Paused) => runtime::dispatch("pause", &|_| Ok(MultiValue::new())),
                    (Phase::Countdown, Phase::Playing) => runtime::dispatch("resume", &|_| Ok(MultiValue::new())),
                    (_, Phase::Results) => {
                        let snap = with(|s| s.snap.clone());
                        let failed = self.note_field.as_ref().is_some_and(|f| f.bind().score().failed);
                        runtime::dispatch("song_end", &|lua| {
                            let t = lua.create_table()?;
                            t.set("score", snap.score)?;
                            t.set("accuracy", snap.accuracy)?;
                            t.set("good", snap.good)?;
                            t.set("bad", snap.bad)?;
                            t.set("missed", snap.missed)?;
                            t.set("failed", failed)?;
                            t.set("rank", crate::game::score::Rank::from_fraction(snap.accuracy).label())?;
                            Ok(MultiValue::from_iter([Value::Table(t)]))
                        });
                    }
                    (_, Phase::Menu) => runtime::dispatch("menu", &|_| Ok(MultiValue::new())),
                    _ => {}
                }
            }
        }
        if phase == Phase::Playing && time >= 0.0 {
            let b = beat.floor() as i64;
            if b > self.last_beat && b - self.last_beat < 4 {
                runtime::dispatch("beat", &|_| Ok(MultiValue::from_iter([Value::Integer(b)])));
            }
            self.last_beat = b;
        } else {
            self.last_beat = beat.floor() as i64;
        }
        if phase == Phase::Playing {
            let events = super::take_light_events(time);
            if !events.is_empty() {
                let generated = with(|s| s.lights_generated);
                for e in &events {
                    runtime::dispatch("light", &|lua| Ok(MultiValue::from_iter([Value::Table(light_table(lua, e, generated)?)])));
                }
            }
        }
    }
}

/// A lighting event as mods see it (`on("light", function(e) … end)`).
fn light_table(lua: &Lua, e: &super::TimedLight, generated: bool) -> mlua::Result<mlua::Table> {
    use crate::maps::model::{LightAction, LightColor, LightEffect, LightGroup};
    let t = lua.create_table()?;
    t.raw_set("time", e.time)?;
    t.raw_set("beat", e.beat)?;
    t.raw_set("generated", generated)?;
    match e.effect {
        LightEffect::Light { group, action, color, brightness } => {
            t.raw_set("type", "light")?;
            t.raw_set("group", match group {
                LightGroup::BackLasers => "back",
                LightGroup::RingLights => "ring",
                LightGroup::LeftLasers => "left",
                LightGroup::RightLasers => "right",
                LightGroup::CenterLights => "center",
                LightGroup::LeftExtra => "left_extra",
                LightGroup::RightExtra => "right_extra",
            })?;
            t.raw_set("action", match action {
                LightAction::Off => "off",
                LightAction::On => "on",
                LightAction::Flash => "flash",
                LightAction::Fade => "fade",
                LightAction::Transition => "transition",
            })?;
            t.raw_set("color", match color {
                LightColor::Left => "left",
                LightColor::Right => "right",
                LightColor::White => "white",
            })?;
            t.raw_set("brightness", brightness)?;
        }
        LightEffect::Boost(on) => {
            t.raw_set("type", "boost")?;
            t.raw_set("on", on)?;
        }
        LightEffect::RingSpin => t.raw_set("type", "ring_spin")?,
        LightEffect::RingZoom => t.raw_set("type", "ring_zoom")?,
        LightEffect::LaserSpeed { hand, speed } => {
            t.raw_set("type", "laser_speed")?;
            t.raw_set("hand", hand_name(hand))?;
            t.raw_set("speed", speed)?;
        }
    }
    Ok(t)
}

/// `song_start`, when a song (re)starts from the top.
pub fn song_started() {
    let song = with(|s| s.snap.song.clone());
    runtime::dispatch("song_start", &|lua| {
        let t = lua.create_table()?;
        if let Some(s) = song.as_ref() {
            t.set("title", s.title.as_str())?;
            t.set("artist", s.artist.as_str())?;
            t.set("mapper", s.mapper.as_str())?;
            t.set("difficulty", s.difficulty.as_str())?;
            t.set("characteristic", s.characteristic.as_str())?;
            t.set("bpm", s.bpm)?;
            t.set("duration", s.duration)?;
        }
        Ok(MultiValue::from_iter([Value::Table(t)]))
    });
}

/// Lua name of a hand.
fn hand_name(h: Hand) -> &'static str {
    match h {
        Hand::Left => "left",
        Hand::Right => "right",
    }
}

/// Send one note-field event to every mod's matching callback.
fn dispatch_event(e: &Event) {
    let note_args = |lua: &Lua, n: &super::NoteInfo| -> mlua::Result<mlua::Table> {
        let t = lua.create_table()?;
        runtime::fill_note(&t, n)?;
        Ok(t)
    };
    match e {
        Event::SongStart => song_started(),
        Event::NoteSpawn(n) => runtime::dispatch("note_spawn", &|lua| Ok(MultiValue::from_iter([Value::Table(note_args(lua, n)?)]))),
        Event::NoteMiss(n) => runtime::dispatch("note_miss", &|lua| Ok(MultiValue::from_iter([Value::Table(note_args(lua, n)?)]))),
        Event::BombHit(n, at) => runtime::dispatch("bomb_hit", &|lua| {
            let t = note_args(lua, n)?;
            t.set("position", api::vec_table(lua, *at)?)?;
            Ok(MultiValue::from_iter([Value::Table(t)]))
        }),
        Event::WallHit => runtime::dispatch("wall_hit", &|_| Ok(MultiValue::new())),
        Event::NoteCut(c) => {
            // The note's own particles first (declared with notes.set_model).
            if c.good || c.note.kind != "bomb" {
                let slot = if c.note.kind == "bomb" { super::BOMB_SLOT } else { c.note.hand as usize };
                if let Some(style) = super::note_style(slot) {
                    if let Some(b) = style.particles_for(c.note.variant.unwrap_or(0)) {
                        fx::burst(b, c.at, c.swing * 0.5);
                    }
                }
            }
            runtime::dispatch("note_cut", &|lua| {
                let t = note_args(lua, &c.note)?;
                t.set("good", c.good)?;
                t.set("reason", c.reason)?;
                t.set("position", api::vec_table(lua, c.at)?)?;
                t.set("direction", api::vec_table(lua, c.swing)?)?;
                t.set("speed", c.speed)?;
                t.set("saber", hand_name(c.saber))?;
                Ok(MultiValue::from_iter([Value::Table(t)]))
            });
        }
    }
}

// ---- files ----

/// `res://` / `user://` path to an OS path.
fn globalize(path: &str) -> String {
    ProjectSettings::singleton().globalize_path(path).to_string()
}

/// Sorted subfolder names of `dir`, hidden (`.`) ones skipped.
fn list_dirs(dir: &str) -> Vec<String> {
    let Some(d) = DirAccess::open(dir) else { return Vec::new() };
    let dirs = d.get_directories();
    let mut out: Vec<String> = dirs.as_slice().iter().map(|s| s.to_string()).filter(|n| !n.starts_with('.')).collect();
    out.sort();
    out
}

#[derive(Default)]
struct SavedMods {
    order: Vec<String>,
    off: HashMap<String, features::Set>,
    known: HashMap<String, features::Set>,
}

/// Read `user://mods.json`; missing file = nothing on.
fn load_enabled() -> SavedMods {
    let Some(text) = crate::user_files::read(ENABLED_FILE) else { return SavedMods::default() };
    parse_enabled(&text)
}

/// Parse `mods.json` text, dropping duplicate ids. Bad JSON = nothing on.
fn parse_enabled(text: &str) -> SavedMods {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut order: Vec<String> = v
        .get("enabled")
        .and_then(|e| e.as_array())
        .map(|a| {
            let ids = a.iter().filter_map(|x| x.as_str().map(str::to_string));
            ids.filter(|id| seen.insert(id.clone())).collect()
        })
        .unwrap_or_default();
    // Before priorities the list was load order, where the last one won.
    if v.get("order").and_then(|o| o.as_str()) != Some("priority") {
        order.reverse();
    }
    // Per-mod feature sets under `key`. Empty `off` sets are dropped; empty `known` ones kept.
    let sets = |key: &str| -> HashMap<String, features::Set> {
        v.get(key)
            .and_then(|o| o.as_object())
            .map(|o| {
                let parsed = o.iter().map(|(id, s)| (id.clone(), features::parse_set(s)));
                parsed.filter(|(_, s)| !s.is_empty() || key == "known").collect()
            })
            .unwrap_or_default()
    };
    SavedMods { order, off: sets("off"), known: sets("known") }
}

/// The `mods.json` document (keys sorted so the file diffs cleanly).
fn enabled_json(ids: &[String], off: &HashMap<String, features::Set>, known: &HashMap<String, features::Set>) -> serde_json::Value {
    let map = |m: &HashMap<String, features::Set>| -> serde_json::Map<String, serde_json::Value> {
        let mut keys: Vec<&String> = m.keys().collect();
        keys.sort();
        keys.into_iter().map(|k| (k.clone(), features::set_json(&m[k]))).collect()
    };
    serde_json::json!({ "enabled": ids, "order": "priority", "off": map(off), "known": map(known) })
}

/// Write `mods.json` atomically; failures only warn.
fn save_enabled(ids: &[String], off: &HashMap<String, features::Set>, known: &HashMap<String, features::Set>) {
    let text = enabled_json(ids, off, known).to_string();
    if let Err(e) = crate::user_files::write_atomic(ENABLED_FILE, &text) {
        godot_warn!("[Mods] can't save {ENABLED_FILE}: {e}");
    }
}

/// A mod's saved data (`storage.get/set`).
pub fn storage_load(id: &str) -> serde_json::Map<String, serde_json::Value> {
    crate::user_files::read(&format!("{DATA_DIR}/{id}.json"))
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Write a mod's saved data (max 1 MB of JSON).
pub fn storage_save(id: &str, data: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let _ = DirAccess::make_dir_recursive_absolute(DATA_DIR);
    let text = serde_json::Value::Object(data.clone()).to_string();
    if text.len() > 1_000_000 {
        return Err("storage: more than 1 MB saved".into());
    }
    crate::user_files::write_atomic(&format!("{DATA_DIR}/{id}.json"), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_enabled_lists_are_read_with_the_winner_on_top() {
        let old = parse_enabled(r#"{"enabled":["voxel_farm","jello_mode"]}"#);
        assert_eq!(old.order, ["jello_mode", "voxel_farm"]);
        let new = parse_enabled(r#"{"enabled":["voxel_farm","jello_mode"],"order":"priority","off":{"voxel_farm":["sabers"]},"known":{"jello_mode":["notes","world"]}}"#);
        assert_eq!(new.order, ["voxel_farm", "jello_mode"]);
        assert!(new.off["voxel_farm"].contains(&Feature::Sabers));
        assert!(new.known["jello_mode"].contains(&Feature::World));
    }

    #[test]
    fn enabled_lists_round_trip() {
        let mut off = HashMap::new();
        off.insert("a".to_string(), [Feature::Sabers, Feature::World].into_iter().collect());
        let text = enabled_json(&["a".into(), "b".into()], &off, &HashMap::new()).to_string();
        let back = parse_enabled(&text);
        assert_eq!(back.order, ["a", "b"]);
        assert_eq!(back.off["a"], off["a"]);
    }
}
