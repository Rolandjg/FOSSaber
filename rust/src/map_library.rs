//! Finds maps to play: `--map <path>` arguments, then `user://maps/` (zips and unzipped folders),
//! then the demo maps bundled in `res://assets/maps/`, and keeps the library index (M7).
//!
//! `user://` is `~/.local/share/JelloSaber/` on Linux, `%APPDATA%\JelloSaber\` on Windows and the app's
//! private files folder on Quest (`tools/push_maps_quest.sh` copies maps there; the song browser
//! downloads there too).
//!
//! What each map is (title, artist, hash, …) is cached in `user://library.json` by path, file size
//! and modification time. New or changed maps are indexed on a background thread, so a big library
//! doesn't stall the menus; until then they show by file name.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use godot::classes::{DirAccess, FileAccess, Os, ProjectSettings};
use godot::prelude::*;

use crate::maps::library::{index_source, FileStamp, Library, LibraryEntry, MapMeta};
use crate::maps::source::SourceSpec;
use crate::user_files;

pub use crate::maps::library::{display_name, is_zip};

pub const USER_MAPS: &str = "user://maps";
pub const BUNDLED_MAPS: &str = "res://assets/maps";
pub const LIBRARY_FILE: &str = "user://library.json";

/// `--map a.zip --map=b.zip` → `[a.zip, b.zip]`.
pub fn parse_map_args<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.iter().map(AsRef::as_ref);
    while let Some(a) = it.next() {
        if let Some(path) = a.strip_prefix("--map=") {
            out.push(path.to_string());
        } else if a == "--map" {
            if let Some(path) = it.next() {
                out.push(path.to_string());
            }
        }
    }
    out
}

/// `dir/name`, without doubling the slash.
fn join(dir: &str, name: &str) -> String {
    format!("{}/{}", dir.trim_end_matches('/'), name)
}

/// Path of the folder's Info.dat (either case), if it has one.
fn info_file(dir: &str) -> Option<String> {
    ["Info.dat", "info.dat"].iter().map(|i| join(dir, i)).find(|p| FileAccess::file_exists(p))
}

/// Zips and map folders directly inside `dir`, sorted by name.
fn scan(dir: &str) -> Vec<String> {
    if !DirAccess::dir_exists_absolute(dir) {
        return Vec::new();
    }
    let mut out: Vec<String> = DirAccess::get_files_at(dir)
        .as_slice()
        .iter()
        .map(|f| f.to_string())
        .filter(|f| is_zip(f))
        .map(|f| join(dir, &f))
        .collect();
    for sub in DirAccess::get_directories_at(dir).as_slice() {
        let sub = join(dir, &sub.to_string());
        if info_file(&sub).is_some() {
            out.push(sub);
        }
    }
    out.sort_by_key(|p| p.to_lowercase());
    out
}

/// Every map we can find, in play order.
pub fn discover() -> Vec<String> {
    let args: Vec<String> =
        Os::singleton().get_cmdline_user_args().as_slice().iter().map(|a| a.to_string()).collect();
    let mut maps = parse_map_args(&args);
    maps.extend(scan(USER_MAPS));
    maps.extend(scan(BUNDLED_MAPS));
    maps.dedup();
    maps
}

/// Make sure `user://maps/` exists and return its real path, so we can tell the player where to put maps.
pub fn ensure_user_maps_dir() -> String {
    DirAccess::make_dir_recursive_absolute(USER_MAPS);
    globalize(USER_MAPS)
}

/// Real filesystem path for a `user://`, `res://` or absolute path.
pub fn globalize(path: &str) -> String {
    ProjectSettings::singleton().globalize_path(path).to_string()
}

/// How to open the map at `path`. `res://` zips are read here (they may live inside the app
/// package, where only Godot can read them); everything else is opened from the filesystem later,
/// on whichever thread does the work.
pub fn source_spec(path: &str) -> Result<SourceSpec, String> {
    if path.starts_with("res://") && is_zip(path) {
        let bytes = FileAccess::get_file_as_bytes(path);
        if bytes.is_empty() {
            return Err(format!("can't read {path}"));
        }
        return Ok(SourceSpec::Bytes(bytes.to_vec()));
    }
    let real = PathBuf::from(globalize(path));
    Ok(if is_zip(path) { SourceSpec::ZipFile(real) } else { SourceSpec::Dir(real) })
}

/// Size and modification time of a map zip, or of a map folder's Info.dat.
pub fn file_stamp(path: &str) -> FileStamp {
    let file = if is_zip(path) { Some(path.to_string()) } else { info_file(path) };
    let Some(file) = file else { return FileStamp::default() };
    if file.starts_with("res://") {
        // Inside the app package there is no real file; the modified time is all we get.
        return FileStamp { size: 0, modified: FileAccess::get_modified_time(&file) };
    }
    match std::fs::metadata(globalize(&file)) {
        Ok(m) => FileStamp {
            size: m.len(),
            modified: m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
        },
        Err(_) => FileStamp::default(),
    }
}

/// Unix time in seconds.
fn now() -> i64 {
    godot::classes::Time::singleton().get_unix_time_from_system() as i64
}

type Indexed = (String, Result<MapMeta, String>);

/// The library: every map found, what we know about each, and the indexing in progress.
pub struct MapLibrary {
    lib: Library,
    tx: Sender<Indexed>,
    rx: Receiver<Indexed>,
    /// Maps still being indexed.
    indexing: usize,
    dirty: bool,
    /// Goes up whenever the entries change, so views know to rebuild.
    generation: u64,
}

impl Default for MapLibrary {
    /// Empty, until [`load`](Self::load).
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { lib: Library::default(), tx, rx, indexing: 0, dirty: false, generation: 0 }
    }
}

impl MapLibrary {
    /// Find the maps, reuse the saved index for the ones that haven't changed, and start
    /// indexing the rest.
    pub fn load() -> Self {
        let saved = user_files::read(LIBRARY_FILE).map(|t| Library::from_json(&t)).unwrap_or_default();
        let found: Vec<(String, FileStamp)> = discover()
            .into_iter()
            .map(|p| {
                let stamp = file_stamp(&p);
                (p, stamp)
            })
            .collect();
        // A map seen for the first time is dated by its file, so "Newest" means something on day one.
        let (lib, stale) = Library::reconcile(&found, &saved, now());
        let (tx, rx) = channel();
        let mut me = Self { lib, tx, rx, indexing: 0, dirty: saved.entries.len() != found.len(), generation: 1 };
        for &i in &stale {
            let e = &mut me.lib.entries[i];
            if !saved.entries.iter().any(|s| s.path == e.path) && e.stamp.modified > 0 {
                e.added = e.stamp.modified as i64;
            }
        }
        let paths: Vec<String> = stale.iter().map(|&i| me.lib.entries[i].path.clone()).collect();
        godot_print!("[MapLibrary] {} map(s), {} to index", me.lib.entries.len(), paths.len());
        me.index(paths);
        me
    }

    /// Index `paths` on a worker thread; results arrive via `poll`. Saves now if there is nothing to do.
    fn index(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            self.save_if_dirty();
            return;
        }
        let mut jobs = Vec::new();
        for path in paths {
            match source_spec(&path) {
                Ok(spec) => jobs.push((path, spec)),
                Err(e) => {
                    self.lib.set_meta(&path, Err(e));
                    self.dirty = true;
                }
            }
        }
        self.indexing += jobs.len();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for (path, spec) in jobs {
                let meta = index_source(spec);
                if tx.send((path, meta)).is_err() {
                    return;
                }
            }
        });
    }

    /// Take in indexing results. Returns `true` if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((path, meta)) = self.rx.try_recv() {
            self.indexing = self.indexing.saturating_sub(1);
            if let Err(e) = &meta {
                godot_warn!("[MapLibrary] {}: {e}", display_name(&path));
            }
            self.lib.set_meta(&path, meta);
            self.dirty = true;
            changed = true;
        }
        if changed {
            self.generation += 1;
            if self.indexing == 0 {
                self.save_if_dirty();
            }
        }
        changed
    }

    /// Write the index file if anything changed since the last save.
    fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Err(e) = user_files::write_atomic(LIBRARY_FILE, &self.lib.to_json()) {
            godot_warn!("[MapLibrary] index not saved: {e}");
        }
    }

    /// The library model.
    pub fn library(&self) -> &Library {
        &self.lib
    }

    /// All entries, in discovery order.
    pub fn entries(&self) -> &[LibraryEntry] {
        &self.lib.entries
    }

    /// Bumped on every change to the entries.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Maps still being indexed.
    pub fn indexing(&self) -> usize {
        self.indexing
    }

    /// A map that just arrived (a download): add it and index it. Returns its index.
    pub fn add(&mut self, path: &str) -> usize {
        let i = self.lib.add(path, file_stamp(path), now());
        self.dirty = true;
        self.generation += 1;
        self.index(vec![path.to_string()]);
        i
    }

    /// Forget a map (its file is the caller's business).
    pub fn remove(&mut self, path: &str) {
        self.lib.remove(path);
        self.dirty = true;
        self.generation += 1;
        self.save_if_dirty();
    }

    /// Flip a favourite and save. Returns whether it is a favourite now.
    pub fn toggle_favorite(&mut self, hash: &str) -> bool {
        let on = self.lib.toggle_favorite(hash);
        self.dirty = true;
        self.generation += 1;
        self.save_if_dirty();
        on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_args() {
        let args = ["--demo", "--map", "/a/b.zip", "--map=c d.zip", "--map"];
        assert_eq!(parse_map_args(&args), vec!["/a/b.zip".to_string(), "c d.zip".to_string()]);
        assert!(parse_map_args::<&str>(&[]).is_empty());
    }
}
