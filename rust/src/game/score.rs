//! Score, combo, multiplier, energy and rank for one play-through.
//!
//! Community-standard rules:
//! - each good cut scores up to 115 ([`CutScore`]) times the multiplier,
//! - the multiplier climbs x1 → x2 → x4 → x8 after 2, 4 and 8 hits, and drops one level
//!   (progress reset) on a bad cut or miss,
//! - energy starts at half, hits fill it, mistakes drain it, and empty energy fails the level
//!   (unless No Fail is on),
//! - bombs and walls score nothing but break the combo; a wall drains energy for as long as the
//!   head is inside it (after a short grace period, see `note_field`),
//! - chain heads are worth up to 85 (no follow-through) and each chain link a flat 20.

use super::swing::CutScore;

/// Hits needed at each multiplier level to reach the next one.
const LEVEL_UP: [u32; 3] = [2, 4, 8];
/// Multiplier value at each level.
const MULTIPLIERS: [u32; 4] = [1, 2, 4, 8];

/// Energy (0..1) at the start, and the change per event.
pub const ENERGY_START: f32 = 0.5;
pub const ENERGY_GOOD: f32 = 0.01;
pub const ENERGY_BAD: f32 = -0.10;
pub const ENERGY_MISS: f32 = -0.15;
pub const ENERGY_BOMB: f32 = -0.15;
/// Per second with the head inside a wall.
pub const ENERGY_WALL_PER_SEC: f32 = -1.3;

/// Best score for one object, before the multiplier.
pub const NOTE_MAX: u32 = 115;
/// Chain head: pre-swing + accuracy only.
pub const CHAIN_HEAD_MAX: u32 = 85;
pub const CHAIN_LINK_POINTS: u32 = 20;

/// The x1/x2/x4/x8 ladder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Multiplier {
    level: usize,
    progress: u32,
}

impl Multiplier {
    /// Current multiplier (1, 2, 4 or 8).
    pub fn value(&self) -> u32 {
        MULTIPLIERS[self.level]
    }

    /// 0..1 toward the next level (1 at x8).
    pub fn progress(&self) -> f32 {
        match LEVEL_UP.get(self.level) {
            Some(&need) => self.progress as f32 / need as f32,
            None => 1.0,
        }
    }

    /// Count a hit; level up when this level's quota is reached (no-op at x8).
    pub fn hit(&mut self) {
        if let Some(&need) = LEVEL_UP.get(self.level) {
            self.progress += 1;
            if self.progress >= need {
                self.level += 1;
                self.progress = 0;
            }
        }
    }

    /// Drop one level and reset progress.
    pub fn miss(&mut self) {
        self.level = self.level.saturating_sub(1);
        self.progress = 0;
    }
}

/// Best possible score for notes worth `points` each, in play order, with an unbroken combo.
pub fn max_score(points: impl IntoIterator<Item = u32>) -> u64 {
    let mut m = Multiplier::default();
    let mut total = 0u64;
    for p in points {
        m.hit();
        total += p as u64 * m.value() as u64;
    }
    total
}

/// Letter grade, worst (E) to best (SS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    E,
    D,
    C,
    B,
    A,
    S,
    SS,
}

impl Rank {
    /// From the fraction (0..1) of the best possible score.
    pub fn from_fraction(f: f64) -> Rank {
        match f * 100.0 {
            p if p >= 90.0 => Rank::SS,
            p if p >= 80.0 => Rank::S,
            p if p >= 65.0 => Rank::A,
            p if p >= 50.0 => Rank::B,
            p if p >= 35.0 => Rank::C,
            p if p >= 20.0 => Rank::D,
            _ => Rank::E,
        }
    }

    /// Display / save label, e.g. "SS".
    pub fn label(self) -> &'static str {
        match self {
            Rank::SS => "SS",
            Rank::S => "S",
            Rank::A => "A",
            Rank::B => "B",
            Rank::C => "C",
            Rank::D => "D",
            Rank::E => "E",
        }
    }

    /// Inverse of [`Self::label`].
    pub fn parse(s: &str) -> Option<Rank> {
        let all = [Rank::SS, Rank::S, Rank::A, Rank::B, Rank::C, Rank::D, Rank::E];
        all.into_iter().find(|r| r.label() == s)
    }
}

/// Running tally for one play-through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreKeeper {
    pub score: u64,
    /// Best possible score over the notes judged so far (for the live percentage).
    pub max_so_far: u64,
    /// Multiplier of a perfect run over the same notes (never misses), for `max_so_far`.
    ideal: Multiplier,
    pub multiplier: Multiplier,
    pub combo: u32,
    pub max_combo: u32,
    pub good: u32,
    pub bad: u32,
    pub missed: u32,
    pub bombs_hit: u32,
    /// Times the head went into a wall.
    pub walls_hit: u32,
    pub energy: f32,
    pub failed: bool,
    pub no_fail: bool,
    /// Energy hit zero with No Fail on: the run would have failed.
    pub energy_ran_out: bool,
    /// Sums over finished good cuts, for the averages on the results screen.
    pub sum_pre: u64,
    pub sum_post: u64,
    pub sum_acc: u64,
    pub scored_cuts: u32,
    /// Every energy loss is multiplied by this (practice tolerance; infinite: any loss fails).
    damage_scale: f32,
}

impl Default for ScoreKeeper {
    /// Fresh run without No Fail.
    fn default() -> Self {
        Self::new(false)
    }
}

impl ScoreKeeper {
    /// Fresh run: zero score, half energy.
    pub fn new(no_fail: bool) -> Self {
        Self {
            score: 0,
            max_so_far: 0,
            ideal: Multiplier::default(),
            multiplier: Multiplier::default(),
            combo: 0,
            max_combo: 0,
            good: 0,
            bad: 0,
            missed: 0,
            bombs_hit: 0,
            walls_hit: 0,
            energy: ENERGY_START,
            failed: false,
            no_fail,
            energy_ran_out: false,
            sum_pre: 0,
            sum_post: 0,
            sum_acc: 0,
            scored_cuts: 0,
            damage_scale: 1.0,
        }
    }

    /// Practice tolerance (0..1): losses hit `1 / tolerance` times as hard, so 25% leaves a
    /// quarter of the usual health, and 0 fails on the first mistake.
    pub fn set_tolerance(&mut self, tolerance: f32) {
        self.damage_scale = if tolerance <= 0.001 { f32::INFINITY } else { 1.0 / tolerance.min(1.0) };
    }

    /// A good cut happened: combo and multiplier move now. Returns the multiplier its points
    /// will be scored with once the swing finishes ([`Self::finish_cut`]).
    pub fn good_cut(&mut self) -> u32 {
        self.good += 1;
        self.combo += 1;
        self.max_combo = self.max_combo.max(self.combo);
        self.multiplier.hit();
        self.add_energy(ENERGY_GOOD);
        self.multiplier.value()
    }

    /// A good cut's swing finished: add its points.
    pub fn finish_cut(&mut self, cut: CutScore, multiplier: u32, max_points: u32) {
        self.score += cut.total() as u64 * multiplier as u64;
        self.sum_pre += cut.pre as u64;
        self.sum_post += cut.post as u64;
        self.sum_acc += cut.acc as u64;
        self.scored_cuts += 1;
        self.add_ideal(max_points);
    }

    /// A chain link was cut: its flat points, at the multiplier [`Self::good_cut`] returned.
    pub fn finish_link(&mut self, multiplier: u32) {
        self.score += CHAIN_LINK_POINTS as u64 * multiplier as u64;
        self.add_ideal(CHAIN_LINK_POINTS);
    }

    /// Wrong direction / wrong colour: breaks combo, drains energy, counts toward the max.
    pub fn bad_cut(&mut self, max_points: u32) {
        self.bad += 1;
        self.break_combo(ENERGY_BAD);
        self.add_ideal(max_points);
    }

    /// Note passed uncut: breaks combo, drains energy, counts toward the max.
    pub fn miss(&mut self, max_points: u32) {
        self.missed += 1;
        self.break_combo(ENERGY_MISS);
        self.add_ideal(max_points);
    }

    /// Bomb cut: breaks combo and drains energy; doesn't affect the max.
    pub fn bomb(&mut self) {
        self.bombs_hit += 1;
        self.break_combo(ENERGY_BOMB);
    }

    /// The head went into a wall (the drain is [`Self::wall`]).
    pub fn wall_hit(&mut self) {
        self.walls_hit += 1;
        self.break_combo(0.0);
    }

    /// `seconds` spent with the head inside a wall.
    pub fn wall(&mut self, seconds: f32) {
        self.add_energy(ENERGY_WALL_PER_SEC * seconds);
    }

    /// Points a mod gave (or took away).
    pub fn mod_points(&mut self, n: i64) {
        self.score = (self.score as i64).saturating_add(n).max(0) as u64;
    }

    /// Energy a mod gave (or took away); can fail the level like any other loss.
    pub fn mod_energy(&mut self, e: f32) {
        self.add_energy(e);
    }

    /// Worth a place in the high scores: finished on its own merit and scored something.
    pub fn counts_for_high_score(&self) -> bool {
        !self.failed && !self.energy_ran_out && self.score > 0
    }

    /// Fraction (0..1) of the best possible score so far.
    pub fn fraction(&self) -> f64 {
        if self.max_so_far == 0 { 1.0 } else { self.score as f64 / self.max_so_far as f64 }
    }

    /// Rank for the score so far.
    pub fn rank(&self) -> Rank {
        Rank::from_fraction(self.fraction())
    }

    /// No bad cuts, misses, bombs or walls so far.
    pub fn full_combo(&self) -> bool {
        self.bad == 0 && self.missed == 0 && self.bombs_hit == 0 && self.walls_hit == 0
    }

    /// Mean pre/post/accuracy over scored cuts, rounded (zeros if none).
    pub fn average(&self) -> CutScore {
        let n = self.scored_cuts.max(1) as u64;
        let avg = |s: u64| ((s as f64 / n as f64).round()) as u32;
        CutScore { pre: avg(self.sum_pre), post: avg(self.sum_post), acc: avg(self.sum_acc) }
    }

    /// Reset combo, drop the multiplier a level, apply `energy`.
    fn break_combo(&mut self, energy: f32) {
        self.combo = 0;
        self.multiplier.miss();
        self.add_energy(energy);
    }

    /// Advance the perfect-run tally by one object worth `max_points`.
    fn add_ideal(&mut self, max_points: u32) {
        self.ideal.hit();
        self.max_so_far += max_points as u64 * self.ideal.value() as u64;
    }

    /// Change energy (losses scaled by tolerance); hitting 0 fails or flags `energy_ran_out`.
    fn add_energy(&mut self, d: f32) {
        if self.failed {
            return;
        }
        let d = if d < 0.0 { d * self.damage_scale } else { d };
        self.energy = (self.energy + d).clamp(0.0, 1.0);
        if self.energy <= 0.0 {
            if self.no_fail {
                self.energy_ran_out = true;
            } else {
                self.failed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERFECT: CutScore = CutScore { pre: 70, post: 30, acc: 15 };

    /// The well-known closed form for n notes worth 115.
    fn closed_form(n: u64) -> u64 {
        match n {
            0..=1 => 115 * n,
            2..=5 => 115 + (n - 1) * 230,
            6..=13 => 1035 + (n - 5) * 460,
            _ => 4715 + (n - 13) * 920,
        }
    }

    #[test]
    fn max_score_matches_closed_form() {
        for n in 0..40 {
            assert_eq!(max_score(std::iter::repeat_n(115, n as usize)), closed_form(n), "n = {n}");
        }
    }

    #[test]
    fn tolerance_scales_losses() {
        let mut k = ScoreKeeper::new(false);
        k.set_tolerance(0.0);
        k.good_cut();
        k.wall_hit();
        assert!(!k.failed, "no energy lost on the wall's first touch");
        k.miss(115);
        assert!(k.failed);
        let mut k = ScoreKeeper::new(false);
        k.set_tolerance(0.5);
        k.miss(115);
        assert!((k.energy - (ENERGY_START + 2.0 * ENERGY_MISS)).abs() < 1e-6);
        let mut k = ScoreKeeper::new(false);
        k.set_tolerance(1.0);
        k.miss(115);
        assert!((k.energy - (ENERGY_START + ENERGY_MISS)).abs() < 1e-6);
    }

    #[test]
    fn multiplier_ladder() {
        let mut m = Multiplier::default();
        let seq: Vec<u32> = (0..15).map(|_| {
            m.hit();
            m.value()
        }).collect();
        assert_eq!(seq, [1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 4, 4, 4, 8, 8]);
        assert_eq!(m.progress(), 1.0);
        m.miss();
        assert_eq!((m.value(), m.progress()), (4, 0.0));
        m.hit();
        assert_eq!(m.progress(), 1.0 / 8.0);
        let mut m = Multiplier::default();
        m.miss();
        assert_eq!(m.value(), 1);
    }

    #[test]
    fn perfect_run_is_100_percent() {
        let mut s = ScoreKeeper::default();
        for _ in 0..20 {
            let m = s.good_cut();
            s.finish_cut(PERFECT, m, 115);
        }
        assert_eq!(s.score, closed_form(20));
        assert_eq!(s.max_so_far, s.score);
        assert_eq!(s.rank(), Rank::SS);
        assert!(s.full_combo());
        assert_eq!(s.average(), PERFECT);
        assert!((s.energy - 0.7).abs() < 1e-5);
    }

    #[test]
    fn misses_break_combo_drop_multiplier_and_drain() {
        let mut s = ScoreKeeper::default();
        for _ in 0..6 {
            let m = s.good_cut();
            s.finish_cut(PERFECT, m, 115);
        }
        assert_eq!((s.combo, s.multiplier.value()), (6, 4));
        s.miss(115);
        assert_eq!((s.combo, s.max_combo, s.multiplier.value()), (0, 6, 2));
        s.bad_cut(115);
        assert_eq!(s.multiplier.value(), 1);
        assert!((s.energy - (0.5 + 0.06 - 0.25)).abs() < 1e-5);
        assert!(!s.full_combo());
        assert!(s.fraction() < 1.0);
    }

    #[test]
    fn fail_and_no_fail() {
        let mut s = ScoreKeeper::default();
        for _ in 0..3 {
            s.miss(115);
        }
        assert!(!s.failed);
        s.miss(115);
        assert!(s.failed && s.energy == 0.0);
        // Energy stays empty once failed.
        s.good_cut();
        assert_eq!(s.energy, 0.0);

        let mut s = ScoreKeeper::new(true);
        for _ in 0..10 {
            s.miss(115);
        }
        assert!(!s.failed && s.energy == 0.0 && s.energy_ran_out);
        s.wall(0.1);
        assert!(!s.failed);
        let mut s = ScoreKeeper::new(true);
        s.miss(115);
        assert!(!s.energy_ran_out);
    }

    #[test]
    fn bombs_walls_and_chains() {
        let mut s = ScoreKeeper::default();
        // Chain: head (85 max, here 70 + 15) then four links at x1, x2, x2, x2.
        let m = s.good_cut();
        s.finish_cut(CutScore { pre: 70, post: 0, acc: 15 }, m, CHAIN_HEAD_MAX);
        for _ in 0..4 {
            let m = s.good_cut();
            s.finish_link(m);
        }
        assert_eq!(s.score, 85 + 20 * (2 + 2 + 2 + 2));
        assert_eq!(s.max_so_far, max_score([85, 20, 20, 20, 20]));
        assert_eq!(s.fraction(), 1.0);
        assert_eq!(s.combo, 5);

        s.wall_hit();
        assert_eq!((s.combo, s.walls_hit, s.multiplier.value()), (0, 1, 1));
        assert!(!s.full_combo());
        let e = s.energy;
        s.wall(0.1);
        assert!((s.energy - (e - 0.13)).abs() < 1e-5);
        // Neither bombs nor walls change the best possible score.
        let before = s.max_so_far;
        s.bomb();
        assert_eq!((s.max_so_far, s.bombs_hit), (before, 1));
    }

    #[test]
    fn ranks() {
        assert_eq!(Rank::from_fraction(0.95), Rank::SS);
        assert_eq!(Rank::from_fraction(0.90), Rank::SS);
        assert_eq!(Rank::from_fraction(0.85), Rank::S);
        assert_eq!(Rank::from_fraction(0.70), Rank::A);
        assert_eq!(Rank::from_fraction(0.5), Rank::B);
        assert_eq!(Rank::from_fraction(0.4), Rank::C);
        assert_eq!(Rank::from_fraction(0.2), Rank::D);
        assert_eq!(Rank::from_fraction(0.1), Rank::E);
        assert_eq!(Rank::parse("SS"), Some(Rank::SS));
        assert_eq!(Rank::parse("Z"), None);
    }
}
