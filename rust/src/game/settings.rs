//! Player settings (M6), kept as JSON in `user://settings.json`.
//!
//! Every value is clamped to a sane range when it's set or loaded, so a hand-edited or old file
//! can't break the game. File access lives with the engine code (`settings_store`).

use serde_json::{json, Value};

use super::modifiers::{rate_label, snap_rate, Modifiers, RATE_RANGE, RATE_STEP};

/// Written to the file's `version` field.
const FORMAT_VERSION: i64 = 1;

/// The note grid is laid out for this player height (m).
pub const REFERENCE_HEIGHT: f32 = 1.8;
/// Allowed player height (m).
pub const HEIGHT_RANGE: (f32, f32) = (1.2, 2.2);
/// Eyes sit about this far below the top of the head.
pub const EYE_TO_TOP: f32 = 0.1;

/// (name, left colour, right colour) as linear-ish sRGB triples.
pub type Scheme = (&'static str, [f32; 3], [f32; 3]);
/// Preset colour schemes, in menu order.
pub const COLOR_SCHEMES: [Scheme; 6] = [
    ("Classic (red / blue)", [1.0, 0.15, 0.25], [0.15, 0.45, 1.0]),
    ("Lime / Grape", [0.45, 1.0, 0.15], [0.6, 0.2, 1.0]),
    ("Orange / Teal", [1.0, 0.5, 0.05], [0.05, 0.85, 0.8]),
    ("Pink / Mint", [1.0, 0.3, 0.7], [0.3, 1.0, 0.6]),
    ("Gold / Ice", [1.0, 0.8, 0.15], [0.55, 0.85, 1.0]),
    // Blue/orange is the pair most colour-blind players can still tell apart.
    ("High contrast", [1.0, 0.55, 0.0], [0.0, 0.35, 1.0]),
];

/// `color_scheme` past the presets: the player's own two colours.
pub const CUSTOM_SCHEME: usize = COLOR_SCHEMES.len();

/// What the player swings. Every style has the same reach (the hit detection doesn't change);
/// only the look does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaberStyle {
    #[default]
    Saber,
    Katana,
    ChefKnife,
    Cleaver,
    Baguette,
    Fish,
}

impl SaberStyle {
    /// Every style, in menu order.
    pub const ALL: [SaberStyle; 6] =
        [SaberStyle::Saber, SaberStyle::Katana, SaberStyle::ChefKnife, SaberStyle::Cleaver, SaberStyle::Baguette, SaberStyle::Fish];

    /// Menu label.
    pub fn name(self) -> &'static str {
        match self {
            SaberStyle::Saber => "Light saber",
            SaberStyle::Katana => "Katana",
            SaberStyle::ChefKnife => "Giant chef's knife",
            SaberStyle::Cleaver => "Meat cleaver",
            SaberStyle::Baguette => "Baguette",
            SaberStyle::Fish => "Fish",
        }
    }

    /// Key stored in the settings file.
    fn key(self) -> &'static str {
        match self {
            SaberStyle::Saber => "saber",
            SaberStyle::Katana => "katana",
            SaberStyle::ChefKnife => "chef_knife",
            SaberStyle::Cleaver => "cleaver",
            SaberStyle::Baguette => "baguette",
            SaberStyle::Fish => "fish",
        }
    }

    /// Inverse of `key`.
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// Which slash sound a good cut makes: the recorded `slash.wav` (Saber) or one synthesised in
/// `hit_styles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitStyle {
    #[default]
    Saber,
    Crisp,
    Blade,
    Thock,
    Crystal,
    Pulse,
}

impl HitStyle {
    /// Every slash sound, in menu order.
    pub const ALL: [HitStyle; 6] = [HitStyle::Saber, HitStyle::Crisp, HitStyle::Blade, HitStyle::Thock, HitStyle::Crystal, HitStyle::Pulse];

    /// Menu label.
    pub fn name(self) -> &'static str {
        match self {
            HitStyle::Saber => "Saber",
            HitStyle::Crisp => "Crisp",
            HitStyle::Blade => "Blade",
            HitStyle::Thock => "Thock",
            HitStyle::Crystal => "Crystal",
            HitStyle::Pulse => "Pulse",
        }
    }

    /// Key stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            HitStyle::Saber => "saber",
            HitStyle::Crisp => "crisp",
            HitStyle::Blade => "blade",
            HitStyle::Thock => "thock",
            HitStyle::Crystal => "crystal",
            HitStyle::Pulse => "pulse",
        }
    }

    /// Inverse of [`Self::key`].
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// How much of the arena's eye candy to draw. The Quest wants less than a PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graphics {
    /// No haze shafts, dust or blade lights; two show lights.
    Low,
    /// Everything but the show light under the track.
    Medium,
    High,
}

impl Graphics {
    /// Every level, low to high.
    pub const ALL: [Graphics; 3] = [Graphics::Low, Graphics::Medium, Graphics::High];

    /// Menu label.
    pub fn name(self) -> &'static str {
        match self {
            Graphics::Low => "Low",
            Graphics::Medium => "Medium",
            Graphics::High => "High",
        }
    }

    /// Key stored in the settings file.
    fn key(self) -> &'static str {
        match self {
            Graphics::Low => "low",
            Graphics::Medium => "medium",
            Graphics::High => "high",
        }
    }

    /// Inverse of `key`.
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.key() == k)
    }

    /// High on a PC, Medium on standalone Quest: measured on a Quest 2 at 90 Hz, 1.25× and 2×
    /// MSAA, a song takes about 8.3 ms of GPU a frame (9.3 ms at worst) of the 11.1 ms there are.
    /// Most of that is the renderer's fixed cost (an empty frame is ~7 ms); Medium adds only a
    /// few tenths of a millisecond over Low.
    pub fn platform_default() -> Self {
        if cfg!(target_os = "android") { Graphics::Medium } else { Graphics::High }
    }
}

/// Eye-buffer resolution steps, relative to the size the headset recommends (which on Quest is
/// below the panel's own resolution, so 1.25× is roughly native and more supersamples).
pub const RENDER_SCALES: [f32; 5] = [1.0, 1.1, 1.25, 1.4, 1.6];

/// 1.25× on standalone Quest (about the panel's native resolution), 1.4× on a PC.
pub fn default_render_scale() -> f32 {
    if cfg!(target_os = "android") { 1.25 } else { 1.4 }
}

/// Allowed ranges for the numeric settings (units in the names).
pub const NJS_RANGE: (f32, f32) = (8.0, 26.0);
pub const LATENCY_RANGE_MS: (f32, f32) = (-200.0, 400.0);
pub const SABER_OFFSET_RANGE_CM: (f32, f32) = (-15.0, 15.0);
pub const SABER_ANGLE_RANGE_DEG: (f32, f32) = (-60.0, 60.0);

/// Everything the player can set; see [`Settings::sanitize`] for the allowed ranges.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Metres. Moves the note grid and walls by half the difference to [`REFERENCE_HEIGHT`].
    pub player_height: f32,
    /// Index into [`COLOR_SCHEMES`], or [`CUSTOM_SCHEME`] for `custom_colors`.
    pub color_scheme: usize,
    /// The player's own [left, right] colours (RGB 0..1).
    pub custom_colors: [[f32; 3]; 2],
    /// Play maps in the colours their mapper chose, where they chose any.
    pub map_colors: bool,
    pub saber_style: SaberStyle,
    /// Saber position relative to the grip (cm): forward along the blade, and up.
    pub saber_forward_cm: f32,
    pub saber_up_cm: f32,
    /// Saber rotation relative to the grip (degrees): tip up, and tip outwards (mirrored on the left).
    pub saber_pitch_deg: f32,
    pub saber_yaw_deg: f32,
    /// 0..1, scales every controller buzz.
    pub haptics: f32,
    /// Fixed note jump speed for every map, or `None` for the map's own.
    pub njs_override: Option<f32>,
    /// 0..1 each.
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub hit_style: HitStyle,
    /// How late the music reaches the player's ears beyond what the audio driver reports (ms).
    /// Positive values hold the notes back to match.
    pub audio_latency_ms: f32,
    /// Mirror maps left to right and swap the saber colours, so the left hand leads.
    pub left_handed: bool,
    /// Strobes and flashes on the song's loud parts.
    pub rave_lights: bool,
    /// No lane flash on the beat.
    pub reduce_flashing: bool,
    /// Cut halves drop without tumbling.
    pub calm_debris: bool,
    pub graphics: Graphics,
    /// Eye-buffer resolution multiplier (applies at the next start).
    pub render_scale: f32,
    /// The modifiers picked last time.
    pub modifiers: Modifiers,
    /// Practice mode: triggers set and clear checkpoints, and failing goes back to the last one.
    pub practice_mode: bool,
    /// How much health practice gives you (0..1): 1 is normal, 0 sends you back on any mistake.
    pub practice_tolerance: f32,
    /// Practice: how far before a checkpoint the song picks up again (s).
    pub practice_rewind: f32,
    /// Where the song starts, as a fraction of its length (not saved; back to 0 for a new song).
    pub start_frac: f32,
    /// Jump over a long silent intro to just before the first note.
    pub skip_intro: bool,
    /// After a fail, go straight into a new try instead of the results.
    pub restart_on_fail: bool,
}

/// Practice tolerance snaps to this step; rewind range in seconds.
pub const TOLERANCE_STEP: f32 = 0.05;
pub const REWIND_RANGE: (f32, f32) = (0.5, 6.0);

impl Default for Settings {
    /// Fresh-install settings (graphics and resolution depend on the platform).
    fn default() -> Self {
        Self {
            player_height: REFERENCE_HEIGHT,
            color_scheme: 0,
            custom_colors: [[1.0, 0.3, 0.7], [0.3, 1.0, 0.6]],
            map_colors: true,
            saber_style: SaberStyle::Saber,
            saber_forward_cm: 0.0,
            saber_up_cm: 0.0,
            saber_pitch_deg: 0.0,
            saber_yaw_deg: 0.0,
            haptics: 1.0,
            njs_override: None,
            master_volume: 0.8,
            music_volume: 1.0,
            sfx_volume: 0.8,
            hit_style: HitStyle::Saber,
            audio_latency_ms: 0.0,
            left_handed: false,
            rave_lights: true,
            reduce_flashing: false,
            calm_debris: false,
            graphics: Graphics::platform_default(),
            render_scale: default_render_scale(),
            modifiers: Modifiers::default(),
            practice_mode: false,
            practice_tolerance: 1.0,
            practice_rewind: 2.0,
            start_frac: 0.0,
            skip_intro: false,
            restart_on_fail: false,
        }
    }
}

/// Clamp to `lo..=hi`; NaN/inf become `lo` (or 0 if the range spans it).
fn clamp(v: f32, (lo, hi): (f32, f32)) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { lo.max(0.0).min(hi) }
}

impl Settings {
    /// Pull every value back into range.
    pub fn sanitize(&mut self) {
        let d = Settings::default();
        // Height falls back to the default (not the range's low end) when junk.
        self.player_height = if self.player_height.is_finite() {
            self.player_height.clamp(HEIGHT_RANGE.0, HEIGHT_RANGE.1)
        } else {
            d.player_height
        };
        if self.color_scheme > CUSTOM_SCHEME {
            self.color_scheme = 0;
        }
        for c in self.custom_colors.iter_mut().flatten() {
            *c = clamp(*c, (0.0, 1.0));
        }
        self.modifiers.speed = snap_rate(self.modifiers.speed);
        self.modifiers.pitch = snap_rate(self.modifiers.pitch);
        self.saber_forward_cm = clamp(self.saber_forward_cm, SABER_OFFSET_RANGE_CM);
        self.saber_up_cm = clamp(self.saber_up_cm, SABER_OFFSET_RANGE_CM);
        self.saber_pitch_deg = clamp(self.saber_pitch_deg, SABER_ANGLE_RANGE_DEG);
        self.saber_yaw_deg = clamp(self.saber_yaw_deg, SABER_ANGLE_RANGE_DEG);
        self.haptics = clamp(self.haptics, (0.0, 1.0));
        self.njs_override = self.njs_override.filter(|v| v.is_finite()).map(|v| v.clamp(NJS_RANGE.0, NJS_RANGE.1));
        self.master_volume = clamp(self.master_volume, (0.0, 1.0));
        self.music_volume = clamp(self.music_volume, (0.0, 1.0));
        self.sfx_volume = clamp(self.sfx_volume, (0.0, 1.0));
        self.audio_latency_ms = clamp(self.audio_latency_ms, LATENCY_RANGE_MS);
        // Tolerance snaps to TOLERANCE_STEP, rewind to half seconds.
        self.practice_tolerance = (clamp(self.practice_tolerance, (0.0, 1.0)) / TOLERANCE_STEP).round() * TOLERANCE_STEP;
        self.practice_rewind = (clamp(self.practice_rewind, REWIND_RANGE) * 2.0).round() / 2.0;
        self.start_frac = clamp(self.start_frac, (0.0, 1.0));
    }

    /// How far the note grid and walls move up (m) for this player.
    pub fn grid_offset_y(&self) -> f32 {
        grid_offset_y(self.player_height)
    }

    /// [left, right] colours of the chosen scheme, before the left-handed swap.
    pub fn scheme_colors(&self) -> [[f32; 3]; 2] {
        match COLOR_SCHEMES.get(self.color_scheme) {
            Some(&(_, l, r)) => [l, r],
            None => self.custom_colors,
        }
    }

    /// [left, right] colours as RGB, after the left-handed swap.
    pub fn hand_colors(&self) -> [[f32; 3]; 2] {
        let [l, r] = self.scheme_colors();
        if self.left_handed { [r, l] } else { [l, r] }
    }

    /// Preset name, or "Custom".
    pub fn color_scheme_name(&self) -> &'static str {
        COLOR_SCHEMES.get(self.color_scheme).map_or("Custom", |s| s.0)
    }

    /// Set one side's colour (0 left, 1 right, as on the scheme): the scheme becomes Custom,
    /// starting from the colours on show.
    pub fn set_custom_color(&mut self, side: usize, rgb: [f32; 3]) {
        self.custom_colors = self.scheme_colors();
        self.custom_colors[side.min(1)] = rgb.map(|v| clamp(v, (0.0, 1.0)));
        self.color_scheme = CUSTOM_SCHEME;
    }

    /// Pretty-printed JSON for `user://settings.json` (`start_frac` is not saved).
    pub fn to_json(&self) -> String {
        let v = json!({
            "version": FORMAT_VERSION,
            "playerHeight": self.player_height,
            "colorScheme": self.color_scheme,
            "customColors": self.custom_colors,
            "mapColors": self.map_colors,
            "saberStyle": self.saber_style.key(),
            "saberForwardCm": self.saber_forward_cm,
            "saberUpCm": self.saber_up_cm,
            "saberPitchDeg": self.saber_pitch_deg,
            "saberYawDeg": self.saber_yaw_deg,
            "haptics": self.haptics,
            "njsOverride": self.njs_override,
            "masterVolume": self.master_volume,
            "musicVolume": self.music_volume,
            "sfxVolume": self.sfx_volume,
            "slashSound": self.hit_style.key(),
            "audioLatencyMs": self.audio_latency_ms,
            "leftHanded": self.left_handed,
            "raveLights": self.rave_lights,
            "reduceFlashing": self.reduce_flashing,
            "calmDebris": self.calm_debris,
            "graphics": self.graphics.key(),
            "render_scale": self.render_scale,
            "modifiers": self.modifiers.to_json(),
            "practiceMode": self.practice_mode,
            "practiceTolerance": self.practice_tolerance,
            "practiceRewind": self.practice_rewind,
            "skipIntro": self.skip_intro,
            "restartOnFail": self.restart_on_fail,
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }

    /// Parse the saved file. Missing or broken values keep their defaults.
    pub fn from_json(text: &str) -> Self {
        let mut s = Self::default();
        let Ok(Value::Object(o)) = serde_json::from_str::<Value>(text) else { return s };
        // Number / bool field, or the given default.
        let f = |k: &str, d: f32| o.get(k).and_then(Value::as_f64).map_or(d, |v| v as f32);
        let b = |k: &str, d: bool| o.get(k).and_then(Value::as_bool).unwrap_or(d);
        s.player_height = f("playerHeight", s.player_height);
        s.color_scheme = o.get("colorScheme").and_then(Value::as_u64).map_or(0, |v| v as usize);
        // [[r, g, b], [r, g, b]]; any readable component overrides the default.
        if let Some(Value::Array(sides)) = o.get("customColors") {
            for (k, side) in sides.iter().take(2).enumerate() {
                let Some(rgb) = side.as_array() else { continue };
                for (i, v) in rgb.iter().take(3).enumerate() {
                    if let Some(v) = v.as_f64() {
                        s.custom_colors[k][i] = v as f32;
                    }
                }
            }
        }
        if let Some(st) = o.get("saberStyle").and_then(Value::as_str).and_then(SaberStyle::from_key) {
            s.saber_style = st;
        }
        s.saber_forward_cm = f("saberForwardCm", s.saber_forward_cm);
        s.saber_up_cm = f("saberUpCm", s.saber_up_cm);
        s.saber_pitch_deg = f("saberPitchDeg", s.saber_pitch_deg);
        s.saber_yaw_deg = f("saberYawDeg", s.saber_yaw_deg);
        s.haptics = f("haptics", s.haptics);
        s.njs_override = o.get("njsOverride").and_then(Value::as_f64).map(|v| v as f32);
        s.master_volume = f("masterVolume", s.master_volume);
        s.music_volume = f("musicVolume", s.music_volume);
        s.sfx_volume = f("sfxVolume", s.sfx_volume);
        if let Some(h) = o.get("slashSound").and_then(Value::as_str).and_then(HitStyle::from_key) {
            s.hit_style = h;
        }
        s.audio_latency_ms = f("audioLatencyMs", s.audio_latency_ms);
        s.left_handed = b("leftHanded", s.left_handed);
        s.map_colors = b("mapColors", s.map_colors);
        s.rave_lights = b("raveLights", s.rave_lights);
        s.reduce_flashing = b("reduceFlashing", s.reduce_flashing);
        s.calm_debris = b("calmDebris", s.calm_debris);
        if let Some(g) = o.get("graphics").and_then(Value::as_str).and_then(Graphics::from_key) {
            s.graphics = g;
        }
        if let Some(v) = o.get("render_scale").and_then(Value::as_f64) {
            s.render_scale = (v as f32).clamp(RENDER_SCALES[0], RENDER_SCALES[RENDER_SCALES.len() - 1]);
        }
        if let Some(m) = o.get("modifiers") {
            s.modifiers = Modifiers::from_json(m);
        }
        s.practice_mode = b("practiceMode", s.practice_mode);
        s.practice_tolerance = f("practiceTolerance", s.practice_tolerance);
        s.practice_rewind = f("practiceRewind", s.practice_rewind);
        s.skip_intro = b("skipIntro", s.skip_intro);
        s.restart_on_fail = b("restartOnFail", s.restart_on_fail);
        s.sanitize();
        s
    }
}

/// Hue (0..1), saturation and value to RGB (all 0..1).
pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    // Second-largest component; `m` lifts all three to the value.
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// RGB (0..1) to hue (0..1), saturation and value. Greys get hue 0.
pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    [h, s, max]
}

/// Grid lift for a player of `height` m: half the difference to [`REFERENCE_HEIGHT`].
pub fn grid_offset_y(height: f32) -> f32 {
    (height - REFERENCE_HEIGHT) * 0.5
}

/// Player height from the headset's eye height above the floor, rounded to the centimetre.
pub fn height_from_eyes(eye_y: f32) -> f32 {
    ((eye_y + EYE_TO_TOP) * 100.0).round() / 100.0
}

/// Volume (0..1) to decibels for an audio bus; 0 is silent.
pub fn volume_db(v: f32) -> f32 {
    if v <= 0.001 { -80.0 } else { 20.0 * v.log10() }
}

/// One adjustable row in the settings and modifiers menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Height,
    LeftHanded,
    Njs,
    Colors,
    MapColors,
    SaberStyle,
    SaberForward,
    SaberUp,
    SaberPitch,
    SaberYaw,
    Haptics,
    MasterVolume,
    MusicVolume,
    SfxVolume,
    HitSound,
    Latency,
    RaveLights,
    ReduceFlashing,
    CalmDebris,
    Graphics,
    Resolution,
    NoFail,
    NoBombs,
    NoWalls,
    NoArrows,
    GhostNotes,
    Speed,
    Pitch,
    StartAt,
    PracticeMode,
    Tolerance,
    Rewind,
    SkipIntro,
    RestartOnFail,
}

/// Move `v` one `by` step in `dir`'s sign, snapped to multiples of `by` and clamped.
fn step(v: &mut f32, by: f32, dir: i32, range: (f32, f32)) {
    // Round to the step so repeated presses land on tidy values.
    let next = ((*v + by * dir.signum() as f32) / by).round() * by;
    *v = next.clamp(range.0, range.1);
}

/// "On" / "Off".
fn on_off(b: bool) -> String {
    if b { "On".into() } else { "Off".into() }
}

/// 0..1 as a whole percentage.
fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

impl Field {
    /// Rows of the modifiers menu.
    pub const MODIFIERS: [Field; 7] =
        [Field::NoFail, Field::NoBombs, Field::NoWalls, Field::NoArrows, Field::GhostNotes, Field::Speed, Field::Pitch];

    /// Rows of the practice menu.
    pub const PRACTICE: [Field; 6] =
        [Field::StartAt, Field::PracticeMode, Field::Tolerance, Field::Rewind, Field::SkipIntro, Field::RestartOnFail];

    /// Fields shown as a slider: (min, max, step).
    pub fn slider(self) -> Option<(f32, f32, f32)> {
        match self {
            Field::Speed | Field::Pitch => Some((RATE_RANGE.0, RATE_RANGE.1, RATE_STEP)),
            Field::StartAt => Some((0.0, 1.0, 0.001)),
            Field::Tolerance => Some((0.0, 1.0, TOLERANCE_STEP)),
            _ => None,
        }
    }

    /// A slider field's value.
    pub fn number(self, s: &Settings) -> f32 {
        match self {
            Field::Speed => s.modifiers.speed,
            Field::Pitch => s.modifiers.pitch,
            Field::StartAt => s.start_frac,
            Field::Tolerance => s.practice_tolerance,
            _ => 0.0,
        }
    }

    /// Set a slider field (snapped to its step and range).
    pub fn set_number(self, s: &mut Settings, v: f32) {
        match self {
            Field::Speed => s.modifiers.speed = snap_rate(v),
            Field::Pitch => s.modifiers.pitch = snap_rate(v),
            Field::StartAt => s.start_frac = v,
            Field::Tolerance => s.practice_tolerance = v,
            _ => return,
        }
        s.sanitize();
    }

    /// Row label.
    pub fn label(self) -> &'static str {
        match self {
            Field::Height => "Player height",
            Field::LeftHanded => "Left-handed",
            Field::Njs => "Note speed (NJS)",
            Field::Colors => "Colours",
            Field::MapColors => "Map colours",
            Field::SaberStyle => "Saber",
            Field::SaberForward => "Saber forward",
            Field::SaberUp => "Saber up",
            Field::SaberPitch => "Saber tilt up",
            Field::SaberYaw => "Saber tilt out",
            Field::Haptics => "Vibration",
            Field::MasterVolume => "Master volume",
            Field::MusicVolume => "Music",
            Field::SfxVolume => "Effects",
            Field::HitSound => "Slash sound",
            Field::Latency => "Audio latency",
            Field::RaveLights => "Rave lights",
            Field::ReduceFlashing => "Reduce flashing",
            Field::CalmDebris => "Calm cut halves",
            Field::Graphics => "Graphics",
            Field::Resolution => "Resolution",
            Field::NoFail => "No Fail",
            Field::NoBombs => "No Bombs  (−10%)",
            Field::NoWalls => "No Walls  (−5%)",
            Field::NoArrows => "No Arrows  (−30%)",
            Field::GhostNotes => "Ghost Notes  (+10%)",
            Field::Speed => "Song speed",
            Field::Pitch => "Song pitch",
            Field::StartAt => "Start at",
            Field::PracticeMode => "Practice mode",
            Field::Tolerance => "Tolerance",
            Field::Rewind => "Rewind",
            Field::SkipIntro => "Skip intro",
            Field::RestartOnFail => "Retry on fail",
        }
    }

    /// Step the value one notch (`dir` −1 or +1). Toggles flip either way.
    pub fn adjust(self, s: &mut Settings, dir: i32) {
        let m = &mut s.modifiers;
        match self {
            Field::Height => step(&mut s.player_height, 0.01, dir, HEIGHT_RANGE),
            Field::LeftHanded => s.left_handed ^= true,
            // Below the minimum is "map's own" (None).
            Field::Njs => {
                s.njs_override = match s.njs_override {
                    None if dir > 0 => Some(NJS_RANGE.0),
                    None => None,
                    Some(v) if dir < 0 && v <= NJS_RANGE.0 => None,
                    Some(mut v) => {
                        step(&mut v, 1.0, dir, NJS_RANGE);
                        Some(v)
                    }
                }
            }
            // Presets plus Custom, wrapping.
            Field::Colors => {
                let n = CUSTOM_SCHEME as i32 + 1;
                s.color_scheme = (s.color_scheme as i32 + dir.signum()).rem_euclid(n) as usize;
            }
            Field::SaberStyle => {
                let all = SaberStyle::ALL;
                let i = all.iter().position(|&x| x == s.saber_style).unwrap_or(0) as i32;
                s.saber_style = all[(i + dir.signum()).rem_euclid(all.len() as i32) as usize];
            }
            Field::SaberForward => step(&mut s.saber_forward_cm, 1.0, dir, SABER_OFFSET_RANGE_CM),
            Field::SaberUp => step(&mut s.saber_up_cm, 1.0, dir, SABER_OFFSET_RANGE_CM),
            Field::SaberPitch => step(&mut s.saber_pitch_deg, 5.0, dir, SABER_ANGLE_RANGE_DEG),
            Field::SaberYaw => step(&mut s.saber_yaw_deg, 5.0, dir, SABER_ANGLE_RANGE_DEG),
            Field::Haptics => step(&mut s.haptics, 0.1, dir, (0.0, 1.0)),
            Field::MasterVolume => step(&mut s.master_volume, 0.1, dir, (0.0, 1.0)),
            Field::MusicVolume => step(&mut s.music_volume, 0.1, dir, (0.0, 1.0)),
            Field::SfxVolume => step(&mut s.sfx_volume, 0.1, dir, (0.0, 1.0)),
            Field::HitSound => {
                let all = HitStyle::ALL;
                let i = all.iter().position(|&x| x == s.hit_style).unwrap_or(0) as i32;
                s.hit_style = all[(i + dir.signum()).rem_euclid(all.len() as i32) as usize];
            }
            Field::Latency => step(&mut s.audio_latency_ms, 5.0, dir, LATENCY_RANGE_MS),
            Field::RaveLights => s.rave_lights ^= true,
            Field::MapColors => s.map_colors ^= true,
            Field::ReduceFlashing => s.reduce_flashing ^= true,
            Field::CalmDebris => s.calm_debris ^= true,
            // Graphics and resolution clamp at the ends instead of wrapping.
            Field::Graphics => {
                let all = Graphics::ALL;
                let i = all.iter().position(|&g| g == s.graphics).unwrap_or(2) as i32;
                s.graphics = all[(i + dir.signum()).clamp(0, all.len() as i32 - 1) as usize];
            }
            Field::Resolution => {
                let n = RENDER_SCALES.len() as i32;
                // First listed scale at or above the current one (tolerates off-list values).
                let i = RENDER_SCALES.iter().position(|&r| r >= s.render_scale - 1e-3).unwrap_or(0) as i32;
                s.render_scale = RENDER_SCALES[(i + dir.signum()).clamp(0, n - 1) as usize];
            }
            Field::NoFail => m.no_fail ^= true,
            Field::NoBombs => m.no_bombs ^= true,
            Field::NoWalls => m.no_walls ^= true,
            Field::NoArrows => m.no_arrows ^= true,
            Field::GhostNotes => m.ghost_notes ^= true,
            Field::Speed => m.speed = snap_rate(m.speed + RATE_STEP * dir.signum() as f32),
            Field::Pitch => m.pitch = snap_rate(m.pitch + RATE_STEP * dir.signum() as f32),
            Field::StartAt => s.start_frac = (s.start_frac + 0.01 * dir.signum() as f32).clamp(0.0, 1.0),
            Field::PracticeMode => s.practice_mode ^= true,
            Field::Tolerance => step(&mut s.practice_tolerance, TOLERANCE_STEP, dir, (0.0, 1.0)),
            Field::Rewind => step(&mut s.practice_rewind, 0.5, dir, REWIND_RANGE),
            Field::SkipIntro => s.skip_intro ^= true,
            Field::RestartOnFail => s.restart_on_fail ^= true,
        }
    }

    /// The row's current value as shown in the menu.
    pub fn value(self, s: &Settings) -> String {
        let m = &s.modifiers;
        match self {
            Field::Height => format!("{:.2} m", s.player_height),
            Field::LeftHanded => on_off(s.left_handed),
            Field::Njs => s.njs_override.map_or("Map's own".into(), |v| format!("{v:.0}")),
            Field::Colors => s.color_scheme_name().into(),
            Field::MapColors => on_off(s.map_colors),
            Field::SaberStyle => s.saber_style.name().into(),
            Field::SaberForward => format!("{:+.0} cm", s.saber_forward_cm),
            Field::SaberUp => format!("{:+.0} cm", s.saber_up_cm),
            Field::SaberPitch => format!("{:+.0}°", s.saber_pitch_deg),
            Field::SaberYaw => format!("{:+.0}°", s.saber_yaw_deg),
            Field::Haptics => percent(s.haptics),
            Field::MasterVolume => percent(s.master_volume),
            Field::MusicVolume => percent(s.music_volume),
            Field::SfxVolume => percent(s.sfx_volume),
            Field::HitSound => s.hit_style.name().into(),
            Field::Latency => format!("{:+.0} ms", s.audio_latency_ms),
            Field::RaveLights => on_off(s.rave_lights),
            Field::ReduceFlashing => on_off(s.reduce_flashing),
            Field::CalmDebris => on_off(s.calm_debris),
            Field::Graphics => s.graphics.name().into(),
            Field::Resolution => format!("{:.2}×", s.render_scale),
            Field::NoFail => on_off(m.no_fail),
            Field::NoBombs => on_off(m.no_bombs),
            Field::NoWalls => on_off(m.no_walls),
            Field::NoArrows => on_off(m.no_arrows),
            Field::GhostNotes => on_off(m.ghost_notes),
            Field::Speed => rate_label(m.speed),
            Field::Pitch => rate_label(m.pitch),
            // The menu shows it as a time in the selected song.
            Field::StartAt => percent(s.start_frac),
            Field::PracticeMode => on_off(s.practice_mode),
            Field::Tolerance => percent(s.practice_tolerance),
            Field::Rewind => format!("{:.1} s", s.practice_rewind),
            Field::SkipIntro => on_off(s.skip_intro),
            Field::RestartOnFail => on_off(s.restart_on_fail),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_steps_through_the_list() {
        let mut s = Settings { render_scale: 1.25, ..Settings::default() };
        Field::Resolution.adjust(&mut s, 1);
        assert_eq!(s.render_scale, 1.4);
        for _ in 0..10 {
            Field::Resolution.adjust(&mut s, -1);
        }
        assert_eq!(s.render_scale, 1.0);
        let s = Settings::from_json(r#"{"render_scale": 9}"#);
        assert_eq!(s.render_scale, 1.6);
    }

    #[test]
    fn json_round_trip() {
        let s = Settings {
            player_height: 1.65,
            color_scheme: CUSTOM_SCHEME,
            custom_colors: [[0.1, 0.2, 0.3], [0.9, 0.8, 0.7]],
            map_colors: false,
            saber_style: SaberStyle::Katana,
            saber_forward_cm: -3.0,
            saber_up_cm: 1.5,
            saber_pitch_deg: 20.0,
            saber_yaw_deg: -5.0,
            haptics: 0.5,
            njs_override: Some(18.0),
            master_volume: 0.6,
            music_volume: 0.9,
            sfx_volume: 0.0,
            hit_style: HitStyle::Blade,
            audio_latency_ms: 45.0,
            left_handed: true,
            rave_lights: false,
            reduce_flashing: true,
            calm_debris: true,
            graphics: Graphics::Low,
            render_scale: 1.1,
            modifiers: Modifiers { no_bombs: true, speed: 1.5, pitch: 0.75, ..Default::default() },
            practice_mode: true,
            practice_tolerance: 0.25,
            practice_rewind: 3.5,
            start_frac: 0.0,
            skip_intro: true,
            restart_on_fail: true,
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        // Where the song starts is per song, never saved.
        let moved = Settings { start_frac: 0.5, ..s.clone() };
        assert_eq!(Settings::from_json(&moved.to_json()).start_frac, 0.0);
    }

    #[test]
    fn junk_and_out_of_range_values() {
        assert_eq!(Settings::from_json(""), Settings::default());
        assert_eq!(Settings::from_json("[]"), Settings::default());
        let s = Settings::from_json(r#"{"playerHeight": 9, "colorScheme": 99, "haptics": -1, "njsOverride": 100,
            "audioLatencyMs": -5000, "leftHanded": "yes", "saberPitchDeg": 180}"#);
        assert_eq!(s.player_height, HEIGHT_RANGE.1);
        assert_eq!(s.color_scheme, 0);
        assert_eq!(s.haptics, 0.0);
        assert_eq!(s.njs_override, Some(NJS_RANGE.1));
        assert_eq!(s.audio_latency_ms, LATENCY_RANGE_MS.0);
        assert!(!s.left_handed);
        assert_eq!(s.saber_pitch_deg, SABER_ANGLE_RANGE_DEG.1);
        let s = Settings::from_json(r#"{"njsOverride": null}"#);
        assert_eq!(s.njs_override, None);
        let s = Settings::from_json(r#"{"graphics": "ultra"}"#);
        assert_eq!(s.graphics, Graphics::platform_default());
    }

    #[test]
    fn height_and_grid() {
        assert_eq!(grid_offset_y(REFERENCE_HEIGHT), 0.0);
        assert!((grid_offset_y(1.6) + 0.1).abs() < 1e-6);
        assert!((height_from_eyes(1.574) - 1.67).abs() < 1e-6);
    }

    #[test]
    fn left_handed_swaps_colours() {
        let mut s = Settings::default();
        let [l, r] = s.hand_colors();
        s.left_handed = true;
        assert_eq!(s.hand_colors(), [r, l]);
    }

    #[test]
    fn fields_step_and_clamp() {
        let mut s = Settings::default();
        Field::Height.adjust(&mut s, -1);
        assert_eq!(Field::Height.value(&s), "1.79 m");
        for _ in 0..200 {
            Field::Height.adjust(&mut s, 1);
        }
        assert_eq!(s.player_height, HEIGHT_RANGE.1);
        Field::MasterVolume.adjust(&mut s, 1);
        Field::MasterVolume.adjust(&mut s, 1);
        Field::MasterVolume.adjust(&mut s, 1);
        assert_eq!(Field::MasterVolume.value(&s), "100%");
        Field::Latency.adjust(&mut s, -1);
        assert_eq!(Field::Latency.value(&s), "-5 ms");
        Field::LeftHanded.adjust(&mut s, -1);
        assert!(s.left_handed);
        Field::Colors.adjust(&mut s, -1);
        assert_eq!(s.color_scheme, CUSTOM_SCHEME);
        assert_eq!(Field::Colors.value(&s), "Custom");
        Field::Colors.adjust(&mut s, 1);
        assert_eq!(s.color_scheme, 0);
    }

    #[test]
    fn njs_steps_through_maps_own() {
        let mut s = Settings::default();
        Field::Njs.adjust(&mut s, -1);
        assert_eq!(s.njs_override, None);
        Field::Njs.adjust(&mut s, 1);
        assert_eq!(Field::Njs.value(&s), "8");
        Field::Njs.adjust(&mut s, 1);
        assert_eq!(s.njs_override, Some(9.0));
        Field::Njs.adjust(&mut s, -1);
        Field::Njs.adjust(&mut s, -1);
        assert_eq!(Field::Njs.value(&s), "Map's own");
    }

    #[test]
    fn speed_and_modifier_fields() {
        let mut s = Settings::default();
        Field::Speed.adjust(&mut s, 1);
        assert_eq!(Field::Speed.value(&s), "105%");
        Field::Speed.set_number(&mut s, 7.0);
        assert_eq!(s.modifiers.speed, 3.0);
        Field::Pitch.set_number(&mut s, 0.333);
        assert_eq!(Field::Pitch.value(&s), "35%");
        for _ in 0..100 {
            Field::Pitch.adjust(&mut s, -1);
        }
        assert_eq!(s.modifiers.pitch, 0.25);
        assert_eq!(Field::Pitch.slider(), Some((0.25, 3.0, 0.05)));
        Field::GhostNotes.adjust(&mut s, 1);
        assert_eq!(Field::GhostNotes.value(&s), "On");
    }

    #[test]
    fn custom_colours_start_from_the_scheme_on_show() {
        let mut s = Settings { color_scheme: 3, ..Settings::default() };
        let [l, _] = s.scheme_colors();
        s.set_custom_color(1, [0.0, 0.5, 2.0]);
        assert_eq!(s.color_scheme, CUSTOM_SCHEME);
        assert_eq!(s.scheme_colors(), [l, [0.0, 0.5, 1.0]]);
        s.left_handed = true;
        assert_eq!(s.hand_colors(), [[0.0, 0.5, 1.0], l]);
        let back = Settings::from_json(&s.to_json());
        assert_eq!(back.custom_colors, s.custom_colors);
        assert_eq!(Settings::from_json(r#"{"colorScheme": 99}"#).color_scheme, 0);
    }

    #[test]
    fn hsv_round_trip() {
        for rgb in [[1.0, 0.0, 0.0], [0.3, 1.0, 0.6], [0.2, 0.4, 0.9], [1.0, 0.8, 0.15], [0.5, 0.5, 0.5]] {
            let back = hsv_to_rgb(rgb_to_hsv(rgb));
            for i in 0..3 {
                assert!((back[i] - rgb[i]).abs() < 1e-5, "{rgb:?} -> {back:?}");
            }
        }
        assert_eq!(hsv_to_rgb([1.0 / 3.0, 1.0, 1.0]), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn saber_styles_cycle() {
        let mut s = Settings::default();
        Field::SaberStyle.adjust(&mut s, -1);
        assert_eq!(s.saber_style, SaberStyle::Fish);
        Field::SaberStyle.adjust(&mut s, 1);
        assert_eq!(s.saber_style, SaberStyle::Saber);
        assert_eq!(Settings::from_json(r#"{"saberStyle": "katana"}"#).saber_style, SaberStyle::Katana);
    }

    #[test]
    fn practice_fields() {
        let mut s = Settings::default();
        assert_eq!(Field::Tolerance.value(&s), "100%");
        Field::Tolerance.set_number(&mut s, 0.26);
        assert_eq!(Field::Tolerance.value(&s), "25%");
        for _ in 0..30 {
            Field::Tolerance.adjust(&mut s, -1);
        }
        assert_eq!(Field::Tolerance.value(&s), "0%");
        Field::Rewind.adjust(&mut s, 1);
        assert_eq!(s.practice_rewind, 2.5);
        Field::StartAt.set_number(&mut s, 2.0);
        assert_eq!(s.start_frac, 1.0);
        Field::PracticeMode.adjust(&mut s, -1);
        assert!(s.practice_mode);
    }

    #[test]
    fn volume() {
        assert_eq!(volume_db(1.0), 0.0);
        assert_eq!(volume_db(0.0), -80.0);
        assert!((volume_db(0.5) + 6.0206).abs() < 1e-3);
    }
}
