//! Loads and saves the player settings (`user://settings.json`).

use crate::game::settings::Settings;
use crate::user_files;

pub const SETTINGS_FILE: &str = "user://settings.json";

/// Saved settings, or defaults if missing/unreadable.
pub fn load() -> Settings {
    user_files::read(SETTINGS_FILE).map(|t| Settings::from_json(&t)).unwrap_or_default()
}

/// Write the settings atomically.
pub fn save(settings: &Settings) -> Result<(), String> {
    user_files::write_atomic(SETTINGS_FILE, &settings.to_json())
}
