//! Gameplay modifiers (M6): what they change, and how they scale the score.
//!
//! Easier runs score less and harder ones more. The multiplier applies to the saved and shown
//! score, while the percentage and rank still come from the raw cuts, so a rank always means
//! the same accuracy.

use serde_json::{json, Value};

/// Song speed and pitch: 25% to 300% each.
pub const RATE_RANGE: (f32, f32) = (0.25, 3.0);
/// The sliders move in steps of this much.
pub const RATE_STEP: f32 = 0.05;

/// A rate snapped to [`RATE_STEP`] and clamped to [`RATE_RANGE`]; junk becomes 1.
pub fn snap_rate(v: f32) -> f32 {
    if !v.is_finite() {
        return 1.0;
    }
    // Divide by the steps per unit (not multiply by the step), so 1.3 comes out as 1.3.
    let per_unit = (1.0 / RATE_STEP).round();
    ((v * per_unit).round() / per_unit).clamp(RATE_RANGE.0, RATE_RANGE.1)
}

/// Rate is 1 (within 0.1%).
fn is_normal(v: f32) -> bool {
    (v - 1.0).abs() < 1e-3
}

/// Rate as a whole percentage, e.g. "125%".
pub fn rate_label(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

/// The player's modifier choices for a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Modifiers {
    /// Running out of energy doesn't end the song (the run isn't saved if it happens).
    pub no_fail: bool,
    pub no_bombs: bool,
    pub no_walls: bool,
    /// Every note can be cut in any direction.
    pub no_arrows: bool,
    /// Cubes vanish halfway in; only their arrows remain, and those go shortly before the cut.
    pub ghost_notes: bool,
    /// Playback rate (1 = normal). The notes fly in song time, so they speed up with the music.
    pub speed: f32,
    /// The music's pitch (1 = as recorded), separate from the speed.
    pub pitch: f32,
}

impl Default for Modifiers {
    /// Everything off, normal speed and pitch.
    fn default() -> Self {
        Self { no_fail: false, no_bombs: false, no_walls: false, no_arrows: false, ghost_notes: false, speed: 1.0, pitch: 1.0 }
    }
}

/// The parts of the multiplier, in percent. Our own values.
const NO_BOMBS: i32 = -10;
const NO_WALLS: i32 = -5;
const NO_ARROWS: i32 = -30;
const GHOST_NOTES: i32 = 10;
/// Percent per 100% of speed above normal, and below it.
const FASTER_PER: f32 = 40.0;
const SLOWER_PER: f32 = 200.0;

impl Modifiers {
    /// Score multiplier, e.g. 0.9 for No Bombs.
    pub fn multiplier(&self) -> f64 {
        let mut pct = 100;
        for (on, p) in [
            (self.no_bombs, NO_BOMBS),
            (self.no_walls, NO_WALLS),
            (self.no_arrows, NO_ARROWS),
            (self.ghost_notes, GHOST_NOTES),
        ] {
            if on {
                pct += p;
            }
        }
        let s = self.speed - 1.0;
        let per = if s > 0.0 { FASTER_PER } else { SLOWER_PER };
        pct += (s * per).round() as i32;
        // Never below x0.10.
        pct.max(10) as f64 / 100.0
    }

    /// Apply the multiplier to a raw score.
    pub fn apply(&self, raw: u64) -> u64 {
        (raw as f64 * self.multiplier()).round() as u64
    }

    /// Short tags for the score table, e.g. `["NB", "FS"]`.
    pub fn tags(&self) -> Vec<&'static str> {
        let mut t = Vec::new();
        for (on, tag) in [
            (self.no_fail, "NF"),
            (self.no_bombs, "NB"),
            (self.no_walls, "NW"),
            (self.no_arrows, "NA"),
            (self.ghost_notes, "GN"),
            (self.speed > 1.0 + 1e-3, "FS"),
            (self.speed < 1.0 - 1e-3, "SS"),
            (!is_normal(self.pitch), "PT"),
        ] {
            if on {
                t.push(tag);
            }
        }
        t
    }

    /// One line for menus and the results, e.g. "No Bombs, Speed 120%  ×0.98".
    pub fn summary(&self) -> String {
        let mut names = Vec::new();
        for (on, name) in [
            (self.no_fail, "No Fail"),
            (self.no_bombs, "No Bombs"),
            (self.no_walls, "No Walls"),
            (self.no_arrows, "No Arrows"),
            (self.ghost_notes, "Ghost Notes"),
        ] {
            if on {
                names.push(name);
            }
        }
        let mut names: Vec<String> = names.into_iter().map(String::from).collect();
        if !is_normal(self.speed) {
            names.push(format!("Speed {}", rate_label(self.speed)));
        }
        if !is_normal(self.pitch) {
            names.push(format!("Pitch {}", rate_label(self.pitch)));
        }
        if names.is_empty() {
            return "No modifiers".into();
        }
        format!("{}  ×{:.2}", names.join(", "), self.multiplier())
    }

    /// No modifiers set.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Serialise for the settings file.
    pub fn to_json(&self) -> Value {
        json!({
            "noFail": self.no_fail,
            "noBombs": self.no_bombs,
            "noWalls": self.no_walls,
            "noArrows": self.no_arrows,
            "ghostNotes": self.ghost_notes,
            "speed": self.speed,
            "pitch": self.pitch,
        })
    }

    /// Parse saved modifiers; missing or junk fields fall back to defaults.
    pub fn from_json(v: &Value) -> Self {
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        Self {
            no_fail: b("noFail"),
            no_bombs: b("noBombs"),
            no_walls: b("noWalls"),
            no_arrows: b("noArrows"),
            ghost_notes: b("ghostNotes"),
            speed: parse_rate(v.get("speed")),
            pitch: parse_rate(v.get("pitch")),
        }
    }

    /// `--mod=no-bombs,ghost,faster` style list (desktop test runs). Unknown names are ignored.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut m = Self::default();
        for n in names {
            match n.trim() {
                "no-fail" | "nf" => m.no_fail = true,
                "no-bombs" | "nb" => m.no_bombs = true,
                "no-walls" | "nw" => m.no_walls = true,
                "no-arrows" | "na" => m.no_arrows = true,
                "ghost" | "ghost-notes" | "gn" => m.ghost_notes = true,
                "faster" | "fs" => m.speed = 1.2,
                "slower" | "ss" => m.speed = 0.85,
                other => {
                    // speed=1.5, pitch=0.8
                    if let Some((k, v)) = other.split_once('=') {
                        let v = snap_rate(v.trim().parse().unwrap_or(1.0));
                        match k.trim() {
                            "speed" => m.speed = v,
                            "pitch" => m.pitch = v,
                            _ => {}
                        }
                    }
                }
            }
        }
        m
    }
}

/// A saved rate: a number, or the old "faster"/"slower" presets.
fn parse_rate(v: Option<&Value>) -> f32 {
    match v {
        Some(Value::String(s)) if s == "faster" => 1.2,
        Some(Value::String(s)) if s == "slower" => 0.85,
        Some(v) => v.as_f64().map_or(1.0, |x| snap_rate(x as f32)),
        None => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplier_adds_up() {
        assert_eq!(Modifiers::default().multiplier(), 1.0);
        let m = Modifiers { no_bombs: true, speed: 1.2, ..Default::default() };
        assert!((m.multiplier() - 0.98).abs() < 1e-9);
        assert_eq!(m.apply(1000), 980);
        // No Fail alone doesn't change the score.
        assert_eq!(Modifiers { no_fail: true, ..Default::default() }.multiplier(), 1.0);
        let all_easy = Modifiers {
            no_bombs: true,
            no_walls: true,
            no_arrows: true,
            speed: 0.85,
            ..Default::default()
        };
        assert!((all_easy.multiplier() - 0.25).abs() < 1e-9);
        // Way faster scores more, way slower bottoms out; the pitch alone changes nothing.
        assert!((Modifiers { speed: 3.0, ..Default::default() }.multiplier() - 1.8).abs() < 1e-9);
        assert!((Modifiers { speed: 0.25, ..Default::default() }.multiplier() - 0.1).abs() < 1e-9);
        assert_eq!(Modifiers { pitch: 2.0, ..Default::default() }.multiplier(), 1.0);
    }

    #[test]
    fn rates_snap_and_clamp() {
        assert_eq!(snap_rate(1.234), 1.25);
        assert_eq!(snap_rate(9.0), 3.0);
        assert_eq!(snap_rate(0.0), 0.25);
        assert_eq!(snap_rate(f32::NAN), 1.0);
        let m = Modifiers { speed: 1.5, pitch: 0.75, ..Default::default() };
        assert_eq!(m.summary(), "Speed 150%, Pitch 75%  ×1.20");
        assert_eq!(m.tags(), ["FS", "PT"]);
        // Old saves.
        assert_eq!(Modifiers::from_json(&json!({"speed": "faster"})).speed, 1.2);
        assert_eq!(Modifiers::from_json(&json!({"speed": "normal"})).speed, 1.0);
    }

    #[test]
    fn tags_and_summary() {
        let m = Modifiers { ghost_notes: true, no_fail: true, ..Default::default() };
        assert_eq!(m.tags(), ["NF", "GN"]);
        assert_eq!(m.summary(), "No Fail, Ghost Notes  ×1.10");
        assert_eq!(Modifiers::default().summary(), "No modifiers");
        assert!(Modifiers::default().tags().is_empty());
    }

    #[test]
    fn json_round_trip() {
        let m = Modifiers { no_walls: true, no_arrows: true, speed: 0.85, pitch: 1.3, ..Default::default() };
        assert_eq!(Modifiers::from_json(&m.to_json()), m);
        assert_eq!(Modifiers::from_json(&json!({"speed": "warp", "noBombs": "yes"})), Modifiers::default());
    }

    #[test]
    fn names() {
        let m = Modifiers::from_names("no-bombs, ghost,faster,bogus".split(','));
        assert_eq!(m, Modifiers { no_bombs: true, ghost_notes: true, speed: 1.2, ..Default::default() });
        let m = Modifiers::from_names("speed=1.5,pitch=0.5".split(','));
        assert_eq!((m.speed, m.pitch), (1.5, 0.5));
    }
}
