//! Local high scores, kept as JSON in `user://scores.json`.
//!
//! Scores are filed per level: the map's hash (the same SHA-1 BeatSaver uses, so an edited
//! map gets a fresh table), its characteristic and its difficulty. Each level keeps its best
//! [`KEEP`] runs. This module only does the bookkeeping and (de)serialisation; file access
//! lives with the engine code.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::modifiers::Modifiers;
use super::score::{Rank, ScoreKeeper};

/// Runs kept per level.
pub const KEEP: usize = 10;
/// Written to the file's `version` field.
const FORMAT_VERSION: i64 = 1;

/// One finished run in a level's table.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreEntry {
    /// After the modifiers' multiplier.
    pub score: u64,
    /// Fraction (0..1) of the level's best possible score.
    pub fraction: f64,
    pub rank: Rank,
    pub max_combo: u32,
    pub good: u32,
    pub bad: u32,
    pub missed: u32,
    pub full_combo: bool,
    /// Unix seconds.
    pub time: i64,
    /// Modifier tags, e.g. `"NB FS"` (empty: none).
    pub modifiers: String,
}

impl ScoreEntry {
    /// Build an entry from a finished run.
    /// The percentage and rank come from the raw score; the modifiers only scale the score.
    pub fn from_run(s: &ScoreKeeper, max_score: u64, time: i64, modifiers: &Modifiers) -> Self {
        let fraction = if max_score == 0 { 0.0 } else { s.score as f64 / max_score as f64 };
        Self {
            score: modifiers.apply(s.score),
            fraction,
            rank: Rank::from_fraction(fraction),
            max_combo: s.max_combo,
            good: s.good,
            bad: s.bad,
            missed: s.missed,
            full_combo: s.full_combo(),
            time,
            modifiers: modifiers.tags().join(" "),
        }
    }

    /// Serialise to the file's camelCase object.
    fn to_json(&self) -> Value {
        json!({
            "score": self.score,
            "fraction": self.fraction,
            "rank": self.rank.label(),
            "maxCombo": self.max_combo,
            "good": self.good,
            "bad": self.bad,
            "missed": self.missed,
            "fullCombo": self.full_combo,
            "time": self.time,
            "modifiers": self.modifiers,
        })
    }

    /// Parse one saved entry; `None` without a numeric `score`. Missing fields default.
    fn from_json(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        // Unsigned field or 0.
        let u = |k: &str| o.get(k).and_then(Value::as_u64).unwrap_or(0);
        let score = o.get("score")?.as_u64()?;
        let fraction = o.get("fraction").and_then(Value::as_f64).unwrap_or(0.0);
        // Saved label, else recomputed from the fraction.
        let rank = o.get("rank").and_then(Value::as_str).and_then(Rank::parse).unwrap_or(Rank::from_fraction(fraction));
        Some(Self {
            score,
            fraction,
            rank,
            max_combo: u("maxCombo") as u32,
            good: u("good") as u32,
            bad: u("bad") as u32,
            missed: u("missed") as u32,
            full_combo: o.get("fullCombo").and_then(Value::as_bool).unwrap_or(false),
            time: o.get("time").and_then(Value::as_i64).unwrap_or(0),
            modifiers: o.get("modifiers").and_then(Value::as_str).unwrap_or_default().to_string(),
        })
    }
}

/// One level's table, best first.
#[derive(Debug, Clone, Default, PartialEq)]
struct Level {
    /// Human-readable name, so the file makes sense to a person.
    title: String,
    scores: Vec<ScoreEntry>,
}

/// All levels' tables, keyed by [`level_key`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HighScores {
    levels: BTreeMap<String, Level>,
}

/// What happened when a run was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    /// 0-based place in the level's table, or `None` if it didn't make the top [`KEEP`].
    pub place: Option<usize>,
    /// Beats the previous best (or is the first run).
    pub new_best: bool,
    pub previous_best: Option<u64>,
}

/// Table key: `hash|characteristic|difficulty`.
pub fn level_key(map_hash: &str, characteristic: &str, difficulty: &str) -> String {
    format!("{map_hash}|{characteristic}|{difficulty}")
}

impl HighScores {
    /// Parse the saved file. Unreadable entries are skipped; a broken file gives an empty table.
    pub fn from_json(text: &str) -> Self {
        let mut out = Self::default();
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else { return out };
        let Some(Value::Object(levels)) = root.get("levels") else { return out };
        for (key, v) in levels {
            let title = v.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
            let mut scores: Vec<ScoreEntry> = v
                .get("scores")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(ScoreEntry::from_json).collect())
                .unwrap_or_default();
            scores.sort_by(|a, b| b.score.cmp(&a.score));
            scores.truncate(KEEP);
            out.levels.insert(key.clone(), Level { title, scores });
        }
        out
    }

    /// Pretty-printed JSON for `user://scores.json`.
    pub fn to_json(&self) -> String {
        let levels: Map<String, Value> = self
            .levels
            .iter()
            .map(|(k, l)| {
                let scores: Vec<Value> = l.scores.iter().map(ScoreEntry::to_json).collect();
                (k.clone(), json!({ "title": l.title, "scores": scores }))
            })
            .collect();
        serde_json::to_string_pretty(&json!({ "version": FORMAT_VERSION, "levels": levels })).unwrap_or_default()
    }

    /// Top entry for a level, if any.
    pub fn best(&self, key: &str) -> Option<&ScoreEntry> {
        self.levels.get(key).and_then(|l| l.scores.first())
    }

    /// The best accuracy (fraction) on any difficulty of the map with this hash.
    pub fn best_fraction_for_map(&self, map_hash: &str) -> Option<f64> {
        let prefix = format!("{map_hash}|");
        // Keys are sorted, so this map's levels are one contiguous run starting at the prefix.
        let map_levels = self.levels.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix));
        let level_bests = map_levels.filter_map(|(_, l)| l.scores.iter().map(|e| e.fraction).reduce(f64::max));
        level_bests.reduce(f64::max)
    }

    /// A level's table, best first (empty if unknown).
    pub fn scores(&self, key: &str) -> &[ScoreEntry] {
        self.levels.get(key).map_or(&[], |l| &l.scores)
    }

    /// Insert a run into its level's table (updating the title) and report where it landed.
    pub fn record(&mut self, key: &str, title: &str, entry: ScoreEntry) -> Recorded {
        let level = self.levels.entry(key.to_string()).or_default();
        level.title = title.to_string();
        let previous_best = level.scores.first().map(|e| e.score);
        let new_best = previous_best.is_none_or(|b| entry.score > b);
        // After equal scores, so an older run keeps its place on a tie.
        let at = level.scores.partition_point(|e| e.score >= entry.score);
        level.scores.insert(at, entry);
        level.scores.truncate(KEEP);
        Recorded { place: (at < KEEP).then_some(at), new_best, previous_best }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test entry whose fraction is `score / 1000`.
    fn entry(score: u64) -> ScoreEntry {
        ScoreEntry {
            score,
            fraction: score as f64 / 1000.0,
            rank: Rank::from_fraction(score as f64 / 1000.0),
            max_combo: 5,
            good: 5,
            bad: 0,
            missed: 1,
            full_combo: false,
            time: 1_700_000_000,
            modifiers: String::new(),
        }
    }

    #[test]
    fn records_in_order_and_flags_new_best() {
        let mut hs = HighScores::default();
        let k = level_key("abc", "Standard", "Expert");
        let r = hs.record(&k, "Song", entry(500));
        assert_eq!(r, Recorded { place: Some(0), new_best: true, previous_best: None });
        let r = hs.record(&k, "Song", entry(400));
        assert_eq!(r, Recorded { place: Some(1), new_best: false, previous_best: Some(500) });
        let r = hs.record(&k, "Song", entry(500));
        assert_eq!((r.place, r.new_best), (Some(1), false), "a tie isn't a new best");
        let r = hs.record(&k, "Song", entry(900));
        assert!(r.new_best && r.place == Some(0));
        let order: Vec<u64> = hs.scores(&k).iter().map(|e| e.score).collect();
        assert_eq!(order, [900, 500, 500, 400]);
        assert!(hs.best(&level_key("abc", "Standard", "Hard")).is_none());
    }

    #[test]
    fn best_fraction_over_a_maps_difficulties() {
        let mut hs = HighScores::default();
        hs.record(&level_key("aa", "Standard", "Hard"), "", entry(700));
        hs.record(&level_key("aa", "Standard", "Expert"), "", entry(800));
        hs.record(&level_key("aab", "Standard", "Expert"), "", entry(950));
        assert_eq!(hs.best_fraction_for_map("aa"), Some(0.8));
        assert_eq!(hs.best_fraction_for_map("aab"), Some(0.95));
        assert_eq!(hs.best_fraction_for_map("b"), None);
    }

    #[test]
    fn keeps_top_ten() {
        let mut hs = HighScores::default();
        for s in 1..=12 {
            hs.record("k", "t", entry(s * 10));
        }
        assert_eq!(hs.scores("k").len(), KEEP);
        assert_eq!(hs.scores("k").last().unwrap().score, 30);
        assert_eq!(hs.record("k", "t", entry(5)).place, None);
    }

    #[test]
    fn json_round_trip() {
        let mut hs = HighScores::default();
        hs.record("a|Standard|Easy", "Song A", entry(123));
        hs.record("a|Standard|Easy", "Song A", entry(456));
        hs.record("b|OneSaber|Hard", "Song \"B\"", ScoreEntry { modifiers: "NB GN".into(), ..entry(789) });
        let text = hs.to_json();
        assert_eq!(HighScores::from_json(&text), hs);
    }

    #[test]
    fn modifiers_scale_the_score_not_the_rank() {
        let mut s = ScoreKeeper::default();
        s.score = 900;
        let m = Modifiers { no_arrows: true, ..Default::default() };
        let e = ScoreEntry::from_run(&s, 1000, 0, &m);
        assert_eq!((e.score, e.rank, e.modifiers.as_str()), (630, Rank::SS, "NA"));
        assert!((e.fraction - 0.9).abs() < 1e-9);
    }

    #[test]
    fn tolerates_junk() {
        assert_eq!(HighScores::from_json(""), HighScores::default());
        assert_eq!(HighScores::from_json("[1,2]"), HighScores::default());
        let hs = HighScores::from_json(r#"{"levels":{"k":{"scores":[{"score":7},{"nope":1},{"score":9,"rank":"S"}]}}}"#);
        let s: Vec<u64> = hs.scores("k").iter().map(|e| e.score).collect();
        assert_eq!(s, [9, 7]);
        assert_eq!(hs.best("k").unwrap().rank, Rank::S);
    }
}
