//! The game loop around one song (M6): pick a map and difficulty, play it with the chosen
//! modifiers and settings, pause / count back in / restart / quit, and show the results.
//!
//! The menus ([`MenuSystem`](crate::ui::menu::MenuSystem)) drive it and read [`Phase`] each frame
//! to know what to show. Alongside the lanes it shows the song info and cover, and flashes the
//! lane on every beat so you can *see* whether the notes are in sync with the music.
//!
//! When the song ends (or the player fails and the music winds down) it saves the run to the
//! local high scores and shows the results.
//!
//! Pausing: the controller menu button, Space / Escape on the desktop, or the headset losing
//! focus (the Quest system menu, which is also how bare hands get there). Resuming counts down
//! from 3 first.
//!
//! `--demo` (desktop autoplayer) skips the menus: songs play one after another and the results
//! stay up for a few seconds. Desktop keys while playing: N next map, D next difficulty,
//! R restart, ←/→ seek 5 s (a seeked run is practice and isn't saved), C / X set / clear a
//! checkpoint in practice mode.
//!
//! Practice mode: the right trigger sets a checkpoint at the current time and the left one
//! takes the last one away (swapped when left-handed). Running out of health goes back to the
//! last checkpoint (or the start) with a short run-up instead of failing, and the tolerance
//! setting decides how much health there is. A run that starts part-way in (Start at) or in
//! practice mode isn't saved.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::text_server::AutowrapMode;
use godot::classes::{
    AudioStreamPlayer, INode3D, InputEvent, InputEventKey, Label3D, MeshInstance3D, Node3D, QuadMesh,
    ShaderMaterial, Sprite3D, Time, XrController3D,
};
use godot::global::{HorizontalAlignment, Key, VerticalAlignment};
use godot::prelude::*;

use crate::arena::Arena;
use crate::audio;
use crate::cmdline;
use crate::fonts::{configure_label_3d, hud_font};
use crate::game::high_scores::{level_key, HighScores, ScoreEntry};
use crate::game::modifiers::Modifiers;
use crate::game::settings::Settings;
use crate::map_library::{self, MapLibrary};
use crate::maps::model::{MapColors, MapRgb};
use crate::mesh_build::shader_material;
use crate::note_field::{FieldOptions, NoteField};
use crate::results_panel::{ResultsPanel, RunSummary};
use crate::score_hud::group_thousands;
use crate::score_store;
use crate::song_player::{PlayState, SongPlayer};
use crate::xr_boot::XrBoot;

/// Minimum silence before the song starts (longer if the first notes need it to fly in).
const MIN_LEAD_IN: f64 = 2.0;
/// `--demo`: the results stay up this long before the next song starts.
const DEMO_RESULTS_TIME: f64 = 15.0;
/// Resuming from pause counts down this long.
const COUNTDOWN: f64 = 3.0;
const SEEK_STEP: f64 = 5.0;
/// Notes need this long on the way before they're due, after a start part-way in.
const JUMP_LEAD: f64 = 2.0;
/// Skip intro: start this long before the first object appears, if that saves enough.
const INTRO_KEEP: f64 = 1.0;
const INTRO_MIN_SKIP: f64 = 3.0;
/// How long a checkpoint / respawn notice stays up.
const NOTICE_TIME: f64 = 1.4;
const LABEL_HZ: f64 = 10.0;
const COVER_SIZE_M: f32 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing playing: the menus are up.
    Menu,
    Playing,
    Paused,
    /// Counting back in after a pause.
    Countdown,
    Results,
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GameSession {
    #[export]
    note_field: Option<Gd<NoteField>>,
    #[export]
    lane: Option<Gd<MeshInstance3D>>,
    /// The lights around the track (M9), played with the chart.
    #[export]
    arena: Option<Gd<Arena>>,
    #[export]
    left_controller: Option<Gd<XrController3D>>,
    #[export]
    right_controller: Option<Gd<XrController3D>>,

    song: Option<Gd<SongPlayer>>,
    title_label: Option<Gd<Label3D>>,
    label: Option<Gd<Label3D>>,
    cover: Option<Gd<Sprite3D>>,
    card_mat: Option<Gd<ShaderMaterial>>,
    /// The playing difficulty's own colours (mirrored for left-handed play), while it plays.
    map_colors: Option<MapColors>,
    /// Bumped on every colour change ([`GameSession::colors_generation`]).
    colors_generation: u64,
    /// The note colours last painted, to tell a real change.
    pushed_colors: Option<[Color; 2]>,
    progress_mat: Option<Gd<ShaderMaterial>>,
    countdown_label: Option<Gd<Label3D>>,
    song_start_sound: Option<Gd<AudioStreamPlayer>>,
    pause_sound: Option<Gd<AudioStreamPlayer>>,
    countdown_tick: Option<Gd<AudioStreamPlayer>>,
    countdown_go: Option<Gd<AudioStreamPlayer>>,
    clear_sound: Option<Gd<AudioStreamPlayer>>,
    clear_fc_sound: Option<Gd<AudioStreamPlayer>>,
    fail_sound: Option<Gd<AudioStreamPlayer>>,
    last_countdown: i64,
    /// Short notices over the track (checkpoint set, back to checkpoint).
    notice: Option<Gd<Label3D>>,
    notice_for: f64,
    /// This run is in practice mode.
    practice_run: bool,
    /// Practice checkpoints (song s), latest last.
    checkpoints: Vec<f64>,
    results: Option<ResultsPanel>,
    scores: HighScores,

    library: MapLibrary,
    /// Path of the selected map (`None` until one loads).
    map_path: Option<String>,
    /// A map loading in the background: (path, ticket).
    pending: Option<(String, u64)>,
    user_maps_dir: String,
    message: String,

    settings: Settings,
    /// Modifiers of the run in progress.
    run_mods: Modifiers,
    #[init(val = Phase::Menu)]
    phase: Phase,
    countdown: f64,
    demo: bool,
    demo_started: bool,

    lead_in: f64,
    /// Seconds the results have been up.
    results_for: f64,
    label_timer: f64,
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GameSession {
    /// Builds the UI, adds the song player and hooks it to the note field, arena and XR boot.
    fn ready(&mut self) {
        self.build_ui();

        let song = SongPlayer::new_alloc();
        self.base_mut().add_child(&song);
        if let Some(field) = self.note_field.as_mut() {
            field.bind_mut().set_song(song.clone());
        }
        if let Some(arena) = self.arena.as_mut() {
            arena.bind_mut().set_song(song.clone());
        }
        self.song = Some(song);

        let this = self.to_gd();
        for (k, controller) in [self.left_controller.clone(), self.right_controller.clone()].into_iter().enumerate() {
            let Some(controller) = controller else { continue };
            controller.signals().button_pressed().connect_other(&this, move |me: &mut Self, name: GString| {
                if name == "menu_button" {
                    me.toggle_pause();
                } else if name == "trigger_click" {
                    me.checkpoint_input(k == 1);
                }
            });
        }
        if let Some(boot) = self.base().try_get_node_as::<XrBoot>("/root/XRBoot") {
            boot.signals().focus_lost().connect_other(&this, |me: &mut Self| me.pause());
        }

        self.scores = score_store::load();
        self.demo = cmdline::flag("--demo");
        self.user_maps_dir = map_library::ensure_user_maps_dir();
        self.library = MapLibrary::load();
        godot_print!("[GameSession] {} map(s) found. Put BeatSaver zips in {}", self.library.entries().len(), self.user_maps_dir);
        if self.library.entries().is_empty() {
            self.message = self.no_maps_message();
        }
    }

    /// Per frame: demo start, load polling, practice-fail handling, song end, notice and label timers.
    fn process(&mut self, delta: f64) {
        if self.demo && !self.demo_started {
            // A frame late, so the menus have handed over the settings.
            self.demo_started = true;
            self.select_from(0);
            self.start();
        }
        self.library.poll();
        let Some(song) = self.song.clone() else { return };
        self.poll_load();
        let state = song.bind().state();

        let failed = self.note_field.as_ref().is_some_and(|f| f.bind().score().failed);
        if failed && self.practice_run && matches!(state, PlayState::Playing | PlayState::LeadIn) && !song.bind().is_failing() {
            self.respawn();
        } else if failed && matches!(state, PlayState::Playing | PlayState::LeadIn) {
            let started_fail = !song.bind().is_failing();
            song.clone().bind_mut().fail_out();
            if started_fail {
                if let Some(p) = self.fail_sound.as_mut() {
                    p.play();
                }
            }
            // Failing can't be paused: let the wind-down play out.
            if matches!(self.phase, Phase::Paused | Phase::Countdown) {
                self.set_phase(Phase::Playing);
            }
        }
        if state == PlayState::Finished && matches!(self.phase, Phase::Playing | Phase::Paused | Phase::Countdown) {
            if failed && self.settings.restart_on_fail && !self.demo {
                self.restart();
            } else {
                self.show_results();
            }
        }
        if self.notice_for > 0.0 {
            self.notice_for -= delta;
            if let Some(n) = self.notice.as_mut() {
                let a = (self.notice_for / 0.35).clamp(0.0, 1.0) as f32;
                n.set_modulate(Color::from_rgba(1.0, 1.0, 1.0, a));
                n.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.06, 0.68 * a));
                n.set_visible(self.notice_for > 0.0);
            }
        }
        match self.phase {
            Phase::Countdown => {
                self.countdown -= delta;
                if self.countdown <= 0.0 {
                    self.last_countdown = 0;
                    if let Some(p) = self.countdown_go.as_mut() {
                        p.play();
                    }
                    self.song_mut().set_paused(false);
                    self.set_phase(Phase::Playing);
                } else {
                    let n = self.countdown.ceil() as i64;
                    if n != self.last_countdown {
                        self.last_countdown = n;
                        if let Some(p) = self.countdown_tick.as_mut() {
                            // Musical ascending chimes: 3 (C5) → 2 (D5) → 1 (F#5) → GO! (D major bloom).
                            let pitch = match n {
                                3 => 0.8909,
                                2 => 1.0,
                                _ => 1.2599,
                            };
                            p.set_pitch_scale(pitch);
                            p.play();
                        }
                    }
                    let frac = (self.countdown - self.countdown.floor()) as f32;
                    let pulse = 1.0 + 0.22 * (1.0 - frac).powi(2);
                    if let Some(l) = self.countdown_label.as_mut() {
                        l.set_text(&format!("{n}"));
                        l.set_scale(Vector3::splat(pulse));
                    }
                }
            }
            Phase::Results => {
                self.results_for += delta;
                if let Some(r) = self.results.as_mut() {
                    r.step(delta as f32);
                }
                if self.demo {
                    let left = DEMO_RESULTS_TIME - self.results_for;
                    if left <= 0.0 {
                        self.next_map();
                    } else if let Some(r) = self.results.as_mut() {
                        r.set_hint(&format!("Next song in {:.0} s", left.ceil()));
                    }
                }
            }
            _ => {}
        }

        self.label_timer -= delta;
        if self.label_timer <= 0.0 {
            self.label_timer = 1.0 / LABEL_HZ;
            self.update_label();
        }
    }

    /// Desktop keyboard shortcuts (pause, skip, seek, next map/difficulty).
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let Ok(key) = event.try_cast::<InputEventKey>() else { return };
        if !key.is_pressed() || key.is_echo() {
            return;
        }
        let playing = matches!(self.phase, Phase::Playing | Phase::Countdown | Phase::Paused);
        if !playing && !(self.demo && self.phase == Phase::Results) {
            return;
        }
        match key.get_keycode() {
            Key::SPACE | Key::ESCAPE => self.toggle_pause(),
            Key::N => self.next_map(),
            Key::D => self.next_difficulty(),
            Key::R => self.restart(),
            Key::LEFT => self.seek_by(-SEEK_STEP),
            Key::RIGHT => self.seek_by(SEEK_STEP),
            Key::C => self.checkpoint_input(!self.settings.left_handed),
            Key::X => self.checkpoint_input(self.settings.left_handed),
            _ => return,
        }
        self.base().get_viewport().unwrap().set_input_as_handled();
        self.update_label();
    }
}

impl GameSession {
    /// Mutable song player; panics before `ready`.
    fn song_mut(&mut self) -> GdMut<'_, SongPlayer> {
        self.song.as_mut().expect("GameSession not ready").bind_mut()
    }

    pub fn song(&self) -> Option<Gd<SongPlayer>> {
        self.song.clone()
    }

    /// Is the song player playing a menu preview?
    pub fn is_previewing(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.bind().is_previewing())
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn library(&self) -> &MapLibrary {
        &self.library
    }

    pub fn library_mut(&mut self) -> &mut MapLibrary {
        &mut self.library
    }

    /// Library index of the selected map.
    pub fn selected_map(&self) -> Option<usize> {
        self.library.library().find_path(self.map_path.as_deref()?)
    }

    /// Library index of the map loading in the background.
    pub fn loading_map(&self) -> Option<usize> {
        self.library.library().find_path(&self.pending.as_ref()?.0)
    }

    /// A downloaded map arrived in `user://maps/`. Returns its library index.
    pub fn add_map(&mut self, path: &str) -> usize {
        if self.message == self.no_maps_message() {
            self.message.clear();
        }
        self.library.add(path)
    }

    /// Text shown when the library is empty.
    fn no_maps_message(&self) -> String {
        format!("No maps found.\nGet some in the Song Browser, or put BeatSaver .zip files in\n{}", self.user_maps_dir)
    }

    /// Why the last map couldn't be loaded (empty when fine).
    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn scores(&self) -> &HighScores {
        &self.scores
    }

    /// Switch phase; the countdown label is visible only during the countdown.
    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        if let Some(l) = self.countdown_label.as_mut() {
            l.set_visible(phase == Phase::Countdown);
        }
    }

    /// The note and saber colours right now: a mod's, else the playing map's own (if the player
    /// allows map colours), else the settings'.
    pub fn hand_colors(&self) -> [Color; 2] {
        if let Some(c) = crate::mods::mod_colors() {
            return c;
        }
        let mine = crate::mods::hand_colors(&self.settings);
        let map = self.map_colors.unwrap_or_default();
        [0, 1].map(|k| map.sabers[k].map_or(mine[k], rgb))
    }

    /// The light show's [left, right] colours and boost colours: the map's own light colours
    /// where it has them (and no mod set colours), else the note colours.
    fn light_colors(&self) -> ([Color; 2], [Option<Color>; 2]) {
        let hands = self.hand_colors();
        if crate::mods::mod_colors().is_some() {
            return (hands, [None, None]);
        }
        let map = self.map_colors.unwrap_or_default();
        ([0, 1].map(|k| map.lights[k].map_or(hands[k], rgb)), map.lights_boost.map(|c| c.map(rgb)))
    }

    /// Bumped whenever [`Self::hand_colors`] may have changed (the menu re-tints the sabers).
    pub fn colors_generation(&self) -> u64 {
        self.colors_generation
    }

    /// Paint the notes, lights and song card in the current colours.
    fn push_colors(&mut self) {
        let colors = self.hand_colors();
        let (lights, boost) = self.light_colors();
        if let Some(field) = self.note_field.as_mut() {
            field.bind_mut().set_colors(colors);
        }
        if let Some(arena) = self.arena.as_mut() {
            arena.bind_mut().set_colors(lights, boost);
        }
        // Keep the song info card's glowing border clean luminous white with a whisper of saber tint.
        if let Some(mat) = self.card_mat.as_mut() {
            let white = Color::from_rgb(0.95, 0.97, 1.0);
            mat.set_shader_parameter("accent", &white.lerp(colors[1], 0.18).to_variant());
            mat.set_shader_parameter("accent2", &white.lerp(colors[0], 0.18).to_variant());
        }
        if let Some(mat) = self.progress_mat.as_mut() {
            let mix_col = colors[0].lerp(colors[1], 0.5);
            mat.set_shader_parameter("fill_color", &mix_col.to_variant());
        }
        // Only a real change: the menu re-applies the settings on a bump, which comes back here.
        if self.pushed_colors != Some(colors) {
            self.pushed_colors = Some(colors);
            self.colors_generation += 1;
        }
    }

    /// Use `colors` (the playing difficulty's, already mirrored for left-handed play) while
    /// the song runs, or the player's own again (`None`).
    fn set_map_colors(&mut self, colors: Option<MapColors>) {
        let colors = colors.filter(|c| self.settings.map_colors && !c.is_empty());
        if colors != self.map_colors {
            self.map_colors = colors;
            self.push_colors();
        }
    }

    /// Settings changed: apply what shows right away; the rest is used from the next start.
    pub fn apply_settings(&mut self, s: &Settings) {
        self.settings = s.clone();
        if !s.map_colors {
            self.map_colors = None;
        }
        self.push_colors();
        if let Some(field) = self.note_field.as_mut() {
            let mut f = field.bind_mut();
            f.set_calm_debris(s.calm_debris);
            f.set_hit_style(s.hit_style);
            drop(f);
            field.set_position(Vector3::new(0.0, s.grid_offset_y(), 0.0));
        }
        if let Some(arena) = self.arena.as_mut() {
            let mut a = arena.bind_mut();
            a.set_reduce_flashing(s.reduce_flashing);
            a.set_rave(s.rave_lights);
        }
        if let Some(song) = self.song.as_mut() {
            song.bind_mut().set_latency_ms(s.audio_latency_ms);
        }
    }

    /// Transform placing a child of this node at world point `at`.
    fn world_to_local(&self, at: Vector3) -> Transform3D {
        self.base().get_transform().affine_inverse() * Transform3D::new(Basis::IDENTITY, at)
    }

    /// Creates the sound players, labels, cover, progress bar and results panel.
    fn build_ui(&mut self) {
        audio::ensure_buses();
        let make_ui = |stream: Gd<godot::classes::AudioStreamWav>, me: &mut Self| {
            let mut p = AudioStreamPlayer::new_alloc();
            p.set_bus(audio::UI_BUS);
            p.set_stream(&stream);
            me.base_mut().add_child(&p);
            p
        };
        self.song_start_sound = Some(make_ui(audio::song_start(), self));
        self.pause_sound = Some(make_ui(audio::pause_sound(), self));
        self.countdown_tick = Some(make_ui(audio::countdown_tick(false), self));
        self.countdown_go = Some(make_ui(audio::countdown_tick(true), self));
        self.clear_sound = Some(make_ui(audio::level_clear(false, false), self));
        self.clear_fc_sound = Some(make_ui(audio::level_clear(true, true), self));
        self.fail_sound = Some(make_ui(audio::level_fail(), self));

        // Clean translucent glass side card with a minimal glowing border behind the song cover & details.
        let card_w = 1.72_f32;
        let card_h = 0.70_f32;
        let card_cx = 0.22_f32;
        let mut card_mesh = QuadMesh::new_gd();
        card_mesh.set_size(Vector2::new(card_w, card_h));
        let mut card_mat = shader_material("hud_card.gdshader");
        card_mat.set_shader_parameter("aspect", &(card_w / card_h).to_variant());
        card_mat.set_shader_parameter("chamfer", &0.09f32.to_variant());
        card_mat.set_shader_parameter("glow_pad", &0.08f32.to_variant());
        card_mat.set_shader_parameter("bg_top", &Color::from_rgba(0.010, 0.014, 0.030, 0.44).to_variant());
        card_mat.set_shader_parameter("bg_bottom", &Color::from_rgba(0.006, 0.009, 0.022, 0.54).to_variant());
        card_mat.set_shader_parameter("accent", &Color::from_rgb(0.92, 0.96, 1.0).to_variant());
        card_mat.set_shader_parameter("accent2", &Color::from_rgb(0.92, 0.96, 1.0).to_variant());
        card_mat.set_shader_parameter("border_gain", &0.92f32.to_variant());
        let mut card = MeshInstance3D::new_alloc();
        card.set_mesh(&card_mesh);
        card.set_material_override(&card_mat);
        card.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        card.set_position(Vector3::new(card_cx, 0.0, -0.014));
        self.base_mut().add_child(&card);
        self.card_mat = Some(card_mat);

        // Glowing glass song progress bar (`hud_bar.gdshader`) along the bottom of the card.
        let (bar_w, bar_h) = (1.46_f32, 0.020_f32);
        let mut bar_quad = QuadMesh::new_gd();
        bar_quad.set_size(Vector2::new(bar_w, bar_h));
        let mut prog_mat = shader_material("hud_bar.gdshader");
        prog_mat.set_shader_parameter("aspect", &(bar_w / bar_h).to_variant());
        prog_mat.set_shader_parameter("fill", &0.0f32.to_variant());
        prog_mat.set_shader_parameter("fill_color", &Color::from_rgb(0.75, 0.92, 1.0).to_variant());
        let mut prog = MeshInstance3D::new_alloc();
        prog.set_mesh(&bar_quad);
        prog.set_material_override(&prog_mat);
        prog.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        prog.set_position(Vector3::new(card_cx, -card_h * 0.5 + 0.072, -0.006));
        self.base_mut().add_child(&prog);
        self.progress_mat = Some(prog_mat);

        // Song title headline.
        let mut title = Label3D::new_alloc();
        if let Some(font) = hud_font() {
            title.set_font(&font);
        }
        title.set_pixel_size(0.00145);
        title.set_font_size(56);
        title.set_outline_size(3);
        title.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.04, 0.65));
        title.set_horizontal_alignment(HorizontalAlignment::LEFT);
        title.set_vertical_alignment(VerticalAlignment::TOP);
        title.set_autowrap_mode(AutowrapMode::WORD_SMART);
        title.set_width(700.0);
        configure_label_3d(&mut title);
        title.set_position(Vector3::new(-0.02, 0.24, 0.0));
        self.base_mut().add_child(&title);
        self.title_label = Some(title);

        let mut label = Label3D::new_alloc();
        label.set_pixel_size(0.00145);
        label.set_font_size(36);
        label.set_outline_size(2);
        label.set_modulate(Color::from_rgb(0.84, 0.90, 1.0));
        label.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.04, 0.60));
        label.set_horizontal_alignment(HorizontalAlignment::LEFT);
        label.set_vertical_alignment(VerticalAlignment::TOP);
        label.set_autowrap_mode(AutowrapMode::WORD_SMART);
        label.set_width(700.0);
        configure_label_3d(&mut label);
        label.set_position(Vector3::new(-0.02, 0.12, 0.0));
        self.base_mut().add_child(&label);
        self.label = Some(label);

        let mut cover = Sprite3D::new_alloc();
        cover.set_position(Vector3::new(-0.31, 0.02, 0.0));
        cover.set_visible(false);
        self.base_mut().add_child(&cover);
        self.cover = Some(cover);

        // Results and the countdown go straight ahead of the player, centred comfortably at eye level.
        let at = self.world_to_local(Vector3::new(0.0, 1.68, -2.55));
        let mut me = self.to_gd().upcast::<Node3D>();
        self.results = Some(ResultsPanel::new(&mut me, at));

        let mut count = Label3D::new_alloc();
        if let Some(font) = hud_font() {
            count.set_font(&font);
        }
        count.set_pixel_size(0.004);
        count.set_font_size(164);
        count.set_outline_size(6);
        count.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.06, 0.68));
        configure_label_3d(&mut count);
        count.set_transform(self.world_to_local(Vector3::new(0.0, 1.6, -2.4)));
        count.set_visible(false);
        self.base_mut().add_child(&count);
        self.countdown_label = Some(count);

        // Checkpoint notices: high over the track, out of the way of the notes.
        let mut notice = Label3D::new_alloc();
        if let Some(font) = hud_font() {
            notice.set_font(&font);
        }
        notice.set_pixel_size(0.0022);
        notice.set_font_size(72);
        notice.set_outline_size(5);
        configure_label_3d(&mut notice);
        notice.set_transform(self.world_to_local(Vector3::new(0.0, 2.3, -3.0)));
        notice.set_visible(false);
        self.base_mut().add_child(&notice);
        self.notice = Some(notice);
    }

    /// Show `text` in the notice label for `NOTICE_TIME` seconds.
    fn show_notice(&mut self, text: &str) {
        self.notice_for = NOTICE_TIME;
        if let Some(n) = self.notice.as_mut() {
            n.set_text(text);
            n.set_modulate(Color::WHITE);
            n.set_visible(true);
        }
    }

    /// Is this run in practice mode?
    pub fn is_practice_run(&self) -> bool {
        self.practice_run && self.phase != Phase::Menu
    }

    /// Where a run starts (song s): the Start at setting, or 0.
    fn start_point(&self) -> f64 {
        let len = self.song.as_ref().map_or(0.0, |s| s.bind().length());
        let t = self.settings.start_frac as f64 * len;
        if t < 0.25 { 0.0 } else { t.min((len - 1.0).max(0.0)) }
    }

    /// Play the chart from `floor` (nothing before it comes), with `rewind` seconds of the song
    /// before it as a run-up. From the top, the usual lead-in (or the skipped intro).
    fn launch(&mut self, floor: f64, rewind: f64) {
        let practice = self.practice_run || floor > 0.0;
        let tolerance = self.practice_run.then_some(self.settings.practice_tolerance);
        let (from, lead, floor) = if floor <= 0.0 {
            let mut start = (0.0, self.lead_in.max(MIN_LEAD_IN), f64::NEG_INFINITY);
            let first = self.note_field.as_ref().and_then(|f| f.bind().first_spawn_time());
            if let Some(first) = first.filter(|_| self.settings.skip_intro) {
                if first - INTRO_KEEP > INTRO_MIN_SKIP {
                    start = (first - INTRO_KEEP, 0.0, f64::NEG_INFINITY);
                }
            }
            start
        } else {
            let from = (floor - rewind.max(0.0)).max(0.0);
            // Silence first if the run-up is too short for the first notes to fly in.
            let clock = (from - 0.3).min(floor - JUMP_LEAD);
            (from, from - clock, floor)
        };
        self.song_mut().play_from(from, lead);
        if let Some(field) = self.note_field.as_mut() {
            field.bind_mut().begin_run(floor, practice, tolerance);
        }
    }

    /// Practice: set a checkpoint (dominant hand's trigger) or take the last one away.
    fn checkpoint_input(&mut self, right: bool) {
        if !self.practice_run || self.phase != Phase::Playing {
            return;
        }
        let (t, ok) = {
            let song = self.song.as_ref().unwrap().bind();
            (song.time(), song.state() == PlayState::Playing && !song.is_failing())
        };
        if !ok {
            return;
        }
        let place = right != self.settings.left_handed;
        let (text, pitch) = if place {
            self.checkpoints.push(t);
            (format!("Checkpoint  {}", clock(t)), 1.2599)
        } else if self.checkpoints.pop().is_some() {
            ("Checkpoint removed".to_string(), 0.8909)
        } else {
            return;
        };
        self.show_notice(&text);
        if let Some(p) = self.countdown_tick.as_mut() {
            p.set_pitch_scale(pitch);
            p.play();
        }
        let amplitude = 0.5 * self.settings.haptics as f64;
        let controller = if right { self.right_controller.as_mut() } else { self.left_controller.as_mut() };
        if let Some(c) = controller {
            c.trigger_haptic_pulse("haptic", 0.0, amplitude, 0.08, 0.0);
        }
        self.update_label();
    }

    /// Practice: back to the last checkpoint (or the start) with full health.
    pub fn respawn(&mut self) {
        if !self.practice_run || !matches!(self.phase, Phase::Playing | Phase::Paused | Phase::Countdown) {
            return;
        }
        let floor = self.checkpoints.last().copied().unwrap_or_else(|| self.start_point());
        self.launch(floor, self.settings.practice_rewind as f64);
        self.set_phase(Phase::Playing);
        self.show_notice(&format!("↺  {}", clock(floor.max(0.0))));
        if let Some(p) = self.pause_sound.as_mut() {
            p.play();
        }
        self.update_label();
    }

    /// Select the first map that loads, starting at `start` and wrapping around.
    fn select_from(&mut self, start: usize) -> bool {
        let n = self.library.entries().len();
        let mut errors = Vec::new();
        for k in 0..n {
            let i = (start + k) % n;
            match self.select_map(i) {
                Ok(()) => {
                    self.message = errors.join("\n");
                    return true;
                }
                Err(e) => errors.push(format!("{}: {e}", map_library::display_name(&self.library.entries()[i].path))),
            }
        }
        self.message = if n == 0 { self.no_maps_message() } else { format!("No map could be loaded:\n{}", errors.join("\n")) };
        self.update_label();
        false
    }

    /// Load library map `i` now (its default difficulty selected). Only between songs.
    pub fn select_map(&mut self, i: usize) -> Result<(), String> {
        let path = self.library.entries().get(i).map(|e| e.path.clone()).ok_or("no such map")?;
        if self.map_path.as_deref() == Some(path.as_str()) && self.pending.is_none() {
            return Ok(());
        }
        self.pending = None;
        let result = self.song_mut().load(&path);
        self.loaded(&path, result)
    }

    /// Start loading library map `i` in the background (from the menus). Until it is ready the
    /// previous song stays selected; [`loading_map`](Self::loading_map) tells which one is coming.
    pub fn request_map(&mut self, i: usize) {
        let Some(path) = self.library.entries().get(i).map(|e| e.path.clone()) else { return };
        if self.pending.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        if self.map_path.as_deref() == Some(path.as_str()) {
            // Back to the one we have: forget whatever else was coming.
            self.pending = None;
            return;
        }
        let ticket = self.song_mut().load_async(&path);
        self.message.clear();
        self.pending = Some((path, ticket));
    }

    /// Pick up a finished background load if it is the one we're still waiting for.
    fn poll_load(&mut self) {
        let Some((ticket, result)) = self.song_mut().take_load_result() else { return };
        let Some((path, _)) = self.pending.take_if(|(_, t)| *t == ticket) else { return };
        let _ = self.loaded(&path, result);
    }

    /// A map load finished: remember it and refresh the cover/label, or record the error.
    fn loaded(&mut self, path: &str, result: Result<(), String>) -> Result<(), String> {
        match result {
            Ok(()) => {
                self.map_path = Some(path.to_string());
                self.message.clear();
                self.show_cover();
                self.update_label();
                Ok(())
            }
            Err(e) => {
                godot_warn!("[GameSession] {path}: {e}");
                self.message = format!("{}: {e}", map_library::display_name(path));
                Err(e)
            }
        }
    }

    /// Can library map `i` be deleted (it's one of the player's, not bundled with the game)?
    pub fn can_delete(&self, i: usize) -> bool {
        self.library.entries().get(i).is_some_and(|e| e.path.starts_with("user://"))
    }

    /// Delete library map `i` from disk and the library (only between songs). If it was the
    /// selected song, nothing is selected afterwards.
    pub fn delete_map(&mut self, i: usize) -> Result<(), String> {
        if !self.can_delete(i) {
            return Err("can't delete this map".into());
        }
        let path = self.library.entries()[i].path.clone();
        if self.pending.as_ref().is_some_and(|(p, _)| *p == path) {
            self.pending = None;
        }
        if self.map_path.as_deref() == Some(path.as_str()) {
            // Unloading drops any other load in flight too.
            self.pending = None;
            self.song_mut().unload();
            self.map_path = None;
            if let Some(c) = self.cover.as_mut() {
                c.set_visible(false);
            }
        }
        let real = map_library::globalize(&path);
        // Unpacked maps are folders; others are single files (e.g. a .zip).
        let removed = if std::path::Path::new(&real).is_dir() {
            std::fs::remove_dir_all(&real)
        } else {
            std::fs::remove_file(&real)
        };
        if let Err(e) = &removed {
            if e.kind() != std::io::ErrorKind::NotFound {
                godot_warn!("[GameSession] delete {real}: {e}");
                return Err(e.to_string());
            }
        }
        godot_print!("[GameSession] deleted {real}");
        self.library.remove(&path);
        self.message.clear();
        if self.library.entries().is_empty() {
            self.message = self.no_maps_message();
        }
        self.update_label();
        Ok(())
    }

    /// Select difficulty `index` of the loaded map; errors end up in the message line.
    pub fn select_difficulty(&mut self, index: usize) -> Result<(), String> {
        let r = self.song_mut().select_difficulty(index).map(|_| ());
        if let Err(e) = &r {
            self.message = e.clone();
        }
        self.update_label();
        r
    }

    /// Show the loaded map's cover art, or hide the cover if it has none.
    fn show_cover(&mut self) {
        let tex = self.song.as_ref().unwrap().bind().cover_texture();
        let cover = self.cover.as_mut().unwrap();
        match tex {
            Some(tex) => {
                let px = tex.get_width().max(tex.get_height()).max(1) as f32;
                cover.set_pixel_size(COVER_SIZE_M / px);
                cover.set_texture(&tex);
                cover.set_visible(true);
            }
            None => cover.set_visible(false),
        }
    }

    /// Play the selected difficulty from the top with the current settings and modifiers.
    pub fn start(&mut self) {
        let song = self.song.clone().unwrap();
        if song.bind().beatmap().is_none() {
            return;
        }
        self.run_mods = self.settings.modifiers;
        self.practice_run = self.settings.practice_mode;
        let options = FieldOptions { modifiers: self.run_mods, njs_override: self.settings.njs_override };
        self.lead_in = MIN_LEAD_IN;
        // The difficulty's own colours, mirrored with the chart for left-handed play.
        let map_colors = song.bind().difficulty().map(|d| if self.settings.left_handed { d.colors.swapped() } else { d.colors });
        self.set_map_colors(map_colors);
        if let Some(field) = self.note_field.as_mut() {
            let song = song.bind();
            if let (Some(map), Some(info), Some(diff)) = (song.beatmap(), song.info(), song.difficulty()) {
                let mirrored;
                let map = if self.settings.left_handed {
                    mirrored = map.mirrored();
                    &mirrored
                } else {
                    map
                };
                // Mods may rewrite the chart (new patterns, mechanics).
                let modded = crate::mods::chart_for_play(map, info.bpm);
                let map = modded.as_ref().unwrap_or(map);
                crate::mods::set_light_events(map);
                if let Some(arena) = self.arena.as_mut() {
                    arena.bind_mut().load(map);
                }
                let mut field = field.bind_mut();
                field.load(map, info.bpm, diff, options);
                self.lead_in = field.required_lead_in(MIN_LEAD_IN);
            }
        }
        let (speed, pitch) = (self.run_mods.speed as f64, self.run_mods.pitch as f64);
        self.song_mut().set_speed_pitch(speed, pitch);
        godot_print!(
            "[GameSession] start: {} | left-handed {} | practice {} | from {:.1} s",
            self.run_mods.summary(),
            self.settings.left_handed,
            self.practice_run,
            self.start_point()
        );
        self.restart();
    }

    /// The same chart again from the start (same modifiers as the run being restarted); any
    /// practice checkpoints go.
    pub fn restart(&mut self) {
        self.checkpoints.clear();
        let from = self.start_point();
        self.launch(from, self.settings.practice_rewind as f64);
        self.hide_results();
        self.set_phase(Phase::Playing);
        if let Some(arena) = self.arena.as_mut() {
            arena.bind_mut().trigger_song_start();
        }
        if let Some(p) = self.song_start_sound.as_mut() {
            p.play();
        }
        crate::mods::emit(crate::mods::Event::SongStart);
        self.update_label();
    }

    /// Stop the song and go back to the menus (the run isn't saved).
    pub fn quit_to_menu(&mut self) {
        self.song_mut().stop();
        self.set_map_colors(None);
        self.hide_results();
        self.set_phase(Phase::Menu);
        self.update_label();
    }

    /// Pause a running song (or countdown) and show the pause menu.
    pub fn pause(&mut self) {
        match self.phase {
            Phase::Playing => {
                let mut song = self.song_mut();
                if song.is_failing() || !matches!(song.state(), PlayState::LeadIn | PlayState::Playing) {
                    return;
                }
                song.set_paused(true);
                drop(song);
                if let Some(p) = self.pause_sound.as_mut() {
                    p.play();
                }
                self.set_phase(Phase::Paused);
            }
            // Still paused underneath.
            Phase::Countdown => self.set_phase(Phase::Paused),
            _ => {}
        }
    }

    /// Count back in, then carry on.
    pub fn resume(&mut self) {
        if self.phase == Phase::Paused {
            self.countdown = COUNTDOWN;
            self.last_countdown = -1;
            self.set_phase(Phase::Countdown);
        }
    }

    /// Pause when running, resume when paused.
    fn toggle_pause(&mut self) {
        match self.phase {
            Phase::Playing | Phase::Countdown => self.pause(),
            Phase::Paused => self.resume(),
            _ => {}
        }
    }

    /// Close the results panel.
    fn hide_results(&mut self) {
        self.results_for = 0.0;
        if let Some(r) = self.results.as_mut() {
            r.hide();
        }
    }

    /// High-score key of the selected difficulty.
    pub fn level_key(&self) -> Option<String> {
        let song = self.song.as_ref()?.bind();
        let diff = song.difficulty()?;
        Some(level_key(song.level_hash()?, &diff.characteristic, diff.difficulty.label()))
    }

    /// The song is over: save the run and show how it went.
    fn show_results(&mut self) {
        self.set_phase(Phase::Results);
        self.results_for = 0.0;
        let Some(field) = self.note_field.clone() else { return };
        let field = field.bind();
        let score = *field.score();
        let practice = field.is_practice();
        let mods = self.run_mods;
        let (title, difficulty) = {
            let song = self.song.as_ref().unwrap().bind();
            let title = song.info().map(|i| format!("{} — {}", i.title(), i.song_author)).unwrap_or_default();
            let diff = song.difficulty().map(|d| format!("{} {}", d.characteristic, d.display_name())).unwrap_or_default();
            (title, diff)
        };
        let key = self.level_key();
        let mut recorded = None;
        if let Some(key) = key.as_deref().filter(|_| score.counts_for_high_score() && !practice) {
            let now = Time::singleton().get_unix_time_from_system() as i64;
            let entry = ScoreEntry::from_run(&score, score.max_so_far, now, &mods);
            let rec = self.scores.record(key, &format!("{title} [{difficulty}]"), entry);
            if let Err(e) = score_store::save(&self.scores) {
                godot_warn!("[GameSession] high scores not saved: {e}");
            }
            recorded = Some(rec);
        }
        godot_print!(
            "[GameSession] results: {} {} | {} | {:.2}% {} | score {} ({}) | saved: {:?}",
            title,
            difficulty,
            if score.failed { "FAILED" } else if practice { "practice" } else { "cleared" },
            score.fraction() * 100.0,
            score.rank().label(),
            mods.apply(score.score),
            mods.summary(),
            recorded
        );
        let top = key.as_deref().map_or(&[][..], |k| self.scores.scores(k));
        let summary = RunSummary { title: &title, difficulty: &difficulty, score: &score, modifiers: &mods, practice, recorded, top };
        if !score.failed {
            let celebration = (score.full_combo() && score.good > 0) || recorded.is_some_and(|r| r.new_best);
            let player = if celebration { self.clear_fc_sound.as_mut() } else { self.clear_sound.as_mut() };
            if let Some(p) = player {
                p.play();
            }
        }
        if let Some(r) = self.results.as_mut() {
            r.show(&summary);
            r.set_hint("");
        }
    }

    /// Select the next library map (wrapping) and start it.
    fn next_map(&mut self) {
        let n = self.library.entries().len();
        if n == 0 {
            return;
        }
        let next = self.selected_map().map_or(0, |i| i + 1) % n;
        if self.select_from(next) {
            self.start();
        }
    }

    /// Switch to the map's next difficulty and restart.
    fn next_difficulty(&mut self) {
        let result = self.song_mut().next_difficulty();
        match result {
            Ok(_) => self.start(),
            Err(e) => {
                godot_warn!("[GameSession] {e}");
                self.message = e;
            }
        }
    }

    /// Debug seek by `dt` seconds (not while the fail animation runs).
    fn seek_by(&mut self, dt: f64) {
        if !matches!(self.phase, Phase::Playing | Phase::Results) {
            return;
        }
        let mut song = self.song_mut();
        let t = song.time().max(0.0) + dt;
        if song.is_failing() {
            return;
        }
        song.seek(t);
        drop(song);
        self.hide_results();
        self.set_phase(Phase::Playing);
    }

    /// Refresh the song info card (title, artist/mapper, stats) and the progress bar.
    fn update_label(&mut self) {
        let (title_text, body_text, frac) = {
            let song = self.song.as_ref().unwrap().bind();
            let mut title = String::new();
            let mut lines = Vec::new();
            let mut frac = 0.0_f32;
            if let (Some(info), Some(diff), Some(map)) = (song.info(), song.difficulty(), song.beatmap()) {
                title = info.title().to_string();
                lines.push(format!("{}  ·  {}", info.song_author, info.mapper));
                let njs = self.settings.njs_override.map_or(diff.njs, f64::from);
                lines.push(format!("{} {}   ·   {:.0} BPM   ·   NJS {:.0}", diff.characteristic, diff.display_name(), map.timing.bpm_at(song.beat()), njs));
                if self.phase != Phase::Menu {
                    let t = song.time();
                    let len = song.length();
                    if len > 0.1 {
                        frac = (t / len).clamp(0.0, 1.0) as f32;
                    }
                    let state = match (self.phase, song.state()) {
                        (Phase::Paused, _) => "  ·  PAUSED",
                        (Phase::Countdown, _) => "  ·  GET READY",
                        (_, PlayState::LeadIn) => "  ·  GET READY",
                        (_, PlayState::Finished) => "  ·  FINISHED",
                        _ => "",
                    };
                    lines.push(format!("{} / {}{state}", clock(t.max(0.0)), clock(len)));
                    if self.practice_run {
                        lines.push(match self.checkpoints.last() {
                            Some(&cp) => format!("Practice  ·  checkpoint {} ({})", clock(cp), self.checkpoints.len()),
                            None => "Practice".to_string(),
                        });
                    }
                    if !self.run_mods.is_default() {
                        lines.push(self.run_mods.summary());
                    }
                }
                let key = level_key(song.level_hash().unwrap_or_default(), &diff.characteristic, diff.difficulty.label());
                if let Some(best) = self.scores.best(&key) {
                    let fc = if best.full_combo { "  FC" } else { "" };
                    lines.push(format!("Best {}  {}  {:.1}%{fc}", group_thousands(best.score), best.rank.label(), best.fraction * 100.0));
                }
            }
            if !self.message.is_empty() {
                lines.push(self.message.clone());
            }
            (title, lines.join("\n"), frac)
        };
        if let Some(t) = self.title_label.as_mut() {
            t.set_text(&title_text);
        }
        if let Some(label) = self.label.as_mut() {
            label.set_text(&body_text);
        }
        if let Some(mat) = self.progress_mat.as_mut() {
            mat.set_shader_parameter("fill", &frac.to_variant());
            mat.set_shader_parameter("shimmer", &(if frac > 0.99 { 1.0_f32 } else { 0.0_f32 }).to_variant());
        }
    }
}

/// Format seconds as `m:ss.s`, with a leading `-` for negative times.
pub fn clock(t: f64) -> String {
    let neg = t < 0.0;
    let t = t.abs();
    format!("{}{}:{:04.1}", if neg { "-" } else { "" }, (t / 60.0) as i64, t % 60.0)
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn clock_format() {
        assert_eq!(clock(0.0), "0:00.0");
        assert_eq!(clock(75.25), "1:15.2");
        assert_eq!(clock(-1.5), "-0:01.5");
    }
}

/// A map colour as an opaque Godot colour.
fn rgb(c: MapRgb) -> Color {
    Color::from_rgb(c[0], c[1], c[2])
}
