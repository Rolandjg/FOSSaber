//! Loads and saves the local high scores (`user://scores.json`).

use crate::game::high_scores::HighScores;
use crate::user_files;

pub const SCORES_FILE: &str = "user://scores.json";

/// Saved high scores, or empty if missing/unreadable.
pub fn load() -> HighScores {
    user_files::read(SCORES_FILE).map(|t| HighScores::from_json(&t)).unwrap_or_default()
}

/// Write the high scores atomically.
pub fn save(scores: &HighScores) -> Result<(), String> {
    user_files::write_atomic(SCORES_FILE, &scores.to_json())
}
