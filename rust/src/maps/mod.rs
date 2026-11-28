//! BeatSaver map loading: zip/folder → Info.dat → difficulty files (v2/v3/v4) → [`model`].
//! Pure Rust (no engine calls), so it is all covered by `cargo test`.

// A library-style API: some of it (wall spans, end-of-map beat, ...) is first used by gameplay in M3+.
#![allow(dead_code)]

pub mod beatmap;
pub mod info;
pub mod library;
mod mirror;
mod json;
pub mod model;
pub mod package;
pub mod source;

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum MapError {
    MissingFile(String),
    Zip(String),
    Json { file: String, message: String },
    Format { file: String, message: String },
}

impl fmt::Display for MapError {
    /// Short human-readable message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFile(name) => write!(f, "missing file {name}"),
            Self::Zip(msg) => write!(f, "bad zip: {msg}"),
            Self::Json { file, message } => write!(f, "{file}: invalid JSON: {message}"),
            Self::Format { file, message } => write!(f, "{file}: {message}"),
        }
    }
}

impl std::error::Error for MapError {}
