//! Installing mods from GitHub: `owner/repo` (or a github.com link) → the repository's zip →
//! a folder in `user://mods/`.
//!
//! The repo's default branch is fetched unless a branch or tag is named (`owner/repo@v1.2`,
//! or a `…/tree/<branch>` link). The mod is the folder in the zip that holds `mod.json` and
//! `main.lua` (the repo's top folder, or the shallowest one below it), so a repo can keep its
//! mod in a subfolder next to other things. It's unpacked to a temporary folder first and only
//! then replaces any older copy, so a failed install never breaks an installed mod.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use super::manifest::{self, Manifest, ENTRY_FILE, MANIFEST_FILE};

/// Most a mod may unpack to, and the most files it may have.
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB, uncompressed
const MAX_FILES: usize = 4000;

/// A GitHub repo to install from, parsed from what the user typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSpec {
    pub owner: String,
    pub repo: String,
    /// A branch, tag or commit; `None` = the default branch.
    pub reference: Option<String>,
}

impl RepoSpec {
    /// The zip of the repo at its reference (`HEAD` = the default branch). GitHub's archive
    /// server, not the API, so downloads don't count against the API's 60-an-hour limit.
    pub fn zip_url(&self) -> String {
        let reference = self.reference.as_deref().unwrap_or("HEAD");
        format!("https://codeload.github.com/{}/{}/zip/{reference}", self.owner, self.repo)
    }

    /// Short display form: `owner/repo` or `owner/repo@ref`.
    pub fn label(&self) -> String {
        match &self.reference {
            Some(r) => format!("{}/{}@{r}", self.owner, self.repo),
            None => format!("{}/{}", self.owner, self.repo),
        }
    }
}

/// A plausible GitHub owner or repo name (no path tricks).
fn valid_part(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// A plausible branch/tag/commit name; `/` allowed, `..` not.
fn valid_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
}

/// `owner/repo`, `owner/repo@ref`, `https://github.com/owner/repo(.git)(/tree/ref)`.
pub fn parse_spec(input: &str) -> Result<RepoSpec, String> {
    // Peel off scheme, `www.` and host so links and bare `owner/repo` look the same.
    let mut s = input.trim();
    for prefix in ["https://", "http://"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
        }
    }
    if let Some(rest) = s.strip_prefix("www.") {
        s = rest;
    }
    let from_link = s.starts_with("github.com/");
    if let Some(rest) = s.strip_prefix("github.com/") {
        s = rest;
    }
    let s = s.trim_end_matches('/');
    let (path, at_ref) = match s.split_once('@') {
        Some((p, r)) => (p, Some(r.to_string())),
        None => (s, None),
    };
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 2 {
        return Err("Type it as owner/repo".into());
    }
    let owner = parts[0];
    let repo = parts[1].trim_end_matches(".git");
    let mut reference = at_ref;
    if parts.len() > 2 {
        // github.com/owner/repo/tree/<ref…>
        if from_link && parts.len() >= 4 && parts[2] == "tree" {
            reference = Some(parts[3..].join("/"));
        } else {
            return Err("Type it as owner/repo".into());
        }
    }
    if !valid_part(owner) || !valid_part(repo) {
        return Err("That isn't a GitHub owner/repo".into());
    }
    if let Some(r) = &reference {
        if !valid_ref(r) {
            return Err("That branch name looks wrong".into());
        }
    }
    Ok(RepoSpec { owner: owner.into(), repo: repo.into(), reference })
}

/// A zip entry's path relative to the mod's root, or `None` if it's outside it or unsafe.
fn relative_to(name: &Path, root: &Path) -> Option<PathBuf> {
    let rel = name.strip_prefix(root).ok()?;
    // Only plain names: no `..`, no absolute parts. Empty = the root folder itself.
    let unsafe_part = rel.components().any(|c| !matches!(c, Component::Normal(_)));
    if rel.as_os_str().is_empty() || unsafe_part {
        return None;
    }
    Some(rel.to_path_buf())
}

/// Find the mod in a zip: the shallowest folder with both `mod.json` and `main.lua`.
fn find_root(names: &[PathBuf]) -> Option<PathBuf> {
    let is_manifest = |n: &&PathBuf| n.file_name().is_some_and(|f| f == MANIFEST_FILE);
    let folder_of = |n: &PathBuf| n.parent().map(Path::to_path_buf).unwrap_or_default();
    let has_entry = |root: &PathBuf| names.iter().any(|n| n == &root.join(ENTRY_FILE));
    names
        .iter()
        .filter(is_manifest)
        .map(folder_of)
        .filter(has_entry)
        .min_by_key(|root| root.components().count())
}

/// Unpack the mod in `zip` into `mods_dir/<id>/` (replacing an older copy).
pub fn install_zip(zip: &[u8], mods_dir: &Path) -> Result<Manifest, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| format!("Not a zip: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err("Too many files".into());
    }
    // Sanitised entry names; unsafe ones become "" and are skipped later.
    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let f = archive.by_index(i).map_err(|e| e.to_string())?;
        names.push(f.enclosed_name().unwrap_or_default());
    }
    let root = find_root(&names).ok_or("No mod.json and main.lua found")?;
    let manifest = {
        // Zip names always use `/`, even when built on Windows paths.
        let zip_name = root.join(MANIFEST_FILE).to_string_lossy().replace('\\', "/");
        let mut f = archive.by_name(&zip_name).map_err(|e| e.to_string())?;
        let mut text = String::new();
        f.read_to_string(&mut text).map_err(|e| format!("mod.json: {e}"))?;
        manifest::parse(&text)?
    };

    fs::create_dir_all(mods_dir).map_err(|e| format!("Can't make the mods folder: {e}"))?;
    let staging = mods_dir.join(format!(".installing_{}", manifest.id));
    let _ = fs::remove_dir_all(&staging);
    // Unpack into staging; a closure so any error lands in one cleanup path.
    let result = (|| -> Result<(), String> {
        let mut total = 0u64;
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = relative_to(&names[i], &root) else { continue };
            let out = staging.join(&rel);
            if f.is_dir() {
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                continue;
            }
            total += f.size(); // declared uncompressed size
            if total > MAX_TOTAL_BYTES {
                return Err("The mod is too big".into());
            }
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut data = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut data).map_err(|e| format!("{}: {e}", rel.display()))?;
            fs::write(&out, data).map_err(|e| format!("{}: {e}", rel.display()))?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    let dest = mods_dir.join(&manifest.id);
    let _ = fs::remove_dir_all(&dest);
    fs::rename(&staging, &dest).map_err(|e| format!("Can't move the mod into place: {e}"))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Build an in-memory zip of uncompressed files.
    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn parses_specs() {
        let s = parse_spec("someone/cool-mod").unwrap();
        assert_eq!((s.owner.as_str(), s.repo.as_str(), s.reference.as_deref()), ("someone", "cool-mod", None));
        assert_eq!(parse_spec("someone/cool-mod@v2").unwrap().reference.as_deref(), Some("v2"));
        let s = parse_spec("https://github.com/someone/cool-mod.git").unwrap();
        assert_eq!(s.repo, "cool-mod");
        let s = parse_spec("github.com/someone/cool-mod/tree/feature/x").unwrap();
        assert_eq!(s.reference.as_deref(), Some("feature/x"));
        assert!(parse_spec("justone").is_err());
        assert!(parse_spec("a/b/c").is_err());
        assert!(parse_spec("../x/y").is_err());
        assert!(parse_spec("a b/c").is_err());
        assert_eq!(parse_spec(" o/r ").unwrap().zip_url(), "https://codeload.github.com/o/r/zip/HEAD");
    }

    #[test]
    fn installs_from_a_repo_zip() {
        let dir = std::env::temp_dir().join(format!("jello_mod_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let zip = make_zip(&[
            ("someone-cool-mod-abc123/README.md", b"readme"),
            ("someone-cool-mod-abc123/mod/mod.json", br#"{"id":"cool","name":"Cool"}"#),
            ("someone-cool-mod-abc123/mod/main.lua", b"log('hi')"),
            ("someone-cool-mod-abc123/mod/sounds/a.ogg", b"ogg"),
            ("someone-cool-mod-abc123/other/deep/mod.json", br#"{"id":"no","name":"No"}"#),
        ]);
        let m = install_zip(&zip, &dir).unwrap();
        assert_eq!(m.id, "cool");
        assert_eq!(fs::read(dir.join("cool/main.lua")).unwrap(), b"log('hi')");
        assert!(dir.join("cool/sounds/a.ogg").exists());
        assert!(!dir.join("cool/README.md").exists());
        // Reinstalling replaces it.
        let zip2 = make_zip(&[("r/mod.json", br#"{"id":"cool","name":"Cool"}"#), ("r/main.lua", b"v2")]);
        install_zip(&zip2, &dir).unwrap();
        assert_eq!(fs::read(dir.join("cool/main.lua")).unwrap(), b"v2");
        assert!(!dir.join("cool/sounds").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_zips_without_a_mod() {
        let dir = std::env::temp_dir().join("jello_mod_test_none");
        let zip = make_zip(&[("r/mod.json", br#"{"id":"x","name":"X"}"#)]);
        assert!(install_zip(&zip, &dir).is_err());
        assert!(install_zip(b"not a zip", &dir).is_err());
    }
}
