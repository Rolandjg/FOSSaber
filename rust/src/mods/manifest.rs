//! `mod.json`: who a mod is. Read without running any Lua, so the menu can list mods that are
//! off (or broken).
//!
//! ```json
//! { "id": "voxel_farm", "name": "Voxel Farm", "version": "1.0.0", "author": "someone",
//!   "description": "Pigs and cows instead of blocks.", "api": 1 }
//! ```
//!
//! Only `id` and `name` are required. The id is lowercase letters, digits, `_` and `-` (it names
//! the mod's folder and its saved data). `api` is the Lua API version the mod was written for
//! (default 1); a mod for a newer API than the game's is listed but can't be turned on.

use serde_json::Value;

/// The file every mod has next to its entry point.
pub const MANIFEST_FILE: &str = "mod.json";
/// The entry point every mod runs.
pub const ENTRY_FILE: &str = "main.lua";

/// A parsed `mod.json`. Missing optional strings are empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub api: u32,
    /// Optional link back (e.g. the GitHub repo).
    pub url: String,
}

/// A valid mod id: 1–64 of `a-z 0-9 _ -`.
pub fn valid_id(id: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    !id.is_empty() && id.len() <= 64 && id.bytes().all(allowed)
}

/// Turn any name into a valid id (`My Cool Mod!` → `my_cool_mod`).
pub fn make_id(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with(['_', '-']) {
            // One separator at most between words, never leading. Other punctuation is dropped.
            if c == '-' || c == '_' {
                id.push(c);
            } else if c.is_whitespace() || c == '.' {
                id.push('_');
            }
        }
    }
    let id = id.trim_end_matches(['_', '-']).chars().take(64).collect::<String>();
    if id.is_empty() { "mod".to_string() } else { id }
}

/// Parse and validate `mod.json` text. Errors are user-facing strings.
pub fn parse(text: &str) -> Result<Manifest, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("mod.json: {e}"))?;
    let obj = v.as_object().ok_or("mod.json: not an object")?;
    // A trimmed string field, or "" if missing / not a string.
    let s = |k: &str| obj.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let id = s("id");
    if !valid_id(&id) {
        return Err(format!("mod.json: bad id {id:?} (use a-z, 0-9, _ and -)"));
    }
    let name = s("name");
    if name.is_empty() {
        return Err("mod.json: no name".into());
    }
    let api = match obj.get("api") {
        None => 1,
        Some(v) => {
            let in_range = v.as_u64().filter(|&n| n >= 1 && n <= u32::MAX as u64);
            in_range.ok_or("mod.json: api must be a whole number")? as u32
        }
    };
    Ok(Manifest {
        id,
        name,
        version: s("version"),
        author: s("author"),
        description: s("description"),
        api,
        url: s("url"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_full_manifest() {
        let m = parse(r#"{"id":"voxel_farm","name":"Voxel Farm","version":"1.0","author":"me","description":"d","api":1}"#).unwrap();
        assert_eq!(m.id, "voxel_farm");
        assert_eq!(m.name, "Voxel Farm");
        assert_eq!(m.api, 1);
    }

    #[test]
    fn defaults_and_errors() {
        let m = parse(r#"{"id":"a","name":"A"}"#).unwrap();
        assert_eq!((m.api, m.version.as_str()), (1, ""));
        assert!(parse(r#"{"id":"Bad Id","name":"A"}"#).is_err());
        assert!(parse(r#"{"id":"a"}"#).is_err());
        assert!(parse(r#"{"id":"a","name":"A","api":0}"#).is_err());
        assert!(parse("[]").is_err());
    }

    #[test]
    fn makes_ids() {
        assert_eq!(make_id("My Cool Mod!"), "my_cool_mod");
        assert_eq!(make_id("jello-saber-mod"), "jello-saber-mod");
        assert_eq!(make_id("!!!"), "mod");
        assert!(valid_id(&make_id("Ünïcode name")));
    }
}
