//! Small JSON files in `user://` (scores, settings), written safely.

use godot::classes::file_access::ModeFlags;
use godot::classes::{DirAccess, FileAccess};
use godot::global::Error as GdError;

/// The file's text, or `None` if it doesn't exist.
pub fn read(path: &str) -> Option<String> {
    FileAccess::file_exists(path).then(|| FileAccess::get_file_as_string(path).to_string())
}

/// Write to a temporary file first, so a crash mid-write can't eat the old contents.
pub fn write_atomic(path: &str, text: &str) -> Result<(), String> {
    let tmp = format!("{path}.tmp");
    let mut file = FileAccess::open(&tmp, ModeFlags::WRITE).ok_or_else(|| format!("can't write {tmp}"))?;
    let ok = file.store_string(text);
    file.close();
    if !ok {
        return Err(format!("writing {tmp} failed"));
    }
    match DirAccess::rename_absolute(&tmp, path) {
        GdError::OK => Ok(()),
        e => Err(format!("can't replace {path}: {e:?}")),
    }
}
