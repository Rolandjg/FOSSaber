//! The internal map model. Every schema version (v2/v3/v4) is converted into these types,
//! so the rest of the game never sees the file formats.

use crate::game::bpm_map::{BpmChange, BpmMap};

/// Lanes are 0–3 left to right, layers 0–2 bottom to top.
pub const LANES: i32 = 4;
pub const LAYERS: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hand {
    /// Red by default.
    Left,
    /// Blue by default.
    Right,
}

impl Hand {
    /// 0 = left (red), 1 = right (blue).
    pub fn from_index(i: i64) -> Option<Self> {
        match i {
            0 => Some(Self::Left),
            1 => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CutDirection {
    Up,
    Down,
    Left,
    Right,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
    /// Dot note: any direction is fine.
    Any,
}

impl CutDirection {
    /// The value used by every schema version (0–8).
    pub fn from_index(i: i64) -> Option<Self> {
        Some(match i {
            0 => Self::Up,
            1 => Self::Down,
            2 => Self::Left,
            3 => Self::Right,
            4 => Self::UpLeft,
            5 => Self::UpRight,
            6 => Self::DownLeft,
            7 => Self::DownRight,
            8 => Self::Any,
            _ => return None,
        })
    }

    /// Unit swing direction on the note face (x right, y up), or `None` for dots.
    pub fn vector(self) -> Option<(f32, f32)> {
        const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
        Some(match self {
            Self::Up => (0.0, 1.0),
            Self::Down => (0.0, -1.0),
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
            Self::UpLeft => (-D, D),
            Self::UpRight => (D, D),
            Self::DownLeft => (-D, -D),
            Self::DownRight => (D, -D),
            Self::Any => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub beat: f64,
    pub lane: i32,
    pub layer: i32,
    pub hand: Hand,
    pub direction: CutDirection,
    /// Extra counter-clockwise rotation of the arrow in degrees (v3+).
    pub angle_offset: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bomb {
    pub beat: f64,
    pub lane: i32,
    pub layer: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    pub beat: f64,
    /// Length in beats.
    pub duration: f64,
    pub lane: i32,
    pub layer: i32,
    /// In lanes.
    pub width: i32,
    /// In layers (5 = full height from the floor).
    pub height: i32,
}

/// One end of an arc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcPoint {
    pub beat: f64,
    pub lane: i32,
    pub layer: i32,
    pub direction: CutDirection,
    /// Bezier control-point length multiplier.
    pub multiplier: f32,
}

/// An arc ("slider"): a guide line from one note to another. No points of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    pub hand: Hand,
    pub head: ArcPoint,
    pub tail: ArcPoint,
    /// 0 = straight, 1 = clockwise, 2 = counter-clockwise.
    pub mid_anchor: i32,
}

/// A chain ("burst slider"): a head note followed by links that are cut in one swing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chain {
    pub hand: Hand,
    pub beat: f64,
    pub lane: i32,
    pub layer: i32,
    pub direction: CutDirection,
    pub tail_beat: f64,
    pub tail_lane: i32,
    pub tail_layer: i32,
    /// Number of segments including the head.
    pub slices: i32,
    /// Fraction of the path the links span (1 = all the way to the tail).
    pub squish: f32,
}

/// The light groups: the five every environment has (event types 0–4), plus the left/right
/// "extra" lights some environments add (types 6/7, and 10/11 as a second set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightGroup {
    BackLasers,
    RingLights,
    LeftLasers,
    RightLasers,
    CenterLights,
    LeftExtra,
    RightExtra,
}

impl LightGroup {
    pub const ALL: [LightGroup; 7] = [
        Self::BackLasers,
        Self::RingLights,
        Self::LeftLasers,
        Self::RightLasers,
        Self::CenterLights,
        Self::LeftExtra,
        Self::RightExtra,
    ];
    /// How many groups there are (the length of [`Self::ALL`]).
    pub const COUNT: usize = 7;

    /// Group for a v2/v3 basic event type: 0–4, then 6/10 (left extra) and 7/11 (right extra).
    pub fn from_type(t: i64) -> Option<Self> {
        Some(match t {
            0 => Self::BackLasers,
            1 => Self::RingLights,
            2 => Self::LeftLasers,
            3 => Self::RightLasers,
            4 => Self::CenterLights,
            6 | 10 => Self::LeftExtra,
            7 | 11 => Self::RightExtra,
            _ => return None,
        })
    }

    /// Position in `ALL`.
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightAction {
    Off,
    /// Switch to the colour and stay.
    On,
    /// A bright burst that settles back to on.
    Flash,
    /// A bright burst that fades out.
    Fade,
    /// Blend from the previous state, arriving at this colour on this event's beat.
    Transition,
}

/// Which colour a light shows: the left saber's (red by default), the right's, or white.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightColor {
    Left,
    Right,
    White,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightEffect {
    Light { group: LightGroup, action: LightAction, color: LightColor, brightness: f32 },
    /// Colour boost (the alternative, brighter palette) on or off.
    Boost(bool),
    /// The rings spin one step.
    RingSpin,
    /// The rings move closer together or further apart (toggles).
    RingZoom,
    /// The left or right lasers sweep at this speed (0 = still, back to rest).
    LaserSpeed { hand: Hand, speed: f32 },
}

/// A v4.1 note jump speed change: from the previous event the speed eases to `base + delta`,
/// arriving on `beat`; with `extend` it keeps the previous event's value instead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NjsEvent {
    pub beat: f64,
    /// Hold the previous event's value (the data's `p`).
    pub extend: bool,
    /// Easing id (-1 = jump straight to it, 0 = linear, 1.. the standard easings).
    pub easing: i32,
    /// Added to the difficulty's NJS (m/s).
    pub delta: f64,
}

/// A "basic" lighting event (v2 `_events`, v3 `basicBeatmapEvents`, v4 lightshow `basicEvents`).
/// Group lighting (v3 `lightColorEventBoxGroups`) is environment-specific and not read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightEvent {
    pub beat: f64,
    pub effect: LightEffect,
}

impl LightEffect {
    /// A basic event (`type`, `value`, `floatValue`) as v2 and v3 write it; `None` for types we
    /// don't show (BPM changes, rotations, environment-specific extra lights).
    pub fn from_basic(kind: i64, value: i64, float_value: Option<f64>) -> Option<Self> {
        if let Some(group) = LightGroup::from_type(kind) {
            // 0 off; then on / flash / fade / transition for the right colour (1–4), the left (5–8)
            // and white (9–12). Old maps have no float value: full brightness.
            let (color, action) = match value {
                0 => (LightColor::Right, LightAction::Off),
                1..=12 => {
                    let color = [LightColor::Right, LightColor::Left, LightColor::White][(value as usize - 1) / 4];
                    let action = [LightAction::On, LightAction::Flash, LightAction::Fade, LightAction::Transition][(value as usize - 1) % 4];
                    (color, action)
                }
                _ => return None,
            };
            let brightness = float_value.unwrap_or(1.0).clamp(0.0, 2.0) as f32;
            return Some(Self::Light { group, action, color, brightness });
        }
        Some(match kind {
            5 => Self::Boost(value == 1),
            8 => Self::RingSpin,
            9 => Self::RingZoom,
            12 => Self::LaserSpeed { hand: Hand::Left, speed: value.clamp(0, 20) as f32 },
            13 => Self::LaserSpeed { hand: Hand::Right, speed: value.clamp(0, 20) as f32 },
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
    Expert,
    ExpertPlus,
}

impl Difficulty {
    /// Parse an Info.dat difficulty name, ignoring case.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "easy" => Self::Easy,
            "normal" => Self::Normal,
            "hard" => Self::Hard,
            "expert" => Self::Expert,
            "expertplus" | "expert+" => Self::ExpertPlus,
            _ => return None,
        })
    }

    /// v2 `_difficultyRank`.
    pub fn from_rank(rank: i64) -> Option<Self> {
        Some(match rank {
            1 => Self::Easy,
            3 => Self::Normal,
            5 => Self::Hard,
            7 => Self::Expert,
            9 => Self::ExpertPlus,
            _ => return None,
        })
    }

    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Hard => "Hard",
            Self::Expert => "Expert",
            Self::ExpertPlus => "Expert+",
        }
    }
}

/// Characteristics we can play. 360/90-degree maps need rotation support (a stretch goal);
/// Lightshow has no notes.
pub fn is_playable_characteristic(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "standard" | "onesaber" | "noarrows" | "lawless" | "legacy")
}

#[derive(Debug, Clone, PartialEq)]
pub struct DifficultyInfo {
    pub characteristic: String,
    pub difficulty: Difficulty,
    pub beatmap_file: String,
    /// v4 only: the file with this difficulty's lighting (shared between difficulties).
    pub lightshow_file: Option<String>,
    /// Note jump movement speed (m/s). 0 means "use the default for this difficulty".
    pub njs: f64,
    /// Note jump start beat offset.
    pub offset: f64,
    /// Custom display name set by the mapper.
    pub label: Option<String>,
    /// Mods this difficulty needs (Noodle Extensions, Mapping Extensions, ...).
    pub requirements: Vec<String>,
    pub mappers: Vec<String>,
    /// The mapper's own colours (Info.dat colour scheme, then SongCore custom colours on top).
    pub colors: MapColors,
}

/// RGB 0..1 as the map writes it (the same space as the colour settings).
pub type MapRgb = [f32; 3];

/// Colours a map asks for; `None` = the player's own. All [left, right].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MapColors {
    pub sabers: [Option<MapRgb>; 2],
    pub lights: [Option<MapRgb>; 2],
    pub lights_boost: [Option<MapRgb>; 2],
}

impl MapColors {
    /// Sets nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Fields set in `top` replace those here.
    pub fn overlay(mut self, top: MapColors) -> Self {
        for k in 0..2 {
            self.sabers[k] = top.sabers[k].or(self.sabers[k]);
            self.lights[k] = top.lights[k].or(self.lights[k]);
            self.lights_boost[k] = top.lights_boost[k].or(self.lights_boost[k]);
        }
        self
    }

    /// Left and right swapped (left-handed play mirrors the map).
    pub fn swapped(self) -> Self {
        let swap = |[a, b]: [Option<MapRgb>; 2]| [b, a];
        Self { sabers: swap(self.sabers), lights: swap(self.lights), lights_boost: swap(self.lights_boost) }
    }
}

impl DifficultyInfo {
    /// Playable here: a characteristic we support and no mod requirements.
    pub fn is_playable(&self) -> bool {
        is_playable_characteristic(&self.characteristic) && self.requirements.is_empty()
    }

    /// Difficulty name, with the custom label in brackets if there is one.
    pub fn display_name(&self) -> String {
        match &self.label {
            Some(l) if !l.trim().is_empty() => format!("{} ({})", self.difficulty.label(), l.trim()),
            _ => self.difficulty.label().to_string(),
        }
    }
}

/// Songs are evened out toward this loudness (LUFS). Most maps carry no loudness at all and
/// play unchanged, so this sits near where typical (loud) map audio is mastered, keeping those
/// maps and the measured ones at about the same level.
pub const REFERENCE_LUFS: f64 = -10.0;
/// The loudness correction never exceeds this (dB).
pub const MAX_LOUDNESS_GAIN_DB: f64 = 6.0;

/// Everything from Info.dat.
#[derive(Debug, Clone, PartialEq)]
pub struct MapInfo {
    /// Info.dat schema version, e.g. "2.1.0" or "4.0.1".
    pub version: String,
    pub song_name: String,
    pub song_sub_name: String,
    pub song_author: String,
    pub mapper: String,
    pub bpm: f64,
    pub song_file: String,
    pub cover_file: Option<String>,
    /// v4 only: the BPM/audio-data file shared by all difficulties.
    pub audio_data_file: Option<String>,
    pub preview_start: f64,
    pub preview_duration: f64,
    pub environment: String,
    /// v2 `_songTimeOffset` (s): the audio starts this much later than the beatmap's time 0.
    pub song_time_offset: f64,
    /// v4 `audio.lufs`: the song's integrated loudness (LUFS), if the map says (0 = unknown).
    pub lufs: Option<f64>,
    /// In file order.
    pub difficulties: Vec<DifficultyInfo>,
}

impl MapInfo {
    /// Song name plus sub-name, if any.
    pub fn title(&self) -> String {
        if self.song_sub_name.trim().is_empty() {
            self.song_name.clone()
        } else {
            format!("{} {}", self.song_name, self.song_sub_name)
        }
    }

    /// How much later than the beatmap the audio starts (s): `song_time_offset`, ignored if
    /// it's junk (more than half a minute either way).
    pub fn audio_offset(&self) -> f64 {
        let o = self.song_time_offset;
        if o.is_finite() && o.abs() <= 30.0 { o } else { 0.0 }
    }

    /// Volume change (dB) that brings the song to a common loudness, when the map says how
    /// loud it is: toward [`REFERENCE_LUFS`], at most [`MAX_LOUDNESS_GAIN_DB`] either way.
    /// Maps that don't say play as they are.
    pub fn loudness_gain_db(&self) -> f32 {
        match self.lufs {
            Some(l) if l.is_finite() && l < 0.0 => (REFERENCE_LUFS - l).clamp(-MAX_LOUDNESS_GAIN_DB, MAX_LOUDNESS_GAIN_DB) as f32,
            _ => 0.0,
        }
    }

    /// Difficulties we can play: known characteristic, no mod requirements.
    pub fn playable_difficulties(&self) -> impl Iterator<Item = &DifficultyInfo> {
        self.difficulties.iter().filter(|d| d.is_playable())
    }

    /// Default pick: the hardest playable Standard difficulty, else any playable one.
    pub fn default_difficulty(&self) -> Option<&DifficultyInfo> {
        let standard = self
            .playable_difficulties()
            .filter(|d| d.characteristic.eq_ignore_ascii_case("standard"))
            .max_by_key(|d| d.difficulty);
        standard.or_else(|| self.playable_difficulties().max_by_key(|d| d.difficulty))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schema {
    V2,
    V3,
    V4,
}

/// One difficulty's objects, sorted by beat, plus its timing.
#[derive(Debug, Clone, PartialEq)]
pub struct Beatmap {
    pub schema: Schema,
    /// Exact version string from the file.
    pub version: String,
    pub notes: Vec<Note>,
    pub bombs: Vec<Bomb>,
    pub walls: Vec<Wall>,
    pub arcs: Vec<Arc>,
    pub chains: Vec<Chain>,
    /// Sorted by beat. v4 maps get these from the lightshow file.
    pub lights: Vec<LightEvent>,
    pub bpm_changes: Vec<BpmChange>,
    /// v4.1 note jump speed changes, sorted by beat.
    pub njs_events: Vec<NjsEvent>,
    pub timing: BpmMap,
    /// Things we skipped or clamped while loading (shown in logs / the song browser).
    pub warnings: Vec<String>,
}

impl Beatmap {
    /// A chart with no objects and constant tempo.
    pub fn empty(schema: Schema, version: String, bpm: f64) -> Self {
        Self {
            schema,
            version,
            notes: Vec::new(),
            bombs: Vec::new(),
            walls: Vec::new(),
            arcs: Vec::new(),
            chains: Vec::new(),
            lights: Vec::new(),
            bpm_changes: Vec::new(),
            njs_events: Vec::new(),
            timing: BpmMap::constant(bpm),
            warnings: Vec::new(),
        }
    }

    /// Sort every object list by beat.
    pub fn sort(&mut self) {
        self.notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.bombs.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.walls.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.arcs.sort_by(|a, b| a.head.beat.total_cmp(&b.head.beat));
        self.chains.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.lights.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.njs_events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    }

    /// Beat of the last object (0 for an empty map).
    pub fn last_beat(&self) -> f64 {
        let notes = self.notes.iter().map(|n| n.beat);
        let bombs = self.bombs.iter().map(|b| b.beat);
        let walls = self.walls.iter().map(|w| w.beat + w.duration);
        let arcs = self.arcs.iter().map(|a| a.tail.beat);
        let chains = self.chains.iter().map(|c| c.tail_beat);
        notes.chain(bombs).chain(walls).chain(arcs).chain(chains).fold(0.0, f64::max)
    }

    /// Song time of the first and last color note, in seconds.
    pub fn note_span_seconds(&self) -> Option<(f64, f64)> {
        let first = self.notes.first()?;
        let last = self.notes.last()?;
        Some((self.timing.beat_to_seconds(first.beat), self.timing.beat_to_seconds(last.beat)))
    }

    /// Notes per second over the span from the first note to the last.
    pub fn nps(&self) -> f64 {
        match self.note_span_seconds() {
            Some((a, b)) if b - a > 0.0 => self.notes.len() as f64 / (b - a),
            _ => 0.0,
        }
    }
}

/// The characteristics in `diffs`, in first-seen order.
pub fn characteristics(diffs: &[DifficultyInfo]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for d in diffs {
        if !out.iter().any(|c| c.eq_ignore_ascii_case(&d.characteristic)) {
            out.push(&d.characteristic);
        }
    }
    out
}

/// Indices of the difficulties sharing `diffs[current]`'s characteristic, easiest first.
pub fn same_characteristic(diffs: &[DifficultyInfo], current: usize) -> Vec<usize> {
    let Some(cur) = diffs.get(current) else { return Vec::new() };
    let mut out: Vec<usize> =
        (0..diffs.len()).filter(|&i| diffs[i].characteristic.eq_ignore_ascii_case(&cur.characteristic)).collect();
    out.sort_by_key(|&i| (diffs[i].difficulty, i));
    out
}

/// The next (`dir` > 0) or previous difficulty of the same characteristic, wrapping around.
pub fn step_difficulty(diffs: &[DifficultyInfo], current: usize, dir: i32) -> usize {
    let same = same_characteristic(diffs, current);
    let Some(pos) = same.iter().position(|&i| i == current) else { return current };
    same[(pos as i32 + dir).rem_euclid(same.len() as i32) as usize]
}

/// Switch to the next or previous characteristic, keeping the difficulty level when it has
/// one, else the closest level below it, else its easiest.
pub fn step_characteristic(diffs: &[DifficultyInfo], current: usize, dir: i32) -> usize {
    let chars = characteristics(diffs);
    let Some(cur) = diffs.get(current) else { return current };
    let Some(pos) = chars.iter().position(|c| c.eq_ignore_ascii_case(&cur.characteristic)) else { return current };
    let next = chars[(pos as i32 + dir).rem_euclid(chars.len() as i32) as usize];
    let level = cur.difficulty;
    let candidates = || (0..diffs.len()).filter(|&i| diffs[i].characteristic.eq_ignore_ascii_case(next));
    candidates()
        .filter(|&i| diffs[i].difficulty <= level)
        .max_by_key(|&i| diffs[i].difficulty)
        .or_else(|| candidates().min_by_key(|&i| diffs[i].difficulty))
        .unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test difficulty with no extras.
    fn d(characteristic: &str, difficulty: Difficulty) -> DifficultyInfo {
        DifficultyInfo {
            characteristic: characteristic.into(),
            difficulty,
            beatmap_file: String::new(),
            lightshow_file: None,
            njs: 0.0,
            offset: 0.0,
            label: None,
            requirements: Vec::new(),
            mappers: Vec::new(),
            colors: MapColors::default(),
        }
    }

    #[test]
    fn steps_through_difficulties_and_characteristics() {
        use Difficulty::*;
        // Info.dat order isn't always easiest-first.
        let diffs = [d("Standard", Expert), d("Standard", Easy), d("Standard", ExpertPlus), d("OneSaber", Hard), d("NoArrows", ExpertPlus)];
        assert_eq!(characteristics(&diffs), vec!["Standard", "OneSaber", "NoArrows"]);
        assert_eq!(same_characteristic(&diffs, 0), vec![1, 0, 2]);
        assert_eq!(step_difficulty(&diffs, 0, 1), 2);
        assert_eq!(step_difficulty(&diffs, 2, 1), 1); // wraps
        assert_eq!(step_difficulty(&diffs, 1, -1), 2);
        assert_eq!(step_difficulty(&diffs, 3, 1), 3); // the only one
        // Expert → OneSaber has only Hard (below): take it.
        assert_eq!(step_characteristic(&diffs, 0, 1), 3);
        // Hard → NoArrows has only Expert+ (above): take its easiest.
        assert_eq!(step_characteristic(&diffs, 3, 1), 4);
        // Expert+ → Standard keeps Expert+; backwards wraps to the last.
        assert_eq!(step_characteristic(&diffs, 4, 1), 2);
        assert_eq!(step_characteristic(&diffs, 0, -1), 4);
        assert_eq!(step_characteristic(&[], 0, 1), 0);
    }
}
