//! Engine-independent game systems: timing, swing rating, scoring and high scores (unit-tested with `cargo test`).

// Library-style API; parts are first used by gameplay in M3+.
#![allow(dead_code)]

pub mod bpm_map;
pub mod calibration;
pub mod energy;
pub mod high_scores;
pub mod jump;
pub mod lightshow;
pub mod modifiers;
pub mod score;
pub mod settings;
pub mod song_clock;
pub mod swing;
