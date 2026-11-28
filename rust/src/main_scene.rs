//! Play scene (M6): XR rig with two sabers (controllers **or** bare hands), the note field,
//! the game session and the VR menus. Blade-vs-blade clashes buzz and flash (silently).
//!
//! In desktop mode (no headset) you get a mouse-look camera with the sabers in view:
//! right-drag looks around, left-drag swings the right saber. Pass `-- --demo` to let the
//! autoplayer cut the notes (handy for headless checks via `--write-movie`); add `--no-dodge`
//! and it stands still in front of the walls.

use godot::classes::environment::{AmbientSource, BgMode, FogMode, GlowBlendMode, ReflectionSource, ToneMapper};
use godot::classes::{
    AudioStreamPlayer, Environment, INode3D, InputEvent, InputEventMouseMotion, Label3D, MeshInstance3D,
    Node3D, Os, SphereMesh, WorldEnvironment, XrCamera3D, XrController3D, XrOrigin3D, XrPositionalTracker, XrServer,
};
use godot::global::MouseButtonMask;
use godot::prelude::*;

use crate::arena::Arena;
use crate::audio;
use crate::autoplay::{AutoPlayer, HEAD_STAND};
use crate::cmdline;
use crate::game_session::{GameSession, Phase};
use crate::gameplay::geom::closest_segments;
use crate::note_field::NoteField;
use crate::saber_hand::SaberHand;
use crate::xr_boot::XrBoot;

const MOUSE_SENSITIVITY: f32 = 0.004;
/// While two blades stay in contact, buzz again this often (seconds).
const CLASH_REPEAT: f64 = 0.1;
/// Wait this long after a recentre request before reading the head pose, so it has settled.
const RECENTER_DELAY: f64 = 0.3;
/// Nodes in this group get `on_recentered()` called after the player was turned to the track.
pub const RECENTER_GROUP: &str = "recenter_listeners";
/// The node in this group (the main scene) recentres on `request_recenter()`.
pub const RECENTER_REQUEST_GROUP: &str = "recenter_request";

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct JelloMain {
    xr_boot: Option<Gd<XrBoot>>,
    camera: Option<Gd<XrCamera3D>>,
    origin: Option<Gd<XrOrigin3D>>,
    /// Recentre once the clock passes this time (and the head is tracked).
    recenter_at: Option<f64>,
    /// [left, right]
    hands: Vec<Gd<SaberHand>>,
    clash_timer: Option<f64>,
    status: Option<Gd<Label3D>>,
    mouse_look: Vector2,
    swing: Vector2,
    demo: bool,
    time: f64,
    session: Option<Gd<GameSession>>,
    arena: Option<Gd<Arena>>,
    note_field: Option<Gd<NoteField>>,
    /// Atmospheric cathedral hall ambient pad (ducks cleanly when a preview or song plays).
    ambience: Option<Gd<AudioStreamPlayer>>,
    ambience_gain: f32,
    /// Whether the arena is shown (`None` until the first frame decides).
    scenery: Option<bool>,
    /// [`crate::mods::generation`] the scenery was last shown for (mods can hide parts of it).
    mods_gen: u64,
    /// Temporary tiny container attached to the camera to pre-compile Vulkan pipelines on startup.
    warmup: Option<Gd<Node3D>>,
    warmup_frames: u8,
    /// `--perf`: (frames, summed CPU ms, summed GPU ms, worst GPU ms) since the last report.
    perf: (u32, f64, f64, f64),
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for JelloMain {
    /// Sets up the environment, XR rig, ambience and settings, then runs the mods.
    fn ready(&mut self) {
        // Run after the hands and sabers so contact tests see this frame's poses.
        self.base_mut().set_process_priority(10);
        self.base_mut().add_to_group(RECENTER_REQUEST_GROUP);
        self.setup_environment();

        let base = self.base().clone();
        self.xr_boot = Some(base.get_node_as::<XrBoot>("/root/XRBoot"));
        self.camera = Some(base.get_node_as::<XrCamera3D>("XROrigin3D/XRCamera3D"));
        self.origin = Some(base.get_node_as::<XrOrigin3D>("XROrigin3D"));
        if let Some(boot) = self.xr_boot.as_ref() {
            boot.signals().recenter_requested().connect_other(&self.to_gd(), |me: &mut Self| me.request_recenter());
            // The session may already have focused before this scene loaded.
            if boot.bind().is_focused() {
                self.request_recenter();
            }
        }
        self.status = Some(base.get_node_as::<Label3D>("Status"));
        self.session = Some(base.get_node_as::<GameSession>("GameSession"));
        self.arena = base.try_get_node_as::<Arena>("Arena");
        self.note_field = base.try_get_node_as::<NoteField>("NoteField");

        audio::ensure_buses();
        let mut amb = AudioStreamPlayer::new_alloc();
        amb.set_name("HallAmbience");
        amb.set_bus(audio::AMBIENCE_BUS);
        amb.set_stream(&audio::menu_ambience_loop());
        amb.set_volume_db(-80.0);
        self.base_mut().add_child(&amb);
        amb.play();
        self.ambience = Some(amb);

        // Saber colours and offsets come from the settings (MenuSystem).
        for path in ["XROrigin3D/LeftSaberHand", "XROrigin3D/RightSaberHand"] {
            self.hands.push(base.get_node_as::<SaberHand>(path));
        }

        for (controller, hand) in [("XROrigin3D/LeftHand", 0), ("XROrigin3D/RightHand", 1)] {
            let controller = base.get_node_as::<XrController3D>(controller);
            let mut target = self.hands[hand].clone();
            controller.signals().button_pressed().connect(move |name: GString| {
                if name == "trigger_click" {
                    target.bind_mut().pulse(0.6, 0.12);
                }
            });
        }

        self.demo = cmdline::flag("--demo");

        if !self.is_xr() {
            self.setup_desktop_mode();
        }
        self.start_shader_warmup();
        // The environment exists now: run the mods before anything can start a song.
        if let Some(mut mods) = base.try_get_node_as::<crate::mods::host::ModHost>("Mods") {
            mods.bind_mut().start();
        }
    }

    /// Per frame: shader warm-up, saber clash, recentering, scenery/ambience and debug output.
    fn process(&mut self, delta: f64) {
        self.time += delta;
        if self.warmup_frames > 0 {
            self.warmup_frames -= 1;
            if self.warmup_frames == 0 {
                if let Some(mut w) = self.warmup.take() {
                    w.queue_free();
                }
            }
        }
        if !self.is_xr() && (!self.demo || cmdline::value("--showcase").is_some()) {
            self.drive_desktop_sabers();
        }
        self.detect_clash();
        if self.recenter_at.is_some_and(|t| self.time >= t) && (!self.is_xr() || self.recenter()) {
            self.recenter_at = None;
        }
        if self.is_xr() {
            self.update_status();
        }
        let (phase, previewing) = match self.session.as_ref() {
            Some(s) => {
                let s = s.bind();
                (s.phase(), s.is_previewing())
            }
            None => (Phase::Menu, false),
        };
        let in_song = phase != Phase::Menu;
        let mods_gen = crate::mods::generation();
        if self.scenery != Some(in_song) || self.mods_gen != mods_gen {
            self.mods_gen = mods_gen;
            self.show_scenery(in_song);
        }
        self.update_ambience(phase, previewing, delta as f32);
        if cmdline::flag("--diag") && (self.time % 2.0) < delta {
            self.print_diag();
        }
        if cmdline::flag("--perf") {
            self.measure_perf(delta);
        }
        if self.is_xr() && cmdline::flag("--park-sabers") {
            self.park_sabers();
        }
    }

    /// Desktop only: right-drag turns the view.
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if self.is_xr() {
            return;
        }
        let Ok(motion) = event.try_cast::<InputEventMouseMotion>() else { return };
        let buttons = motion.get_button_mask();
        if buttons.is_set(MouseButtonMask::RIGHT) {
            self.mouse_look += motion.get_relative() * MOUSE_SENSITIVITY;
            self.mouse_look.y = self.mouse_look.y.clamp(-1.4, 1.4);
            let rot = Vector3::new(-self.mouse_look.y, -self.mouse_look.x, 0.0);
            if let Some(cam) = self.camera.as_mut() {
                cam.set_rotation(rot);
            }
        } else if buttons.is_set(MouseButtonMask::LEFT) {
            self.swing += motion.get_relative() * MOUSE_SENSITIVITY * 2.0;
            self.swing = self.swing.clamp(Vector2::splat(-1.5), Vector2::splat(1.5));
        }
    }
}

#[godot_api]
impl JelloMain {
    /// Turn the play space so the player faces the track, standing on its centre line.
    /// Done a moment later, once the head pose is valid. (Called from XrBoot's signals, so it
    /// must not bind XrBoot.)
    #[func]
    pub fn request_recenter(&mut self) {
        self.recenter_at = Some(self.time + RECENTER_DELAY);
    }
}

impl JelloMain {
    /// Rotate (about Y) and shift the XR origin so the head ends up at x = z = 0, looking
    /// down -Z. Everything tracked (head, hands, controllers) is a child of the origin, so it
    /// all moves together. Returns false if the head isn't tracked yet (try again later).
    fn recenter(&mut self) -> bool {
        let tracked = XrServer::singleton()
            .get_tracker("head")
            .and_then(|t| t.try_cast::<XrPositionalTracker>().ok())
            .and_then(|t| t.get_pose("default"))
            .is_some_and(|p| p.get_has_tracking_data());
        let (Some(camera), Some(mut origin)) = (self.camera.clone(), self.origin.clone()) else { return true };
        if !tracked {
            return false;
        }
        // The head pose relative to the origin (what the runtime reports).
        let head = camera.get_transform();
        let Some(yaw) = head_yaw(head.basis) else { return false };
        let p = head.origin;
        let rot = Transform3D::new(Basis::from_axis_angle(Vector3::UP, -yaw), Vector3::ZERO);
        let shift = Transform3D::new(Basis::IDENTITY, Vector3::new(-p.x, 0.0, -p.z));
        origin.set_global_transform(rot * shift);
        godot_print!("[JelloMain] Recentred: turned {:.0}°, moved {:.2} m", yaw.to_degrees(), Vector2::new(p.x, p.z).length());
        for hand in self.hands.iter_mut() {
            if let Some(mut s) = hand.bind().saber() {
                s.bind_mut().reset_trail();
            }
        }
        self.base().get_tree().call_group(RECENTER_GROUP, "on_recentered", &[]);
        true
    }

    /// Keep the cathedral hall and glass track visible as a moody, dimmed lounge behind the
    /// triple-monitor menus, and swell them to full concert intensity when a song starts.
    /// In-song HUD / notes only show during a song.
    fn show_scenery(&mut self, in_song: bool) {
        self.scenery = Some(in_song);
        let base = self.base().clone();
        for name in ["Lane", "Arena"] {
            if let Some(mut n) = base.try_get_node_as::<Node3D>(name) {
                n.set_visible(true);
            }
        }
        for name in ["NoteField", "GameSession"] {
            if let Some(mut n) = base.try_get_node_as::<Node3D>(name) {
                n.set_visible(in_song);
            }
        }
        if let Some(arena) = self.arena.as_mut() {
            arena.bind_mut().set_menu_mode(!in_song);
        }
        // Desktop help line shows in the menus (or with --diag), staying out of the way during songs.
        let status_on = (!self.is_xr() && !in_song) || cmdline::flag("--diag");
        if let Some(s) = self.status.as_mut() {
            s.set_visible(status_on);
        }
        if let Some(mut env) = base.get_node_as::<WorldEnvironment>("WorldEnvironment").get_environment() {
            // Fog is handled directly in shaders; WorldEnvironment exponential fog triggers a
            // costly full-screen pass on Quest's tiled GPU.
            env.set_fog_enabled(false);
        }
        // Mods can hide parts of it (`scene.hide("arena")`).
        for (name, path) in crate::mods::HIDEABLE {
            if crate::mods::is_hidden(name) {
                if let Some(mut n) = base.try_get_node_as::<Node3D>(path) {
                    n.set_visible(false);
                }
            } else if !["Arena", "Lane"].contains(&path) {
                // Parts inside the arena come back when a mod stops hiding them.
                if let Some(mut n) = base.try_get_node_as::<Node3D>(path) {
                    n.set_visible(true);
                }
            }
        }
        // `--hide=Lane,Arena/Dust`: leave some of the scene out (performance tests).
        if let Some(list) = cmdline::value("--hide") {
            for path in list.split(',').filter(|p| !p.is_empty()) {
                if let Some(mut n) = base.try_get_node_as::<Node3D>(path) {
                    n.set_visible(false);
                }
            }
        }
    }

    /// Smoothly duck the cathedral hall ambient drone under song previews and active songs.
    fn update_ambience(&mut self, phase: Phase, previewing: bool, dt: f32) {
        let target = match phase {
            Phase::Playing | Phase::Countdown => 0.0,
            Phase::Menu if previewing => 0.14,
            Phase::Menu | Phase::Paused | Phase::Results => 1.0,
        };
        let rate = if target < self.ambience_gain { 4.5 } else { 1.4 };
        self.ambience_gain += (target - self.ambience_gain) * (rate * dt).min(1.0);
        if let Some(amb) = self.ambience.as_mut() {
            if self.ambience_gain > 0.005 {
                let db = -16.5 + 20.0 * self.ambience_gain.log10();
                amb.set_volume_db(db);
                if !amb.is_playing() {
                    amb.play();
                }
            } else if amb.is_playing() {
                amb.stop();
            }
        }
    }

    /// `--park-sabers`: hold both sabers up in front of the headset, crossing the view (checks
    /// how the blades and their glow draw over the menus without anyone holding the controllers).
    fn park_sabers(&mut self) {
        let Some(cam) = self.camera.as_ref().map(|c| c.get_global_transform()) else { return };
        for (i, hand) in self.hands.iter_mut().enumerate() {
            let x = if i == 0 { -0.12 } else { 0.12 };
            let tilt = if i == 0 { 0.5 } else { -0.5 };
            let local = Transform3D::new(
                Basis::from_axis_angle(Vector3::BACK, tilt) * Basis::from_axis_angle(Vector3::RIGHT, 1.2),
                Vector3::new(x, -0.35, -0.45),
            );
            hand.bind_mut().manual = true;
            hand.set_visible(true);
            hand.set_global_transform(cam * local);
        }
    }

    /// `--perf`: the main viewport's own render times (CPU and GPU timestamps, so other apps
    /// sharing the GPU don't count), averaged and printed every 2 s.
    fn measure_perf(&mut self, delta: f64) {
        let Some(vp) = self.base().get_viewport() else { return };
        let rid = vp.get_viewport_rid();
        let mut rs = godot::classes::RenderingServer::singleton();
        if self.perf.0 == 0 && self.perf.1 == 0.0 {
            rs.viewport_set_measure_render_time(rid, true);
        }
        let (cpu, gpu) = (rs.viewport_get_measured_render_time_cpu(rid), rs.viewport_get_measured_render_time_gpu(rid));
        self.perf.0 += 1;
        self.perf.1 += cpu;
        self.perf.2 += gpu;
        self.perf.3 = self.perf.3.max(gpu);
        if (self.time % 2.0) < delta && self.perf.0 > 10 {
            let n = self.perf.0 as f64;
            let fps = godot::classes::Engine::singleton().get_frames_per_second();
            godot_print!(
                "[perf] {fps:.0} fps | render CPU {:.2} ms | GPU {:.2} ms avg, {:.2} worst",
                self.perf.1 / n,
                self.perf.2 / n,
                self.perf.3
            );
            self.perf = (0, 1e-9, 0.0, 0.0);
        }
    }

    /// `--diag`: what the camera sees, every 2 s (for headset-only rendering bugs).
    fn print_diag(&self) {
        let Some(cam) = self.camera.as_ref() else { return };
        let vp = self.base().get_viewport().expect("viewport");
        let env = self.base().get_node_as::<WorldEnvironment>("WorldEnvironment").get_environment();
        let cur = vp.get_camera_3d().map(|c| c.get_path().to_string()).unwrap_or_default();
        godot_print!(
            "[diag] cam {:?} near {} far {} current {cur:?} | vp xr {} size {:?} | fog {:?} bg {:?}",
            cam.get_global_transform(),
            cam.get_near(),
            cam.get_far(),
            vp.is_using_xr(),
            vp.get_visible_rect().size,
            env.as_ref().map(|e| (e.is_fog_enabled(), e.get_fog_density(), e.get_fog_light_color())),
            env.as_ref().map(|e| e.get_background()),
        );
    }

    /// Running with a headset (not the desktop fallback)?
    fn is_xr(&self) -> bool {
        self.xr_boot.as_ref().is_some_and(|b| b.bind().is_xr)
    }

    /// Saber-vs-saber contact → haptics, blade flash and sparks (no sound).
    fn detect_clash(&mut self) {
        struct Blade {
            base: Vector3,
            tip: Vector3,
            radius: f32,
        }
        let blades: Vec<Option<Blade>> = self
            .hands
            .iter()
            .map(|h| {
                let saber = h.bind().saber()?;
                if !saber.is_visible_in_tree() {
                    return None;
                }
                let s = saber.bind();
                Some(Blade { base: s.blade_base(), tip: s.blade_tip(), radius: s.blade_radius() })
            })
            .collect();

        let contact = match (&blades[0], &blades[1]) {
            (Some(l), Some(r)) => {
                let (s, t, d2) = closest_segments(l.base, l.tip, r.base, r.tip);
                if d2.sqrt() < l.radius + r.radius + 0.015 {
                    let pl = l.base + (l.tip - l.base) * s;
                    let pr = r.base + (r.tip - r.base) * t;
                    Some((pl + pr) * 0.5)
                } else {
                    None
                }
            }
            _ => None,
        };
        let (buzz, initial) = match (contact.is_some(), self.clash_timer) {
            (false, _) => {
                self.clash_timer = None;
                (None, false)
            }
            (true, None) => {
                self.clash_timer = Some(self.time);
                (Some(0.85), true)
            }
            (true, Some(last)) if self.time - last >= CLASH_REPEAT => {
                self.clash_timer = Some(self.time);
                (Some(0.35), false)
            }
            _ => (None, false),
        };
        if let (Some(amp), Some(pos)) = (buzz, contact) {
            for hand in self.hands.iter_mut() {
                hand.bind_mut().pulse(amp, 0.05);
                if let Some(mut s) = hand.bind().saber() {
                    s.bind_mut().flash(amp as f32);
                }
            }
            if let Some(field) = self.note_field.as_mut() {
                field.bind_mut().on_saber_clash(pos, amp as f32, initial);
            }
        }
    }

    /// Refresh the status line (XR runtime, refresh rate).
    fn update_status(&mut self) {
        let (runtime, hz) = {
            let boot = self.xr_boot.as_ref().unwrap().bind();
            (boot.runtime_name.clone(), boot.refresh_rate)
        };
        let src = |i: usize| self.hands[i].bind().source();
        let hint = if self.hands.iter().any(|h| h.bind().source() == crate::saber_hand::PoseSource::Hand) {
            "Menus: point and pinch.  Songs: make a fist and cut.  The system menu pauses"
        } else {
            "Trigger or blade tap: menu buttons   Menu button: pause"
        };
        let text = format!(
            "FOSSaber\n{runtime} @ {hz:.0} Hz   L: {}   R: {}\n{hint}",
            src(0).label(),
            src(1).label(),
        );
        if let Some(status) = self.status.as_mut() {
            status.set_text(&text);
        }
    }

    /// No headset: place the status text and camera, park the sabers, start the bot in demo mode.
    fn setup_desktop_mode(&mut self) {
        if let Some(status) = self.status.as_mut() {
            status.set_position(Vector3::new(0.0, 3.65, -4.5));
            status.set_font_size(46);
            status.set_modulate(Color::from_rgba(0.82, 0.88, 1.0, 0.72));
            status.set_text(
                "FOSSaber   Desktop mode (no XR runtime)\nRight-drag: look  Left-drag: swing  Click: menus  (--demo: autoplay)\nSpace/Esc: pause  N: next map  D: difficulty  R: restart  ←/→: seek",
            );
        }
        let mut camera = self.camera.clone().unwrap();
        camera.set_position(Vector3::new(0.0, 1.7, 0.0));
        // Park the sabers in front of the camera so they're visible.
        for hand in self.hands.iter_mut() {
            hand.bind_mut().manual = true;
            hand.set_visible(true);
            hand.reparent_ex(&camera).keep_global_transform(false).done();
        }
        self.drive_desktop_sabers();
        if self.demo {
            // Watch from behind the player so the hit zone is in frame.
            camera.set_position(Vector3::new(0.0, 2.1, 1.8));
            camera.set_rotation(Vector3::new(-14.0_f32.to_radians(), 0.0, 0.0));
            let mut field = self.base().get_node_as::<NoteField>("NoteField");
            // A stand-in head (a small ball) for the bot to keep out of the walls.
            let mut head = MeshInstance3D::new_alloc();
            head.set_name("DemoHead");
            let mut ball = SphereMesh::new_gd();
            ball.set_radius(0.1);
            ball.set_height(0.2);
            head.set_mesh(&ball);
            head.set_position(HEAD_STAND);
            self.base_mut().add_child(&head);
            let head = head.upcast::<Node3D>();
            field.bind_mut().track_head(head.clone());
            // `--no-bot`: nobody swings, so the notes fly by whole (close-up looks of the blocks).
            if !cmdline::flag("--no-bot") {
                let mut bot = AutoPlayer::new_alloc();
                bot.set_name("AutoPlayer");
                bot.bind_mut().set_field(field);
                bot.bind_mut().set_head(head);
                bot.bind_mut().set_no_dodge(cmdline::flag("--no-dodge"));
                self.base_mut().add_child(&bot);
            }
        }
        // `--view=x,y,z,yaw,pitch` (metres, degrees): put the camera somewhere else, for
        // screenshots of the arena from any angle.
        if let Some(v) = cmdline::value("--view") {
            let n: Vec<f32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            if n.len() == 5 {
                camera.set_position(Vector3::new(n[0], n[1], n[2]));
                camera.set_rotation(Vector3::new(n[4].to_radians(), n[3].to_radians(), 0.0));
                self.mouse_look = Vector2::new(-n[3].to_radians(), -n[4].to_radians());
            }
        }
    }

    /// Desktop: pose the sabers from showcase args, the autoplay bot or the mouse.
    fn drive_desktop_sabers(&mut self) {
        // `--showcase=<yaw>`: both sabers held still, flat side on, one above the other and
        // turned `yaw` degrees (0 = side on; also right-drag the view), for close-up looks at
        // the saber styles.
        if let Some(yaw) = cmdline::value("--showcase").map(|v| v.parse::<f32>().unwrap_or(0.0)) {
            for (i, hand) in self.hands.iter_mut().enumerate() {
                let y = if i == 0 { -0.32 } else { 0.0 };
                // Local −Z (the blade) to the right, +X (the flat) toward the camera.
                let basis = Basis::from_axis_angle(Vector3::UP, (yaw - 90.0).to_radians() + self.swing.x)
                    * Basis::from_axis_angle(Vector3::BACK, self.swing.y);
                hand.set_transform(Transform3D::new(basis, Vector3::new(-0.45, y + 0.1, -1.1)));
            }
            return;
        }
        for (i, hand) in self.hands.iter_mut().enumerate() {
            let x = if i == 0 { -0.25 } else { 0.25 };
            let (mut pitch, mut yaw) = (30.0_f32.to_radians(), 0.0);
            if i == 1 {
                pitch -= self.swing.y;
                yaw -= self.swing.x;
            }
            hand.set_position(Vector3::new(x, -0.35, -0.6));
            hand.set_rotation(Vector3::new(pitch, yaw, 0.0));
        }
    }

    /// A black void with a little fog (so things far down the track come out of the dark) and
    /// soft bloom. The arena tints the fog and ambient light with the show every frame; these
    /// are the starting values.
    fn setup_environment(&mut self) {
        godot::classes::RenderingServer::singleton().set_default_clear_color(Color::BLACK);
        let mut env = Environment::new_gd();
        // CLEAR_COLOR lets Vulkan use hardware LOAD_OP_CLEAR instead of drawing a full-screen
        // background quad (saves ~2.4 ms/frame on Quest 2 at 1.25×).
        env.set_background(BgMode::CLEAR_COLOR);
        env.set_bg_color(Color::BLACK);
        env.set_ambient_source(AmbientSource::COLOR);
        env.set_ambient_light_color(Color::from_rgb(0.005, 0.006, 0.010));
        env.set_ambient_light_energy(1.0);
        // Nothing around to reflect: glossy things show only the lights' highlights.
        env.set_reflection_source(ReflectionSource::BG);

        env.set_fog_enabled(false);
        env.set_fog_mode(FogMode::EXPONENTIAL);
        env.set_fog_light_color(Color::from_rgb(0.001, 0.0012, 0.0022));
        env.set_fog_light_energy(1.0);
        env.set_fog_density(0.02);
        env.set_fog_sky_affect(0.0);

        env.set_glow_enabled(true);
        env.set_glow_intensity(0.45);
        env.set_glow_strength(0.95);
        env.set_glow_bloom(0.01);
        env.set_glow_blend_mode(GlowBlendMode::SOFTLIGHT);
        env.set_glow_hdr_bleed_threshold(1.15);
        for (level, on) in [(0, false), (1, true), (2, true), (3, true), (4, true), (5, true)] {
            env.set_glow_level(level, if on { 1.0 } else { 0.0 });
        }
        let android = Os::singleton().has_feature("android");
        env.set_tonemapper(match cmdline::value("--tonemap").as_deref() {
            // `--tonemap=linear|filmic|aces|agx`: performance and look tests.
            Some("linear") => ToneMapper::LINEAR,
            Some("filmic") => ToneMapper::FILMIC,
            Some("aces") => ToneMapper::ACES,
            Some("agx") => ToneMapper::AGX,
            // FILMIC keeps smooth HDR highlight rolloff at the same ~1.7 ms cost as LINEAR on
            // Quest 2 (saving ~0.67 ms vs AGX's 102 ins/px pass).
            _ if android => ToneMapper::FILMIC,
            _ => ToneMapper::AGX,
        });
        env.set_tonemap_exposure(1.0);
        // Screen bloom is a separate full-resolution pass that the Quest's tiled GPU can't afford
        // (about 4 ms a frame at 1.0×, far more when supersampling). The blades and lasers carry
        // their own glow, so standalone goes without it.
        if android {
            env.set_glow_enabled(false);
        }
        self.base()
            .get_node_as::<WorldEnvironment>("WorldEnvironment")
            .set_environment(&env);
    }

    /// Render every gameplay shader/vertex-layout at sub-pixel scale directly in front of the
    /// camera for a few frames at startup so Vulkan compiles pipelines before a song starts.
    fn start_shader_warmup(&mut self) {
        let Some(mut cam) = self.camera.clone() else { return };
        let mut root = Node3D::new_alloc();
        root.set_name("ShaderWarmup");
        // Directly in front of the eye at sub-pixel scale so it stays inside the frustum without
        // ever being visible.
        root.set_position(Vector3::new(0.0, 0.0, -1.0));
        root.set_scale(Vector3::splat(0.0001));

        let base = self.base().clone();
        if let Some(field) = base.try_get_node_as::<NoteField>("NoteField") {
            field.bind().populate_warmup(&mut root);
        }
        // Also warm up the saber trail TRIANGLE_STRIP (VERTEX+UV) and track shader.
        use godot::classes::geometry_instance_3d::ShadowCastingSetting;
        use godot::classes::mesh::{ArrayType, PrimitiveType};
        use godot::classes::{ArrayMesh, BoxMesh, Material};
        if let Some(lane) = base.try_get_node_as::<MeshInstance3D>("Lane") {
            if let Some(mat) = lane.get_surface_override_material(0) {
                let mut n = MeshInstance3D::new_alloc();
                n.set_mesh(&BoxMesh::new_gd());
                n.set_material_override(&mat);
                n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
                root.add_child(&n);
            }
        }
        // The arena's hall, floor, lasers, dust, mist, haze and rings.
        if let Some(arena) = self.arena.as_mut() {
            arena.bind_mut().populate_warmup(&mut root);
        }
        for path in ["Arena/Hall", "Arena/Floor"] {
            let Some(src) = base.try_get_node_as::<MeshInstance3D>(path) else { continue };
            let (Some(mesh), Some(mat)) = (src.get_mesh(), src.get_material_override()) else { continue };
            let mut n = MeshInstance3D::new_alloc();
            n.set_mesh(&mesh);
            n.set_material_override(&mat);
            n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            root.add_child(&n);
        }
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        let vs = [Vector3::ZERO, Vector3::new(0.01, 0.0, 0.0), Vector3::new(0.0, 0.01, 0.0), Vector3::new(0.01, 0.01, 0.0)];
        let uvs = [Vector2::ZERO, Vector2::new(0.0, 1.0), Vector2::new(1.0, 0.0), Vector2::ONE];
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(vs.as_slice()).to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(uvs.as_slice()).to_variant());
        let mut strip = ArrayMesh::new_gd();
        strip.add_surface_from_arrays(PrimitiveType::TRIANGLE_STRIP, &arrays);
        let mut trail_n = MeshInstance3D::new_alloc();
        trail_n.set_mesh(&strip);
        let trail_mat: Gd<Material> = crate::mesh_build::shader_material("saber_trail.gdshader").upcast();
        trail_n.set_material_override(&trail_mat);
        trail_n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&trail_n);

        // Warm up VR pointer laser and reticle shaders.
        {
            let mut cyl = godot::classes::CylinderMesh::new_gd();
            cyl.set_radial_segments(8);
            cyl.set_rings(1);
            cyl.set_cap_top(false);
            cyl.set_cap_bottom(false);
            let mut pl = MeshInstance3D::new_alloc();
            pl.set_mesh(&cyl);
            pl.set_material_override(&crate::mesh_build::shader_material("pointer_laser.gdshader"));
            pl.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            root.add_child(&pl);

            let mut pd = MeshInstance3D::new_alloc();
            pd.set_mesh(&godot::classes::QuadMesh::new_gd());
            pd.set_material_override(&crate::mesh_build::shader_material("pointer_dot.gdshader"));
            pd.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            root.add_child(&pd);

            // Warm up holographic HUD cards, glowing HUD bars, and panel ambient halos.
            let quad = godot::classes::QuadMesh::new_gd();
            for shader in ["hud_card.gdshader", "hud_bar.gdshader", "panel_halo.gdshader"] {
                let mut n = MeshInstance3D::new_alloc();
                n.set_mesh(&quad);
                n.set_material_override(&crate::mesh_build::shader_material(shader));
                n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
                root.add_child(&n);
            }
        }

        cam.add_child(&root);
        self.warmup = Some(root);
        self.warmup_frames = 3;
    }

}

/// Yaw (radians, about +Y) of a camera basis looking down its -Z; `None` when looking
/// almost straight up or down.
fn head_yaw(basis: Basis) -> Option<f32> {
    let fwd = -basis.col_c();
    let flat = Vector2::new(fwd.x, fwd.z);
    if flat.length() < 0.2 {
        return None;
    }
    // Rotating -Z by `yaw` about +Y gives (-sin yaw, 0, -cos yaw).
    Some((-fwd.x).atan2(-fwd.z))
}

#[cfg(test)]
mod tests {
    use super::head_yaw;
    use godot::builtin::{Basis, Vector3};

    #[test]
    fn yaw_round_trips() {
        for deg in [-170.0_f32, -90.0, -30.0, 0.0, 45.0, 135.0, 180.0] {
            let b = Basis::from_axis_angle(Vector3::UP, deg.to_radians()) * Basis::from_axis_angle(Vector3::RIGHT, -0.3);
            let yaw = head_yaw(b).unwrap();
            let back = Basis::from_axis_angle(Vector3::UP, -yaw) * b;
            let fwd = -back.col_c();
            assert!(fwd.x.abs() < 1e-4 && fwd.z < 0.0, "{deg}: {fwd:?}");
        }
    }

    #[test]
    fn looking_straight_down_is_rejected() {
        assert!(head_yaw(Basis::from_axis_angle(Vector3::RIGHT, -1.55)).is_none());
    }
}
