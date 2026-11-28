//! Starts OpenXR when a runtime is available, otherwise falls back to desktop mode.
//!
//! The same code path covers Linux (WiVRn / Monado / SteamVR), Windows
//! (Meta Quest Link / SteamVR) and standalone Quest (Meta loader from
//! godot_openxr_vendors). Registered as the `XRBoot` autoload.

use godot::classes::display_server::VSyncMode;
use godot::classes::{DisplayServer, Engine, INode, Node, OpenXrInterface, Os, RenderingServer, XrServer};
use godot::prelude::*;

use crate::game::settings::default_render_scale;

/// Highest refresh rate we'll ask for. 120 Hz is experimental and expensive; 90 Hz is the
/// sweet spot on PC VR and newer headsets.
const MAX_REFRESH_HZ: f32 = 90.0;
/// Quest 2 standalone: 90 Hz too (72 Hz flickers and feels sluggish in a fast game). That leaves
/// 11.1 ms a frame, so the Quest's defaults (Low graphics, its render scale) are sized for it.
const QUEST2_REFRESH_HZ: f32 = 90.0;
/// Shader global (float): how many eye-buffer pixels thin lines treat as one pixel when they
/// clamp their on-screen width (lasers, rings, light bars, pointer); see [`line_px_scale`].
const LINE_PX_GLOBAL: &str = "line_px_scale";

#[derive(GodotClass)]
#[class(base = Node, init)]
/// Autoload that starts XR, picks the refresh rate and relays session focus/recentre events.
pub struct XrBoot {
    #[var]
    pub(crate) is_xr: bool,
    #[var]
    #[init(val = 90.0)]
    pub(crate) refresh_rate: f32,
    #[var]
    pub(crate) runtime_name: GString,
    xr: Option<Gd<OpenXrInterface>>,
    focused: bool,
    /// The session has begun, so the eye swapchains exist and the render scale is fixed.
    scale_locked: bool,
    /// The first focus re-centres the player; later ones (back from the system menu) don't.
    centred_once: bool,
    base: Base<Node>,
}

#[godot_api]
impl INode for XrBoot {
    /// Shared engine setup, then OpenXR viewport setup and session signal wiring if a runtime is up.
    fn ready(&mut self) {
        // Engine-wide setup that every scene relies on.
        crate::fonts::install_fallbacks();
        crate::audio::ensure_buses();

        let iface = XrServer::singleton()
            .find_interface("OpenXR")
            .and_then(|i| i.try_cast::<OpenXrInterface>().ok());

        let Some(xr) = iface.filter(|xr| xr.is_initialized()) else {
            godot_print!("[XrBoot] No OpenXR runtime available — running in desktop mode.");
            return;
        };

        self.is_xr = true;
        let name = xr
            .get_system_info()
            .get("XRRuntimeName")
            .map(|v| v.to_string())
            .unwrap_or_else(|| "OpenXR".to_string());
        self.runtime_name = GString::from(&name);
        let system = xr
            .get_system_info()
            .get("XRSystemName")
            .map(|v| v.to_string())
            .unwrap_or_default();
        godot_print!("[XrBoot] OpenXR initialised: {} on {system:?}", self.runtime_name);

        // The XR runtime paces frames; desktop vsync would stall it.
        DisplayServer::singleton().window_set_vsync_mode(VSyncMode::DISABLED);
        let mut vp = self.base().get_viewport().expect("root viewport");
        vp.set_use_xr(true);
        // 4× MSAA on PC VR and Quest alike, against jagged block and menu edges. On tiled
        // Adreno GPUs it stays in tile memory and fits the 90 Hz budget (`--msaa=2` to profile).
        vp.set_msaa_3d(godot::classes::viewport::Msaa::MSAA_4X);
        // Debug overrides (see cmdline.rs) for bisecting headset-only rendering bugs.
        if let Some(m) = crate::cmdline::value("--msaa").and_then(|v| v.parse::<i32>().ok()) {
            use godot::classes::viewport::Msaa;
            let msaa = match m {
                0 => Msaa::DISABLED,
                2 => Msaa::MSAA_2X,
                4 => Msaa::MSAA_4X,
                _ => Msaa::MSAA_8X,
            };
            vp.set_msaa_3d(msaa);
            godot_print!("[XrBoot] debug: msaa {m}");
        }
        if let Some(f) = crate::cmdline::value("--foveation").and_then(|v| v.parse::<i32>().ok()) {
            xr.clone().set_foveation_level(f);
            xr.clone().set_foveation_dynamic(false);
            godot_print!("[XrBoot] debug: foveation {f}");
        }

        let this = self.to_gd();
        xr.signals().session_begun().connect_other(&this, Self::on_session_begun);
        xr.signals().session_stopping().connect_other(&this, Self::on_session_stopping);
        xr.signals().session_visible().connect_other(&this, Self::on_session_visible);
        xr.signals().session_focussed().connect_other(&this, Self::on_session_focussed);
        // Long-press of the Meta/system button (or the runtime's own recentre).
        xr.signals().pose_recentered().connect_other(&this, |me: &mut Self| {
            godot_print!("[XrBoot] Runtime asked to recentre.");
            me.signals().recenter_requested().emit();
        });
        self.xr = Some(xr);
        // Apply the saved render scale now, before the session can begin: waiting for the menu
        // scene raced the session start and sometimes left the eye buffers at 1.0×.
        let demo = crate::cmdline::flag("--demo") || crate::cmdline::value("--ui-script").is_some();
        let scale = if demo { default_render_scale() } else { crate::settings_store::load().render_scale };
        self.set_render_scale(scale);
    }
}

#[godot_api]
impl XrBoot {
    /// Emitted once the XR session is running and the refresh rate is set.
    #[signal]
    fn xr_started();

    /// Picks and applies the display refresh rate, matches the physics tick to it, then emits `xr_started`.
    fn on_session_begun(&mut self) {
        let Some(mut xr) = self.xr.clone() else { return };

        let rates: Vec<f32> = xr
            .get_available_display_refresh_rates()
            .iter_shared()
            .map(|v| v.to::<f32>())
            .collect();

        let model = Os::singleton().get_model_name().to_string();
        let max = if is_quest2(&model) { QUEST2_REFRESH_HZ } else { MAX_REFRESH_HZ };
        // `--hz=72`: try another rate (performance tests).
        let max = crate::cmdline::value("--hz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(max);
        let wanted = pick_refresh_rate(&rates, max);
        if let Some(hz) = wanted {
            xr.set_display_refresh_rate(hz);
            self.refresh_rate = hz;
        } else if xr.get_display_refresh_rate() > 0.0 {
            self.refresh_rate = xr.get_display_refresh_rate();
        }

        Engine::singleton().set_physics_ticks_per_second(self.refresh_rate.round() as i32);
        self.scale_locked = true;
        let scale = xr.get_render_target_size_multiplier() as f32;
        RenderingServer::singleton().global_shader_parameter_set(LINE_PX_GLOBAL, &line_px_scale(scale).to_variant());
        godot_print!(
            "[XrBoot] Session begun at {} Hz on {model:?} (available: {:?})",
            self.refresh_rate,
            rates
        );
        self.signals().xr_started().emit();
    }

    /// Emitted when the session loses input focus (the system menu or a dialog opened on top).
    #[signal]
    pub fn focus_lost();

    /// Emitted when the player should be turned to face the track (first focus, system recentre).
    #[signal]
    pub fn recenter_requested();

    /// Whether the session currently has input focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Render the eye buffers at `scale` × the runtime's recommended size (supersampling).
    /// Only before the session begins: a change afterwards makes Godot rebuild the eye
    /// swapchains while the GPU and compositor may still be using the old ones (GPU page faults,
    /// a freeze, sometimes a crash on Quest 2), so it waits for the next launch.
    pub fn set_render_scale(&mut self, scale: f32) {
        if self.scale_locked {
            return;
        }
        let Some(xr) = self.xr.as_mut() else { return };
        let scale = effective_scale(scale);
        if (xr.get_render_target_size_multiplier() - scale).abs() > 1e-3 {
            xr.set_render_target_size_multiplier(scale);
            godot_print!("[XrBoot] Render scale {scale:.2}");
        }
    }

    /// True when `scale` isn't what the running session renders at (it applies next launch).
    pub fn render_scale_pending(&self, scale: f32) -> bool {
        match self.xr.as_ref() {
            Some(xr) if self.scale_locked => (xr.get_render_target_size_multiplier() - effective_scale(scale)).abs() > 1e-3,
            _ => false,
        }
    }

    /// Marks the session focused; the first time, asks for a recentre.
    fn on_session_focussed(&mut self) {
        self.focused = true;
        if let Some(xr) = self.xr.as_ref() {
            let size = xr.clone().upcast::<godot::classes::XrInterface>().get_render_target_size();
            godot_print!(
                "[XrBoot] Focused. Eye buffer {:.0}x{:.0} (scale {:.2})",
                size.x,
                size.y,
                xr.get_render_target_size_multiplier()
            );
        }
        if !self.centred_once {
            self.centred_once = true;
            self.signals().recenter_requested().emit();
        }
    }

    /// Visible-but-unfocused: emits `focus_lost` if focus was held.
    fn on_session_visible(&mut self) {
        // Also reached on the way up (synchronised → visible → focused); only a drop counts.
        if self.focused {
            self.focused = false;
            godot_print!("[XrBoot] Lost input focus.");
            self.signals().focus_lost().emit();
        }
    }

    /// On Android the app quits with the session (no desktop fallback there).
    fn on_session_stopping(&mut self) {
        godot_print!("[XrBoot] Session stopping.");
        if Os::singleton().has_feature("android") {
            self.base().get_tree().quit();
        }
    }
}

/// The render scale to use for setting `scale`: the `--scale` debug override wins, clamped.
fn effective_scale(scale: f32) -> f64 {
    let scale = crate::cmdline::value("--scale").and_then(|v| v.parse::<f32>().ok()).unwrap_or(scale);
    scale.clamp(0.5, 2.0) as f64
}

/// Eye-buffer pixels per "line pixel" at render `scale`. Thin lines never get narrower than
/// a few line pixels. Pinned to eye pixels (1.0) they looked identical at every resolution,
/// and got thinner on the real display as the scale rose. Pinned to the 1.0× size (`scale`)
/// supersampling would only smooth their edges. The square root splits the gain: at 1.6× they
/// are ~20% finer on the display and still drawn ~25% wider in eye pixels, so they get both
/// thinner and smoother.
fn line_px_scale(scale: f32) -> f32 {
    scale.max(0.5).sqrt()
}

/// Matches "Quest 2" / "Quest_2" / "quest2" device model names.
fn is_quest2(model: &str) -> bool {
    let m = model.to_ascii_lowercase().replace(['_', ' '], "");
    m.contains("quest2")
}

/// Highest available rate not above `max`, else the lowest one offered.
fn pick_refresh_rate(rates: &[f32], max: f32) -> Option<f32> {
    rates
        .iter()
        .copied()
        .filter(|&r| r <= max)
        .reduce(f32::max)
        .or_else(|| rates.iter().copied().reduce(f32::min))
}

#[cfg(test)]
mod tests {
    use super::{MAX_REFRESH_HZ, QUEST2_REFRESH_HZ, is_quest2, line_px_scale, pick_refresh_rate};

    #[test]
    fn line_pixels_grow_slower_than_the_render_scale() {
        assert_eq!(line_px_scale(1.0), 1.0);
        let s = line_px_scale(1.6);
        // More eye pixels per line pixel, but fewer display pixels per line pixel.
        assert!(s > 1.2 && s < 1.6);
    }

    #[test]
    fn picks_highest_allowed() {
        assert_eq!(pick_refresh_rate(&[72.0, 80.0, 90.0, 120.0], MAX_REFRESH_HZ), Some(90.0));
        assert_eq!(pick_refresh_rate(&[60.0, 72.0, 80.0, 90.0, 120.0], QUEST2_REFRESH_HZ), Some(90.0));
    }

    #[test]
    fn falls_back_to_lowest_when_all_too_high() {
        assert_eq!(pick_refresh_rate(&[120.0, 144.0], MAX_REFRESH_HZ), Some(120.0));
    }

    #[test]
    fn none_when_empty() {
        assert_eq!(pick_refresh_rate(&[], MAX_REFRESH_HZ), None);
    }

    #[test]
    fn recognises_quest2() {
        assert!(is_quest2("Quest 2"));
        assert!(is_quest2("Quest_2"));
        assert!(!is_quest2("Quest 3"));
        assert!(!is_quest2("Quest Pro"));
    }
}
