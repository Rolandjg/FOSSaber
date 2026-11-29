//! The mod catalog: every mod anyone can install from the *Browse* screen.
//!
//! Mods are GitHub repos tagged with the `fossaber-mod` topic. A scheduled GitHub Action in the
//! index repo ([`INDEX_URL`]) searches for them, checks each one's `mod.json`, and publishes the
//! result as one `index.json`:
//!
//! ```json
//! { "format": 1, "updated": "2026-11-29T12:00:00Z", "mods": [
//!   { "repo": "someone/voxel-farm", "sha": "a1b2…", "id": "voxel_farm", "name": "Voxel Farm",
//!     "author": "someone", "version": "1.0.0", "description": "…", "api": 1,
//!     "stars": 42, "updated": "2026-11-20T…" } ] }
//! ```
//!
//! The game reads only that file (one request, no GitHub API rate limit) and installs a mod at
//! the commit the index checked (`repo@sha`). Each install leaves a [`SOURCE_FILE`] in the mod's
//! folder saying where it came from, so the catalog can tell installed mods from updated ones.

use serde_json::{json, Value};

use super::manifest;

/// The index the catalog is read from (`--mod-index=<url>` overrides it).
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/Rolandjg/fossaber-mod-index/main/index.json";
/// Written into an installed mod's folder: which repo and commit it was installed from.
pub const SOURCE_FILE: &str = "installed_from.json";

/// One mod in the index.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogMod {
    /// `owner/repo`.
    pub repo: String,
    /// The commit the index checked (empty if the index didn't say).
    pub sha: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub api: u32,
    pub stars: u32,
}

impl CatalogMod {
    /// What to hand the installer: `owner/repo@sha`, or just `owner/repo`.
    pub fn spec(&self) -> String {
        if self.sha.is_empty() {
            self.repo.clone()
        } else {
            format!("{}@{}", self.repo, self.sha)
        }
    }
}

/// Where an installed mod came from (its [`SOURCE_FILE`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    /// `owner/repo`.
    pub repo: String,
    /// The commit or branch installed; empty = the repo's default branch at the time.
    pub reference: String,
}

/// The text of a [`SOURCE_FILE`].
pub fn source_json(s: &Source) -> String {
    json!({ "repo": s.repo, "ref": s.reference }).to_string()
}

/// Read a [`SOURCE_FILE`]; `None` if it isn't one.
pub fn parse_source(text: &str) -> Option<Source> {
    let v: Value = serde_json::from_str(text).ok()?;
    let repo = v.get("repo")?.as_str()?.to_string();
    let reference = v.get("ref").and_then(Value::as_str).unwrap_or("").to_string();
    Some(Source { repo, reference })
}

/// A plausible `owner/repo` (the installer checks it properly).
fn valid_repo(s: &str) -> bool {
    let ok = |p: &str| !p.is_empty() && p.len() <= 100 && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    matches!(s.split_once('/'), Some((o, r)) if ok(o) && ok(r) && !r.contains('/'))
}

/// A string field, or "".
fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// Parse `index.json`. Entries without a valid repo, id and name are skipped. Errors are
/// user-facing strings.
pub fn parse(text_in: &str) -> Result<Vec<CatalogMod>, String> {
    let v: Value = serde_json::from_str(text_in).map_err(|_| "The mod list is damaged".to_string())?;
    let list = v.get("mods").and_then(Value::as_array).ok_or("The mod list is damaged")?;
    let mut out = Vec::new();
    for m in list {
        let repo = text(m, "repo");
        let id = text(m, "id");
        let name = text(m, "name");
        if !valid_repo(&repo) || !manifest::valid_id(&id) || name.is_empty() {
            continue;
        }
        let sha = text(m, "sha");
        // A commit id is hex; anything else is ignored rather than passed on as a ref.
        let sha = if sha.len() >= 7 && sha.len() <= 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) { sha } else { String::new() };
        out.push(CatalogMod {
            repo,
            sha,
            id,
            name,
            author: text(m, "author"),
            version: text(m, "version"),
            description: text(m, "description"),
            api: m.get("api").and_then(Value::as_u64).unwrap_or(1) as u32,
            stars: m.get("stars").and_then(Value::as_u64).unwrap_or(0) as u32,
        });
    }
    Ok(out)
}

/// Does `m` match the search `query` (every word, in its name, author, id or description)?
pub fn matches(m: &CatalogMod, query: &str) -> bool {
    let hay = format!("{} {} {} {}", m.name, m.author, m.id, m.description).to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

/// How a catalog mod stands against what's installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    /// Installed, and as new as the catalog's.
    Installed,
    /// Installed, but the catalog has a newer commit or version.
    Update,
    /// Written for a newer mod API than this game has.
    NeedsNewerGame,
}

/// What's installed under a catalog mod's id: its version and where it came from.
pub struct Installed<'a> {
    pub version: &'a str,
    pub source: Option<&'a Source>,
}

/// Compare a catalog mod with the installed mod of the same id (if any).
pub fn status(m: &CatalogMod, installed: Option<Installed>, game_api: u32) -> Status {
    if m.api > game_api {
        return Status::NeedsNewerGame;
    }
    let Some(i) = installed else { return Status::NotInstalled };
    match i.source {
        // Installed from this repo: the commit tells.
        Some(s) if s.repo.eq_ignore_ascii_case(&m.repo) && !m.sha.is_empty() && !s.reference.is_empty() => {
            if s.reference == m.sha { Status::Installed } else { Status::Update }
        }
        // Typed in, copied by hand, or from another repo: go by the version.
        _ => {
            if !m.version.is_empty() && m.version != i.version { Status::Update } else { Status::Installed }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{ "format": 1, "mods": [
        { "repo": "someone/voxel-farm", "sha": "a1b2c3d4e5f6", "id": "voxel_farm", "name": "Voxel Farm",
          "author": "someone", "version": "1.0.0", "description": "Pigs and cows.", "api": 1, "stars": 3 },
        { "repo": "bad", "id": "x", "name": "No owner" },
        { "repo": "a/b", "id": "Bad Id", "name": "Bad id" },
        { "repo": "a/b", "sha": "not hex!", "id": "future", "name": "Future", "api": 99 }
    ] }"#;

    #[test]
    fn parses_and_skips_bad_entries() {
        let list = parse(INDEX).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].spec(), "someone/voxel-farm@a1b2c3d4e5f6");
        assert_eq!(list[1].sha, "", "a sha that isn't hex is dropped");
        assert_eq!(list[1].spec(), "a/b");
        assert!(parse("nope").is_err());
        assert!(parse("{}").is_err());
    }

    #[test]
    fn search_needs_every_word() {
        let m = &parse(INDEX).unwrap()[0];
        assert!(matches(m, ""));
        assert!(matches(m, "voxel"));
        assert!(matches(m, "COWS someone"));
        assert!(!matches(m, "voxel sheep"));
    }

    #[test]
    fn status_by_commit_then_version() {
        let list = parse(INDEX).unwrap();
        let farm = &list[0];
        assert_eq!(status(farm, None, 1), Status::NotInstalled);
        assert_eq!(status(&list[1], None, 1), Status::NeedsNewerGame);
        let same = Source { repo: "Someone/Voxel-Farm".into(), reference: "a1b2c3d4e5f6".into() };
        let old = Source { repo: "someone/voxel-farm".into(), reference: "000000000000".into() };
        assert_eq!(status(farm, Some(Installed { version: "0.1", source: Some(&same) }), 1), Status::Installed);
        assert_eq!(status(farm, Some(Installed { version: "1.0.0", source: Some(&old) }), 1), Status::Update);
        // No source file (typed or copied in): the version decides.
        assert_eq!(status(farm, Some(Installed { version: "1.0.0", source: None }), 1), Status::Installed);
        assert_eq!(status(farm, Some(Installed { version: "0.9.0", source: None }), 1), Status::Update);
    }

    #[test]
    fn source_round_trips() {
        let s = Source { repo: "o/r".into(), reference: "abc1234".into() };
        assert_eq!(parse_source(&source_json(&s)), Some(s));
        assert_eq!(parse_source("{}"), None);
    }
}
