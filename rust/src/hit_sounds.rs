//! Hit sounds: the slash of a good cut (in the player's chosen [`HitStyle`]), the thunk of a bad
//! one, chain ticks and bomb booms. Played only on real note contacts from where the cut happened,
//! through a round-robin pool of 3D players on the SFX bus (its volume is the settings' *Effects*
//! slider). Swing strength meaningfully drives both volume and pitch, hands have a subtle tonal
//! counterbalance, rapid chain links climb in pitch, and multiple takes + jitter prevent static
//! repetition.

use std::time::Instant;

use godot::classes::audio_stream_player_3d::AttenuationModel;
use godot::classes::{AudioStream, AudioStreamPlayer3D, AudioStreamWav, Node3D};
use godot::prelude::*;

use crate::audio::{self, HitSound, SFX_BUS};
use crate::hit_styles::{self, HitStyle};
use crate::maps::model::Hand;

/// Overlapping sounds at most (doubles, chains, sweet-spot sheens, milestones, misses).
const VOICES: usize = 16;
/// Organic random pitch spread either way so identical-speed cuts still breathe.
const PITCH_SPREAD: f32 = 0.035;
/// Contact blade speeds (m/s) spanning gentle wrist flicks up to full power slashes, and their
/// dynamic loudness range (dB).
const SWING_RANGE: (f32, f32) = (1.2, 12.0);
const SWING_DB: (f32, f32) = (-8.5, 1.8);
/// Consecutive chain links arriving within this window (s) climb in pitch.
const LINK_STREAK_WINDOW: f64 = 0.25;

/// Normalised swing strength in `0..=1` from blade contact speed (m/s), using a perceptual curve
/// that stays expressive across everyday swings (2–8 m/s) while keeping headroom up to 12 m/s.
pub fn swing_strength(speed: f32) -> f32 {
    if !speed.is_finite() {
        return 0.5;
    }
    let linear = ((speed - SWING_RANGE.0) / (SWING_RANGE.1 - SWING_RANGE.0)).clamp(0.0, 1.0);
    linear.powf(0.75)
}

/// `(volume_db, base_pitch)` for a note cut of `kind` at blade speed `swing` (m/s).
/// Harder swings play noticeably louder and higher-pitched; soft flicks sound gentler and deeper.
/// Left and right hands receive a subtle opposing pitch offset so alternating streams stay lively.
pub fn cut_dynamics(kind: HitSound, hand: Option<Hand>, swing: f32, link_streak: u32) -> (f32, f32) {
    let power = swing_strength(swing);
    let hand_tilt = match hand {
        Some(Hand::Left) => -0.022,
        Some(Hand::Right) => 0.022,
        None => 0.0,
    };
    match kind {
        HitSound::Slash => {
            let db = SWING_DB.0 + (SWING_DB.1 - SWING_DB.0) * power.powf(0.85);
            let pitch = 0.86 + 0.30 * power + hand_tilt;
            (db, pitch)
        }
        HitSound::Link => {
            let db = -7.5 + 4.5 * power;
            let climb = (link_streak.min(8) as f32) * 0.035;
            let pitch = 0.94 + 0.14 * power + climb + hand_tilt * 0.5;
            (db, pitch)
        }
        HitSound::BadCut => (-0.5 + 1.5 * power, 0.94 + 0.10 * power),
        HitSound::Bomb => (2.0, 1.0),
    }
}

pub struct HitSounds {
    players: Vec<Gd<AudioStreamPlayer3D>>,
    next: usize,
    slash: Vec<Gd<AudioStreamWav>>,
    bad: Gd<AudioStreamWav>,
    link: Gd<AudioStreamWav>,
    bomb: Gd<AudioStreamWav>,
    miss: Gd<AudioStreamWav>,
    wall_enter: Gd<AudioStreamWav>,
    wall_graze: Gd<AudioStreamWav>,
    mult_up: [Gd<AudioStreamWav>; 3],
    perfect_cut: Gd<AudioStreamWav>,
    milestones: [Gd<AudioStreamWav>; 4],
    danger_pulse: Gd<AudioStreamWav>,
    combo_break: Gd<AudioStreamWav>,
    style: HitStyle,
    rng: u32,
    /// The last slash/mod variant, so the exact same take never plays twice in a row.
    last_slash: usize,
    last_mod_take: Option<usize>,
    /// Consecutive rapid chain links for ascending pitch cascade.
    last_link_at: Option<Instant>,
    link_streak: u32,
}

impl HitSounds {
    /// The players are children of `parent`; `play` positions are in its space.
    pub fn new(parent: &mut Gd<Node3D>) -> Self {
        audio::ensure_buses();
        let players = (0..VOICES)
            .map(|_| {
                let mut p = AudioStreamPlayer3D::new_alloc();
                p.set_bus(SFX_BUS);
                p.set_attenuation_model(AttenuationModel::INVERSE_DISTANCE);
                // Cuts happen within arm's reach: keep them full volume there.
                p.set_unit_size(3.0);
                p.set_max_db(3.0);
                // Clear placement without one ear going silent.
                p.set_panning_strength(0.75);
                // No muffling with distance (the 3D default dulls anything a few metres away).
                p.set_attenuation_filter_db(0.0);
                parent.add_child(&p);
                p
            })
            .collect();
        Self {
            players,
            next: 0,
            slash: slashes(HitStyle::default()),
            bad: audio::wav_f32(&hit_styles::bad_cut()),
            link: audio::wav_f32(&hit_styles::link(HitStyle::default())),
            bomb: audio::bomb_sound(),
            miss: audio::miss_sound(),
            wall_enter: audio::wall_enter_sound(),
            wall_graze: audio::wall_graze_sound(),
            mult_up: [audio::multiplier_up(2), audio::multiplier_up(4), audio::multiplier_up(8)],
            perfect_cut: audio::perfect_cut(),
            milestones: [
                audio::combo_milestone(0),
                audio::combo_milestone(1),
                audio::combo_milestone(2),
                audio::combo_milestone(3),
            ],
            danger_pulse: audio::danger_pulse(),
            combo_break: audio::combo_break(),
            style: HitStyle::default(),
            rng: 0x2545_f491,
            last_slash: 0,
            last_mod_take: None,
            last_link_at: None,
            link_streak: 0,
        }
    }

    /// Switch the slash sound (synthesises the new one's takes, or loads the recording; a few ms).
    pub fn set_style(&mut self, style: HitStyle) {
        if style != self.style {
            self.style = style;
            self.slash = slashes(style);
            self.link = audio::wav_f32(&hit_styles::link(style));
        }
    }

    /// `swing`: how fast the blade went through (m/s); harder swings sound louder and brighter.
    pub fn play(&mut self, kind: HitSound, at: Vector3, swing: f32) {
        self.play_for(kind, None, at, swing);
    }

    /// Like [`Self::play`], for a note of `hand`'s colour: a mod's sound for that slot
    /// (`cut_left` / `cut_right`, `bad_cut`, `link`, `bomb`) wins over the built-in one, while
    /// keeping the same swing-power volume and pitch responsiveness.
    pub fn play_for(&mut self, kind: HitSound, hand: Option<Hand>, at: Vector3, swing: f32) {
        let streak = if kind == HitSound::Link {
            let now = Instant::now();
            if self.last_link_at.is_some_and(|prev| now.duration_since(prev).as_secs_f64() <= LINK_STREAK_WINDOW) {
                self.link_streak = self.link_streak.saturating_add(1);
            } else {
                self.link_streak = 0;
            }
            self.last_link_at = Some(now);
            self.link_streak
        } else {
            self.link_streak = 0;
            0
        };
        let (base_db, base_pitch) = cut_dynamics(kind, hand, swing, streak);
        let jitter = (self.random() * 2.0 - 1.0) * PITCH_SPREAD;
        let pitch = (base_pitch + jitter).clamp(0.72, 1.48);

        let slot = match (kind, hand) {
            (HitSound::Slash, Some(Hand::Right)) => "cut_right",
            (HitSound::Slash, _) => "cut_left",
            (HitSound::BadCut, _) => "bad_cut",
            (HitSound::Link, _) => "link",
            (HitSound::Bomb, _) => "bomb",
        };
        let pick = self.random();
        let avoid = (kind == HitSound::Slash).then_some(self.last_mod_take).flatten();
        if let Some((stream, idx)) = crate::mods::sound_pick(slot, pick, avoid) {
            if kind == HitSound::Slash {
                self.last_mod_take = Some(idx);
            }
            let db = match kind {
                HitSound::Slash => base_db + 1.5,
                HitSound::Link => base_db + 1.5,
                _ => 0.0,
            };
            self.start(&stream, at, db, pitch);
            return;
        }
        let stream = match kind {
            HitSound::Slash => {
                let mut v = (self.random() * self.slash.len() as f32) as usize % self.slash.len();
                if self.slash.len() > 1 && v == self.last_slash {
                    v = (v + 1) % self.slash.len();
                }
                self.last_slash = v;
                self.slash[v].clone()
            }
            HitSound::BadCut => self.bad.clone(),
            HitSound::Link => self.link.clone(),
            HitSound::Bomb => self.bomb.clone(),
        };
        self.start(&stream.upcast(), at, base_db, pitch);
    }

    /// A sound only mods give (`miss`, `wall`): plays if one did; otherwise falls back to the
    /// built-in cue for that slot so misses and walls always have tactile feedback.
    pub fn play_mod_slot(&mut self, slot: &str, at: Vector3) {
        let pick = self.random();
        let pitch = 1.0 + (self.random() * 2.0 - 1.0) * PITCH_SPREAD;
        if let Some(stream) = crate::mods::sound(slot, pick) {
            self.start(&stream, at, 0.0, pitch);
            return;
        }
        match slot {
            "miss" => {
                let s = self.miss.clone().upcast();
                self.start(&s, at, -3.5, pitch);
            }
            "wall" => {
                let s = self.wall_enter.clone().upcast();
                self.start(&s, at, -1.0, pitch);
            }
            _ => {}
        }
    }

    /// Short electric crackle when a blade cuts into an energy wall.
    pub fn play_wall_graze(&mut self, at: Vector3) {
        let pitch = 0.94 + self.random() * 0.16;
        let s = self.wall_graze.clone().upcast();
        self.start(&s, at, -6.5, pitch);
    }

    /// Subtle musical ping when the multiplier climbs (×2, ×4, ×8).
    pub fn play_multiplier_up(&mut self, mult: u32, at: Vector3) {
        let idx = match mult {
            2 => 0,
            4 => 1,
            8.. => 2,
            _ => return,
        };
        let s = self.mult_up[idx].clone().upcast();
        self.start(&s, at, -7.5, 1.0);
    }

    /// Whisper-clean crystalline sweet-spot sheen on dead-center high-accuracy cuts.
    pub fn play_perfect_cut(&mut self, at: Vector3, acc: u32) {
        let db = if acc >= 15 { -10.5 } else { -13.0 };
        let pitch = 0.98 + self.random() * 0.06;
        let s = self.perfect_cut.clone().upcast();
        self.start(&s, at, db, pitch);
    }

    /// Subtle uplifting chime on major combo milestones (25, 50, 100, 200...).
    pub fn play_combo_milestone(&mut self, combo: u32, at: Vector3) {
        let idx = match combo {
            25 => 0,
            50 => 1,
            100 => 2,
            c if c >= 200 && c % 100 == 0 => 3,
            _ => return,
        };
        let s = self.milestones[idx].clone().upcast();
        self.start(&s, at, -6.5, 1.0);
    }

    /// Soft muffled low-energy danger heartbeat pulse.
    pub fn play_danger_pulse(&mut self, at: Vector3, urgency: f32) {
        let k = urgency.clamp(0.0, 1.0);
        let db = -14.0 + 5.5 * k;
        let s = self.danger_pulse.clone().upcast();
        self.start(&s, at, db, 0.96 + 0.08 * k);
    }

    /// Subtle low tone when breaking a significant combo.
    pub fn play_combo_break(&mut self, at: Vector3) {
        let s = self.combo_break.clone().upcast();
        self.start(&s, at, -6.0, 1.0);
    }

    /// Play `stream` on the next pooled 3D player at `at`.
    fn start(&mut self, stream: &Gd<AudioStream>, at: Vector3, volume_db: f32, pitch: f32) {
        let k = self.next;
        self.next = (k + 1) % self.players.len();
        let p = &mut self.players[k];
        p.set_stream(stream);
        p.set_position(at);
        p.set_volume_db(volume_db);
        p.set_pitch_scale(pitch);
        p.play();
    }

    /// xorshift32 → [0, 1).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// All slash takes for `style`, as WAVs.
fn slashes(style: HitStyle) -> Vec<Gd<AudioStreamWav>> {
    (0..hit_styles::variants(style)).map(|v| audio::wav_f32(&hit_styles::slash(style, v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swing_strength_scales_across_real_vr_range() {
        assert_eq!(swing_strength(0.5), 0.0);
        assert_eq!(swing_strength(1.2), 0.0);
        assert_eq!(swing_strength(15.0), 1.0);
        let soft = swing_strength(2.5);
        let mid = swing_strength(6.0);
        let hard = swing_strength(10.5);
        assert!(soft > 0.1 && soft < 0.35, "soft={soft}");
        assert!(mid > soft + 0.2 && mid < 0.75, "mid={mid}");
        assert!(hard > mid + 0.2 && hard < 1.0, "hard={hard}");
    }

    #[test]
    fn harder_swings_raise_volume_and_pitch_meaningfully() {
        let (db_soft, p_soft) = cut_dynamics(HitSound::Slash, Some(Hand::Left), 1.8, 0);
        let (db_mid, p_mid) = cut_dynamics(HitSound::Slash, Some(Hand::Left), 6.0, 0);
        let (db_hard, p_hard) = cut_dynamics(HitSound::Slash, Some(Hand::Left), 11.5, 0);
        assert!(db_mid - db_soft > 3.0, "soft={db_soft} mid={db_mid}");
        assert!(db_hard - db_mid > 2.5, "mid={db_mid} hard={db_hard}");
        assert!(p_mid - p_soft > 0.08, "soft={p_soft} mid={p_mid}");
        assert!(p_hard - p_mid > 0.08, "mid={p_mid} hard={p_hard}");
        // Left & right hands have subtle contrasting pitch.
        let (_, p_r) = cut_dynamics(HitSound::Slash, Some(Hand::Right), 6.0, 0);
        assert!(p_r > p_mid + 0.03);
    }

    #[test]
    fn chain_links_climb_in_pitch_and_cap_cleanly() {
        let (_, p0) = cut_dynamics(HitSound::Link, Some(Hand::Right), 5.0, 0);
        let (_, p3) = cut_dynamics(HitSound::Link, Some(Hand::Right), 5.0, 3);
        let (_, p8) = cut_dynamics(HitSound::Link, Some(Hand::Right), 5.0, 8);
        let (_, p20) = cut_dynamics(HitSound::Link, Some(Hand::Right), 5.0, 20);
        assert!(p3 > p0 + 0.09);
        assert!(p8 > p3 + 0.15);
        assert_eq!(p8, p20);
    }
}
