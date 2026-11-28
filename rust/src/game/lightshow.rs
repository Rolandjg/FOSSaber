//! The light show (M9): what each light group of the arena shows at a moment of the song,
//! worked out from the map's basic lighting events ([`LightEvent`]).
//!
//! Everything is a pure function of song time (no state stepped per frame), so seeks,
//! restarts and pauses need no special handling:
//! - **Groups** (back lasers, rings, left/right lasers, centre lights, left/right extra lights):
//!   the last event at or
//!   before `t` decides the colour and brightness. *On* holds; *flash* bursts brighter (and a
//!   little whiter) and settles back; *fade* bursts and dies out; *off* is dark. If the *next*
//!   event is a *transition*, the light blends from what it shows now into that event's colour,
//!   arriving on its beat.
//! - **Colour boost** swaps in the brighter palette for every light while it's on.
//! - **Ring spin** turns the rings one step, ring by ring with a small delay so the spin ripples
//!   down the tunnel; **ring zoom** toggles the rings between close together and spread out.
//! - **Laser speed** sets the left or right lasers sweeping; each event restarts them from a new
//!   (deterministic, hashed) phase, and speed 0 brings them back to rest.
//! - **Extra lights** (types 6/7, 10/11) only exist in some environments; a map that never uses
//!   them shows the left/right lasers' light there instead ([`LightShow::group`]).
//! - **Back scanners** re-aim on every back-laser cue ([`LightShow::back_cue`],
//!   [`scanner_target`]): each cue picks a new pattern and the beams swing over to it.
//!
//! *Reduce flashing* plays flashes as plain *on*, fades as a slow linear fade with no burst,
//! caps the brightness, and the arena then low-passes every colour ([`smooth_toward`]), so
//! nothing changes faster than a few times a second.
//!
//! Maps without basic lighting (v3 maps lit only with group events, v4 maps without a
//! lightshow file) get a simple show made from their notes ([`auto_lights`]).

use crate::game::bpm_map::BpmMap;
use crate::maps::model::{Beatmap, Hand, LightAction, LightColor, LightEffect, LightEvent, LightGroup};

/// The lighting events a map plays: its own if it has any group lights, else ones made from
/// its notes (`true` = made). Sorted by beat.
pub fn events_for_map(map: &Beatmap) -> (Vec<LightEvent>, bool) {
    let has_lights = map.lights.iter().any(|e| matches!(e.effect, LightEffect::Light { .. }));
    let (mut events, generated) = if has_lights { (map.lights.clone(), false) } else { (auto_lights(map), true) };
    // Stable: events on the same beat keep their order (the show reads them per group).
    events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    (events, generated)
}

/// Linear RGB; components may exceed 1 (HDR brightness).
pub type Rgb = [f32; 3];

pub const BLACK: Rgb = [0.0; 3];
const WHITE: Rgb = [0.9, 0.9, 0.95];

/// A flash peaks this much above its brightness (×), and the burst decays with this time constant (s).
const FLASH_PEAK: f32 = 1.0;
const FLASH_DECAY: f32 = 0.15;
/// How much of the burst is white.
const FLASH_WHITEN: f32 = 0.35;
/// A fade is dark after this long (s); with reduce flashing it takes the longer time.
const FADE_TIME: f32 = 1.5;
const CALM_FADE_TIME: f32 = 2.5;
/// Reduce flashing: no light is brighter than this.
const CALM_MAX: f32 = 1.0;

/// One ring spin turns this far (rad): 1/8 turn, which an octagon ring takes back to its own shape.
pub const RING_STEP: f32 = std::f32::consts::TAU / 8.0;
/// Duration of one ring's spin step (s).
const RING_SPIN_TIME: f64 = 1.2;
/// Each ring further down the tunnel starts its turn this much later (s).
const RING_STAGGER: f64 = 0.06;
/// Duration of a zoom in or out (s).
const RING_ZOOM_TIME: f64 = 1.0;
/// Laser sweep rate per unit of event speed (rad/s of phase).
const LASER_RATE: f64 = 1.1;

/// The colours the lights use: the saber colours, white, and their boosted versions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub colors: [Rgb; 2],
    pub boost: [Rgb; 2],
}

impl Palette {
    /// From the [left, right] saber colours. Boosted colours are paler and brighter.
    pub fn from_hands(colors: [Rgb; 2]) -> Self {
        Self::new(colors, [None, None])
    }

    /// From [left, right] light colours and, where the map gives them, its own boost colours
    /// (the rest are made paler and brighter).
    pub fn new(colors: [Rgb; 2], boost: [Option<Rgb>; 2]) -> Self {
        let made = |k: usize| scale(lerp(colors[k], [1.0; 3], 0.25), 1.35);
        Self { colors, boost: [boost[0].unwrap_or_else(|| made(0)), boost[1].unwrap_or_else(|| made(1))] }
    }

    /// Colour for an event's colour slot, from the boosted set if `boosted` (white never boosts).
    fn get(&self, color: LightColor, boosted: bool) -> Rgb {
        let set = if boosted { &self.boost } else { &self.colors };
        match color {
            LightColor::Left => set[0],
            LightColor::Right => set[1],
            LightColor::White => WHITE,
        }
    }
}

/// A light event for one group, with its beat converted to song time `t` (s).
#[derive(Debug, Clone, Copy, PartialEq)]
struct GroupEvent {
    t: f64,
    action: LightAction,
    color: LightColor,
    brightness: f32,
}

/// All lighting events of a map, bucketed by kind and in song seconds, ready for lookups by time.
#[derive(Debug, Clone, Default)]
pub struct LightShow {
    /// Indexed by [`LightGroup::index`].
    groups: [Vec<GroupEvent>; LightGroup::COUNT],
    /// (time, on)
    boosts: Vec<(f64, bool)>,
    spins: Vec<f64>,
    zooms: Vec<f64>,
    /// [left, right]: (time, speed)
    lasers: [Vec<(f64, f32)>; 2],
    /// The map had no basic lighting, so this show was made from its notes.
    pub generated: bool,
}

impl LightShow {
    /// Bucket the events per group/effect, converting beats to seconds.
    /// `lights` sorted by beat (as [`Beatmap::lights`] is).
    pub fn new(lights: &[LightEvent], timing: &BpmMap) -> Self {
        let mut show = Self::default();
        for e in lights {
            let t = timing.beat_to_seconds(e.beat);
            match e.effect {
                LightEffect::Light { group, action, color, brightness } => {
                    show.groups[group.index()].push(GroupEvent { t, action, color, brightness });
                }
                LightEffect::Boost(on) => show.boosts.push((t, on)),
                LightEffect::RingSpin => show.spins.push(t),
                LightEffect::RingZoom => show.zooms.push(t),
                LightEffect::LaserSpeed { hand, speed } => show.lasers[hand as usize].push((t, speed)),
            }
        }
        show
    }

    /// The map's own lighting, or a show made from its notes if it has none.
    pub fn for_map(map: &Beatmap) -> Self {
        let (events, generated) = events_for_map(map);
        let mut show = Self::new(&events, &map.timing);
        show.generated = generated;
        show
    }

    /// No group light events at all.
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(Vec::is_empty)
    }

    /// The events `group` plays: its own, or for an extra group the map never uses, the
    /// matching side's lasers.
    fn events_of(&self, group: LightGroup) -> &[GroupEvent] {
        let own = &self.groups[group.index()];
        let stand_in = match group {
            LightGroup::LeftExtra => LightGroup::LeftLasers,
            LightGroup::RightExtra => LightGroup::RightLasers,
            _ => return own,
        };
        if own.is_empty() { &self.groups[stand_in.index()] } else { own }
    }

    /// The latest back-laser cue (any event but *off*) at or before `t`: its number, counting
    /// from 1, and the seconds since it. `None` before the first.
    pub fn back_cue(&self, t: f64) -> Option<(usize, f64)> {
        let events = &self.groups[LightGroup::BackLasers.index()];
        let i = events.partition_point(|e| e.t <= t);
        let k = events[..i].iter().rposition(|e| e.action != LightAction::Off)?;
        Some((k + 1, t - events[k].t))
    }

    /// Colour boost is on at `t` (the last boost event at or before `t` says so).
    pub fn boosted(&self, t: f64) -> bool {
        let i = self.boosts.partition_point(|b| b.0 <= t);
        i > 0 && self.boosts[i - 1].1
    }

    /// What `group` shows at `t`: a linear colour scaled by its brightness (may exceed 1).
    pub fn group(&self, group: LightGroup, t: f64, palette: &Palette, calm: bool) -> Rgb {
        let events = self.events_of(group);
        let i = events.partition_point(|e| e.t <= t);
        let boosted = self.boosted(t);
        // Last event at or before `t` (decides the current look) and the one after it.
        let prev = i.checked_sub(1).map(|k| events[k]);
        let next = events.get(i);
        let now = match prev {
            Some(e) => state(e, (t - e.t) as f32, palette.get(e.color, boosted), calm),
            None => BLACK,
        };
        match (prev, next) {
            // An upcoming transition: blend from the current look into its colour by its time.
            (Some(prev), Some(next)) if next.action == LightAction::Transition && next.t > prev.t => {
                let k = ((t - prev.t) / (next.t - prev.t)) as f32;
                let max_brightness = if calm { CALM_MAX } else { f32::MAX };
                let target = scale(palette.get(next.color, boosted), next.brightness.min(max_brightness));
                lerp(now, target, k.clamp(0.0, 1.0))
            }
            _ => now,
        }
    }

    /// How far ring `ring` (0 = nearest) has turned at `t` (rad, 0..TAU).
    pub fn ring_spin(&self, t: f64, ring: usize) -> f32 {
        let t = t - ring as f64 * RING_STAGGER;
        // Spins that have started, and those that have fully finished.
        let started = self.spins.partition_point(|&s| s <= t);
        let done = self.spins.partition_point(|&s| s <= t - RING_SPIN_TIME);
        // Fractional progress of the spins still in motion.
        let in_progress = &self.spins[done..started];
        let partial: f32 = in_progress.iter().map(|&s| ease_out(((t - s) / RING_SPIN_TIME) as f32)).sum();
        // 8 steps make a full turn, so finished steps wrap mod 8.
        ((done % 8) as f32 + partial) * RING_STEP
    }

    /// 0 = rings at their normal spacing, 1 = zoomed out (spread apart), eased in between.
    pub fn ring_zoom(&self, t: f64) -> f32 {
        let i = self.zooms.partition_point(|&s| s <= t);
        if i == 0 {
            return 0.0;
        }
        // Odd event count: zooming out (to 1); even: back in (to 0).
        let to = (i % 2) as f32;
        let k = ease_out(((t - self.zooms[i - 1]) / RING_ZOOM_TIME) as f32);
        lerp1(1.0 - to, to, k)
    }

    /// The sweep of laser `laser` of the `hand` group at `t`, from -1 to 1 (0 = at rest).
    pub fn laser_sweep(&self, hand: Hand, t: f64, laser: usize) -> f32 {
        let events = &self.lasers[hand as usize];
        let i = events.partition_point(|e| e.0 <= t);
        let Some(&(start, speed)) = i.checked_sub(1).map(|k| &events[k]) else { return 0.0 };
        if speed <= 0.0 {
            return 0.0;
        }
        // Random-looking but deterministic start phase per (event, laser, hand).
        let seed = i as u32 * 31 + laser as u32 * 7 + hand as u32 * 1013;
        let offset = hash01(seed) as f64 * std::f64::consts::TAU;
        let direction = if laser % 2 == 0 { 1.0 } else { -1.0 };
        (offset + direction * speed as f64 * LASER_RATE * (t - start)).sin() as f32
    }
}

/// The back scanners swing to a new cue's pattern in this long (s).
const SCANNER_SWING: f64 = 0.35;
/// No scanner aims lower than this inside the player's zone (|x| < `SCANNER_CLEAR_X`), so the
/// beams pass beside or over the head instead of straight into the eyes (m).
const SCANNER_CLEAR_X: f32 = 2.5;
const SCANNER_CLEAR_Y: f32 = 4.5;

/// Where back scanner `k` of `n` aims, as a point (x, y) in metres on the plane across the
/// player (z = 0, y up from the track): the pattern of cue `cue` (from [`LightShow::back_cue`],
/// 0 = none yet), swung over from the previous cue's in [`SCANNER_SWING`] after `since` seconds.
/// `t` (song s) adds a slow drift so held beams aren't frozen.
pub fn scanner_target(cue: usize, since: f64, k: usize, n: usize, t: f64) -> (f32, f32) {
    let to = scanner_pattern(cue, k, n, t);
    let from = scanner_pattern(cue.saturating_sub(1), k, n, t);
    let swing = ease_out((since / SCANNER_SWING) as f32);
    let x = lerp1(from.0, to.0, swing);
    let y = lerp1(from.1, to.1, swing);
    // Keep out of the player's face, whatever the blend.
    let y = if x.abs() < SCANNER_CLEAR_X { y.max(SCANNER_CLEAR_Y) } else { y };
    (x, y)
}

/// One cue's scanner pattern (before the face clearance): a converge over the head, a wide
/// fan, a criss-cross, or a parallel sweep, picked by hashing the cue number.
fn scanner_pattern(cue: usize, k: usize, n: usize, t: f64) -> (f32, f32) {
    let u = (k as f32 + 0.5) / n.max(1) as f32 - 0.5; // -0.5..0.5 across the emitters
    let drift = (t * 0.7 + k as f64 * 1.3).sin() as f32 * 0.6;
    if cue == 0 {
        // Resting: a loose fan high overhead.
        return (u * 14.0 + drift, 7.0);
    }
    let seed = hash01(cue as u32 * 2654 + 17);
    let flip = if hash01(cue as u32 * 977 + 5) < 0.5 { 1.0 } else { -1.0 };
    match (seed * 4.0) as u32 {
        // All meet in a point above the player, slightly to one side.
        0 => (flip * 1.5 + u * 2.0 + drift, 6.0 + u.abs() * 2.0),
        // A wide fan at about head height, beams passing either side.
        1 => (u * 22.0 + drift, 2.5 + (k % 2) as f32 * 1.5),
        // Criss-cross: each beam lands on the far side from where it starts.
        2 => (-u * 18.0 * flip + drift, 3.0 + (k % 3) as f32 * 1.5),
        // Parallel sweep: the whole set slides across together.
        _ => (flip * 9.0 * (t * 1.6).sin() as f32 + u * 3.0, 3.0 + (k % 3) as f32 * 1.8),
    }
}

/// What one event shows `dt` seconds after it.
fn state(e: GroupEvent, dt: f32, color: Rgb, calm: bool) -> Rgb {
    let b = if calm { e.brightness.min(CALM_MAX) } else { e.brightness };
    // Exponentially decaying extra brightness for flash/fade.
    let burst = FLASH_PEAK * (-dt / FLASH_DECAY).exp();
    match (e.action, calm) {
        (LightAction::Off, _) => BLACK,
        (LightAction::On | LightAction::Transition, _) | (LightAction::Flash, true) => scale(color, b),
        (LightAction::Flash, false) => scale(lerp(color, WHITE, FLASH_WHITEN * burst), b * (1.0 + burst)),
        (LightAction::Fade, false) => {
            // Remaining fraction, squared for a faster tail.
            let left = (1.0 - dt / FADE_TIME).max(0.0);
            scale(lerp(color, WHITE, FLASH_WHITEN * burst), b * (1.0 + burst) * left * left)
        }
        (LightAction::Fade, true) => scale(color, b * (1.0 - dt / CALM_FADE_TIME).max(0.0)),
    }
}

/// Reduce flashing: move `current` toward `target` with a 0.3 s time constant.
pub fn smooth_toward(current: Rgb, target: Rgb, dt: f32) -> Rgb {
    const TAU: f32 = 0.3;
    lerp(current, target, 1.0 - (-dt.max(0.0) / TAU).exp())
}

/// A simple show for maps that have no lighting of their own: each side's lasers flash with
/// that saber's notes, the back lasers and rings pulse on every bar (4 beats) in alternating
/// colours, the centre lights hold the other colour, the rings spin every other bar and the
/// side lasers sweep slowly. Everything fades out a beat after the last note.
pub fn auto_lights(map: &Beatmap) -> Vec<LightEvent> {
    let (Some(first), Some(last)) = (map.notes.first(), map.notes.last()) else { return Vec::new() };
    let mut out = Vec::new();
    // Helpers: append an event; build a group light effect.
    let mut push = |beat: f64, effect: LightEffect| out.push(LightEvent { beat, effect });
    let light = |group, action, color, brightness| LightEffect::Light { group, action, color, brightness };
    let start = first.beat.floor();
    push(start, LightEffect::LaserSpeed { hand: Hand::Left, speed: 1.0 });
    push(start, LightEffect::LaserSpeed { hand: Hand::Right, speed: 1.0 });

    let mut last_flash = [f64::NEG_INFINITY; 2];
    for n in &map.notes {
        let k = n.hand as usize;
        // At most one flash per side per quarter beat.
        if n.beat - last_flash[k] >= 0.25 {
            last_flash[k] = n.beat;
            let (group, color) = match n.hand {
                Hand::Left => (LightGroup::LeftLasers, LightColor::Left),
                Hand::Right => (LightGroup::RightLasers, LightColor::Right),
            };
            push(n.beat, light(group, LightAction::Flash, color, 0.8));
        }
    }

    let mut bar = 0;
    let mut beat = start;
    while beat <= last.beat {
        let (a, b) = if bar % 2 == 0 { (LightColor::Left, LightColor::Right) } else { (LightColor::Right, LightColor::Left) };
        push(beat, light(LightGroup::BackLasers, LightAction::Flash, a, 0.9));
        push(beat, light(LightGroup::RingLights, LightAction::Fade, b, 0.7));
        push(beat, light(LightGroup::CenterLights, LightAction::On, b, 0.5));
        if bar % 2 == 0 {
            push(beat, LightEffect::RingSpin);
        }
        bar += 1;
        beat += 4.0;
    }

    let end = last.beat + 1.0;
    for g in LightGroup::ALL {
        push(end, light(g, LightAction::Fade, LightColor::White, 0.6));
    }
    push(end, LightEffect::LaserSpeed { hand: Hand::Left, speed: 0.0 });
    push(end, LightEffect::LaserSpeed { hand: Hand::Right, speed: 0.0 });
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    out
}

/// Per-channel linear blend from `a` (k = 0) to `b` (k = 1).
pub fn lerp(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [lerp1(a[0], b[0], k), lerp1(a[1], b[1], k), lerp1(a[2], b[2], k)]
}

/// Multiply every channel by `k`.
pub fn scale(c: Rgb, k: f32) -> Rgb {
    c.map(|v| v * k)
}

/// Scalar linear blend.
fn lerp1(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Cubic ease-out on 0..1 (clamped).
fn ease_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// A hash of `n` in [0, 1) (integer mix, top 24 bits as the fraction).
fn hash01(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::model::{CutDirection, Note, Schema};

    const RED: Rgb = [1.0, 0.0, 0.0];
    const BLUE: Rgb = [0.0, 0.0, 1.0];

    /// Red/blue test palette.
    fn palette() -> Palette {
        Palette::from_hands([RED, BLUE])
    }

    /// Event at `beat`.
    fn ev(beat: f64, effect: LightEffect) -> LightEvent {
        LightEvent { beat, effect }
    }

    /// Back-laser light effect.
    fn light(action: LightAction, color: LightColor, brightness: f32) -> LightEffect {
        LightEffect::Light { group: LightGroup::BackLasers, action, color, brightness }
    }

    /// 60 BPM: a beat is a second.
    fn show(events: &[LightEvent]) -> LightShow {
        LightShow::new(events, &BpmMap::constant(60.0))
    }

    /// Back-laser colour at `t`.
    fn back(s: &LightShow, t: f64, calm: bool) -> Rgb {
        s.group(LightGroup::BackLasers, t, &palette(), calm)
    }

    /// Colours equal within 1e-4.
    fn close(a: Rgb, b: Rgb) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn on_off_and_dark_before_the_first_event() {
        let s = show(&[ev(1.0, light(LightAction::On, LightColor::Left, 0.5)), ev(3.0, light(LightAction::Off, LightColor::Right, 1.0))]);
        assert_eq!(back(&s, 0.5, false), BLACK);
        assert!(close(back(&s, 1.0, false), [0.5, 0.0, 0.0]));
        assert!(close(back(&s, 2.9, false), [0.5, 0.0, 0.0]));
        assert_eq!(back(&s, 3.0, false), BLACK);
        // Other groups saw nothing.
        assert_eq!(s.group(LightGroup::RingLights, 2.0, &palette(), false), BLACK);
    }

    #[test]
    fn flash_bursts_whiter_then_settles() {
        let s = show(&[ev(1.0, light(LightAction::Flash, LightColor::Right, 1.0))]);
        let peak = back(&s, 1.0, false);
        assert!(peak[2] > 1.9, "{peak:?}"); // twice as bright
        assert!(peak[0] > 0.5, "whiter: {peak:?}");
        assert!(close(back(&s, 3.0, false), BLUE), "{:?}", back(&s, 3.0, false));
        // Reduce flashing: just on.
        assert!(close(back(&s, 1.0, true), BLUE));
    }

    #[test]
    fn fade_dies_out() {
        let s = show(&[ev(1.0, light(LightAction::Fade, LightColor::Left, 1.0))]);
        assert!(back(&s, 1.0, false)[0] > 1.9);
        let mid = back(&s, 1.75, false)[0];
        assert!(mid > 0.0 && mid < 0.5, "{mid}");
        assert_eq!(back(&s, 1.0 + FADE_TIME as f64, false), BLACK);
        // Reduce flashing: no burst, a slow linear fade.
        assert!(close(back(&s, 1.0, true), RED));
        assert!(close(back(&s, 1.0 + CALM_FADE_TIME as f64 / 2.0, true), [0.5, 0.0, 0.0]));
    }

    #[test]
    fn transitions_blend_into_the_next_event() {
        let s = show(&[
            ev(0.0, light(LightAction::On, LightColor::Left, 1.0)),
            ev(2.0, light(LightAction::Transition, LightColor::Right, 1.0)),
            ev(4.0, light(LightAction::Transition, LightColor::Left, 0.0)),
        ]);
        assert!(close(back(&s, 1.0, false), [0.5, 0.0, 0.5]));
        assert!(close(back(&s, 2.0, false), BLUE));
        // Then on to the next transition (to dark).
        assert!(close(back(&s, 3.0, false), [0.0, 0.0, 0.5]));
        assert!(close(back(&s, 5.0, false), BLACK));
        // From off, a transition fades in.
        let s = show(&[ev(0.0, light(LightAction::Off, LightColor::Left, 1.0)), ev(1.0, light(LightAction::Transition, LightColor::Right, 1.0))]);
        assert!(close(back(&s, 0.5, false), [0.0, 0.0, 0.5]));
    }

    #[test]
    fn boost_swaps_the_palette() {
        let s = show(&[ev(0.0, light(LightAction::On, LightColor::Left, 1.0)), ev(1.0, LightEffect::Boost(true)), ev(2.0, LightEffect::Boost(false))]);
        assert!(close(back(&s, 0.5, false), RED));
        let boosted = back(&s, 1.5, false);
        assert!(boosted[0] > 1.0 && boosted[1] > 0.1, "{boosted:?}");
        assert!(close(back(&s, 2.5, false), RED));
        // White isn't boosted.
        let s = show(&[ev(0.0, light(LightAction::On, LightColor::White, 1.0)), ev(0.0, LightEffect::Boost(true))]);
        assert!(close(back(&s, 1.0, false), WHITE));
    }

    #[test]
    fn calm_caps_brightness() {
        let s = show(&[ev(0.0, light(LightAction::On, LightColor::Left, 2.0))]);
        assert!(close(back(&s, 1.0, false), [2.0, 0.0, 0.0]));
        assert!(close(back(&s, 1.0, true), RED));
    }

    #[test]
    fn rings_spin_in_steps_and_ripple() {
        let s = show(&[ev(1.0, LightEffect::RingSpin), ev(5.0, LightEffect::RingSpin)]);
        assert_eq!(s.ring_spin(0.9, 0), 0.0);
        let mid = s.ring_spin(1.3, 0);
        assert!(mid > 0.0 && mid < RING_STEP);
        assert!((s.ring_spin(3.0, 0) - RING_STEP).abs() < 1e-5);
        // A ring further down starts later.
        assert!(s.ring_spin(1.1, 4) < s.ring_spin(1.1, 0));
        assert!((s.ring_spin(9.0, 4) - 2.0 * RING_STEP).abs() < 1e-5);
        // Eight steps are a full turn.
        let many: Vec<LightEvent> = (0..9).map(|k| ev(k as f64 * 2.0, LightEffect::RingSpin)).collect();
        assert!((show(&many).ring_spin(100.0, 0) - RING_STEP).abs() < 1e-5);
    }

    #[test]
    fn ring_zoom_toggles() {
        let s = show(&[ev(1.0, LightEffect::RingZoom), ev(4.0, LightEffect::RingZoom)]);
        assert_eq!(s.ring_zoom(0.0), 0.0);
        assert!(s.ring_zoom(1.3) > 0.0 && s.ring_zoom(1.3) < 1.0);
        assert!((s.ring_zoom(3.0) - 1.0).abs() < 1e-6);
        assert!(s.ring_zoom(6.0).abs() < 1e-6);
    }

    #[test]
    fn lasers_sweep_from_a_fresh_phase_and_rest_at_zero() {
        let s = show(&[
            ev(1.0, LightEffect::LaserSpeed { hand: Hand::Left, speed: 3.0 }),
            ev(5.0, LightEffect::LaserSpeed { hand: Hand::Left, speed: 0.0 }),
        ]);
        assert_eq!(s.laser_sweep(Hand::Left, 0.5, 0), 0.0);
        let a = s.laser_sweep(Hand::Left, 2.0, 0);
        let b = s.laser_sweep(Hand::Left, 2.1, 0);
        assert!(a != b && a.abs() <= 1.0);
        // Lasers in a group don't move in lockstep.
        assert!(s.laser_sweep(Hand::Left, 2.0, 1) != a);
        assert_eq!(s.laser_sweep(Hand::Left, 6.0, 0), 0.0);
        assert_eq!(s.laser_sweep(Hand::Right, 2.0, 0), 0.0);
        // Deterministic: the same time gives the same sweep (seeks just work).
        assert_eq!(s.laser_sweep(Hand::Left, 2.0, 0), a);
    }

    #[test]
    fn extra_lights_stand_in_for_the_side_lasers_until_used() {
        let side = |group| LightEffect::Light { group, action: LightAction::On, color: LightColor::Left, brightness: 1.0 };
        let s = show(&[ev(0.0, side(LightGroup::LeftLasers))]);
        assert!(close(s.group(LightGroup::LeftExtra, 1.0, &palette(), false), RED));
        assert_eq!(s.group(LightGroup::RightExtra, 1.0, &palette(), false), BLACK);
        // Once the map lights them itself, they follow their own events.
        let s = show(&[ev(0.0, side(LightGroup::LeftLasers)), ev(2.0, side(LightGroup::LeftExtra))]);
        assert_eq!(s.group(LightGroup::LeftExtra, 1.0, &palette(), false), BLACK);
        assert!(close(s.group(LightGroup::LeftExtra, 2.0, &palette(), false), RED));
    }

    #[test]
    fn map_boost_colours_replace_the_made_ones() {
        let p = Palette::new([RED, BLUE], [Some([0.0, 1.0, 0.0]), None]);
        assert_eq!(p.boost[0], [0.0, 1.0, 0.0]);
        assert_eq!(p.boost[1], Palette::from_hands([RED, BLUE]).boost[1]);
    }

    #[test]
    fn back_cues_count_lit_events_only() {
        let s = show(&[
            ev(1.0, light(LightAction::On, LightColor::Left, 1.0)),
            ev(2.0, light(LightAction::Off, LightColor::Left, 1.0)),
            ev(3.0, light(LightAction::Flash, LightColor::Right, 1.0)),
        ]);
        assert_eq!(s.back_cue(0.5), None);
        assert_eq!(s.back_cue(1.5), Some((1, 0.5)));
        // An off doesn't re-aim the scanners.
        assert_eq!(s.back_cue(2.5), Some((1, 1.5)));
        assert_eq!(s.back_cue(3.25), Some((3, 0.25)));
    }

    #[test]
    fn scanners_swing_between_patterns_and_never_aim_at_the_face() {
        for cue in 0..40 {
            for k in 0..8 {
                for since in [0.0, 0.1, 0.2, 1.0] {
                    let (x, y) = scanner_target(cue, since, k, 8, cue as f64 * 0.37 + since);
                    assert!(x.abs() >= SCANNER_CLEAR_X || y >= SCANNER_CLEAR_Y, "cue {cue} k {k}: ({x}, {y})");
                    assert!(x.is_finite() && y.is_finite());
                }
            }
        }
        // Right on a cue the beams still point at the previous pattern; after the swing, the new one.
        let t = 5.0;
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert!(near(scanner_target(3, 0.0, 2, 8, t), scanner_target(2, 10.0, 2, 8, t)));
        assert!(near(scanner_target(3, 1.0, 2, 8, t), scanner_target(3, 5.0, 2, 8, t)));
    }

    #[test]
    fn smoothing_approaches_the_target() {
        let mut c = BLACK;
        for _ in 0..3 {
            c = smooth_toward(c, RED, 0.1);
        }
        assert!(c[0] > 0.5 && c[0] < 0.8, "{c:?}");
        assert_eq!(smooth_toward(RED, BLACK, 0.0), RED);
    }

    #[test]
    fn maps_without_lighting_get_one_from_their_notes() {
        let mut m = Beatmap::empty(Schema::V3, "3.3.0".into(), 60.0);
        for (beat, hand) in [(4.0, Hand::Left), (4.1, Hand::Left), (5.0, Hand::Right), (12.5, Hand::Left)] {
            m.notes.push(Note { beat, lane: 1, layer: 0, hand, direction: CutDirection::Down, angle_offset: 0.0 });
        }
        // Only a boost: that's not lighting.
        m.lights.push(ev(0.0, LightEffect::Boost(true)));
        let s = LightShow::for_map(&m);
        assert!(s.generated);
        let p = palette();
        // The left lasers flash with the left notes (the second one, 0.1 beats on, is merged).
        assert!(s.group(LightGroup::LeftLasers, 4.0, &p, false)[0] > 1.0);
        assert_eq!(s.lasers[0].len(), 2);
        assert_eq!(s.groups[LightGroup::LeftLasers.index()].len(), 3); // two flashes + the end
        assert!(s.group(LightGroup::RightLasers, 5.0, &p, false)[2] > 1.0);
        // Bars at 4, 8, 12; then everything fades out after the last note.
        assert_eq!(s.groups[LightGroup::BackLasers.index()].len(), 4);
        assert_eq!(s.spins, vec![4.0, 12.0]);
        assert_eq!(s.group(LightGroup::CenterLights, 20.0, &p, false), BLACK);
        assert!(s.laser_sweep(Hand::Left, 6.0, 0) != 0.0);

        // A map with its own lighting keeps it.
        m.lights.push(ev(1.0, light(LightAction::On, LightColor::Left, 1.0)));
        let s = LightShow::for_map(&m);
        assert!(!s.generated);
        assert_eq!(s.groups[0].len(), 1);
        assert!(LightShow::for_map(&Beatmap::empty(Schema::V3, String::new(), 60.0)).is_empty());
    }
}
