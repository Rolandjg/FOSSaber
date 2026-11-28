//! The local song library (M7): what each map on disk is (title, artist, mapper, BPM, hash,
//! difficulties), cached in `user://library.json` so a restart doesn't reopen every zip, plus
//! favourites, search and sorting.
//!
//! The engine side ([`map_library`](crate::map_library)) finds the files and runs the indexing
//! on a background thread; this module is pure Rust.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::model::Difficulty;
use super::package::MapPackage;
use super::source::SourceSpec;

const FORMAT_VERSION: i64 = 1;

/// Ends in `.zip`, any case.
pub fn is_zip(path: &str) -> bool {
    path.len() > 4 && path.is_char_boundary(path.len() - 4) && path[path.len() - 4..].eq_ignore_ascii_case(".zip")
}

/// Short display name: file or folder name without `.zip`.
pub fn display_name(path: &str) -> String {
    let base = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path);
    if is_zip(base) { base[..base.len() - 4].to_string() } else { base.to_string() }
}

/// Size and modification time: when either changes, the map is indexed again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileStamp {
    pub size: u64,
    /// Unix seconds.
    pub modified: u64,
}

/// What the library shows and sorts by: Info.dat's names plus the level hash.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMeta {
    pub song_name: String,
    pub song_sub_name: String,
    pub song_author: String,
    pub mapper: String,
    pub bpm: f64,
    /// BeatSaver level hash (lowercase hex).
    pub hash: String,
    /// Playable difficulties: (characteristic, difficulty), in Info.dat order.
    pub difficulties: Vec<(String, Difficulty)>,
}

impl MapMeta {
    /// Summary of a loaded package for the index.
    pub fn from_package(pkg: &MapPackage) -> Self {
        let info = &pkg.info;
        Self {
            song_name: info.song_name.clone(),
            song_sub_name: info.song_sub_name.clone(),
            song_author: info.song_author.clone(),
            mapper: info.mapper.clone(),
            bpm: info.bpm,
            hash: pkg.level_hash(),
            difficulties: info.playable_difficulties().map(|d| (d.characteristic.clone(), d.difficulty)).collect(),
        }
    }

    /// Song name plus sub-name, if any.
    pub fn title(&self) -> String {
        if self.song_sub_name.trim().is_empty() {
            self.song_name.clone()
        } else {
            format!("{} {}", self.song_name, self.song_sub_name)
        }
    }

    /// Hardest playable difficulty, for the list rows.
    pub fn hardest(&self) -> Option<Difficulty> {
        self.difficulties.iter().map(|d| d.1).max()
    }

    /// Index-file form (see `from_json`).
    fn to_json(&self) -> Value {
        json!({
            "songName": self.song_name,
            "songSubName": self.song_sub_name,
            "songAuthor": self.song_author,
            "mapper": self.mapper,
            "bpm": self.bpm,
            "hash": self.hash,
            "difficulties": self.difficulties.iter().map(|(c, d)| json!([c, d.label()])).collect::<Vec<_>>(),
        })
    }

    /// Read back `to_json`; `None` without a hash.
    fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let hash = s("hash");
        if hash.is_empty() {
            return None;
        }
        let difficulties = v
            .get("difficulties")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|d| Some((d.get(0)?.as_str()?.to_string(), Difficulty::parse(d.get(1)?.as_str()?)?)))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            song_name: s("songName"),
            song_sub_name: s("songSubName"),
            song_author: s("songAuthor"),
            mapper: s("mapper"),
            bpm: v.get("bpm").and_then(Value::as_f64).unwrap_or(0.0),
            hash,
            difficulties,
        })
    }
}

/// Open a map and read what the library needs. Pure Rust: runs on the indexing thread.
pub fn index_source(spec: SourceSpec) -> Result<MapMeta, String> {
    let pkg = MapPackage::open(spec.open().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if !pkg.has_file(&pkg.info.song_file) {
        return Err(format!("the song file {} is missing", pkg.info.song_file));
    }
    Ok(MapMeta::from_package(&pkg))
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    /// As found: `user://maps/…`, `res://…` or an absolute path.
    pub path: String,
    pub stamp: FileStamp,
    /// When it joined the library (unix seconds).
    pub added: i64,
    /// `None` until indexed; `Err` if it isn't a map we can read.
    pub meta: Option<Result<MapMeta, String>>,
}

impl LibraryEntry {
    /// A not-yet-indexed entry.
    pub fn new(path: &str, stamp: FileStamp, added: i64) -> Self {
        Self { path: path.to_string(), stamp, added, meta: None }
    }

    /// Metadata, if indexed successfully.
    pub fn ok(&self) -> Option<&MapMeta> {
        self.meta.as_ref()?.as_ref().ok()
    }

    /// Why indexing failed, if it did.
    pub fn error(&self) -> Option<&str> {
        self.meta.as_ref()?.as_ref().err().map(String::as_str)
    }

    /// Level hash, if indexed successfully.
    pub fn hash(&self) -> Option<&str> {
        self.ok().map(|m| m.hash.as_str())
    }

    /// The title, or the file name until it is indexed.
    pub fn title(&self) -> String {
        self.ok().map_or_else(|| display_name(&self.path), MapMeta::title)
    }

    /// Every search word (lowercase) appears in the name, title, artist or mapper.
    fn matches(&self, words: &[String]) -> bool {
        let mut hay = display_name(&self.path).to_lowercase();
        if let Some(m) = self.ok() {
            for s in [&m.song_name, &m.song_sub_name, &m.song_author, &m.mapper] {
                hay.push('\n');
                hay.push_str(&s.to_lowercase());
            }
        }
        words.iter().all(|w| hay.contains(w.as_str()))
    }

    /// Index-file form: metadata or error, plus path, stamp and added time.
    fn to_json(&self) -> Value {
        let mut v = match &self.meta {
            Some(Ok(m)) => m.to_json(),
            Some(Err(e)) => json!({ "error": e }),
            None => json!({}),
        };
        v["path"] = json!(self.path);
        v["size"] = json!(self.stamp.size);
        v["modified"] = json!(self.stamp.modified);
        v["added"] = json!(self.added);
        v
    }

    /// Read back `to_json`; `None` without a path.
    fn from_json(v: &Value) -> Option<Self> {
        let path = v.get("path")?.as_str()?.to_string();
        let stamp = FileStamp {
            size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
            modified: v.get("modified").and_then(Value::as_u64).unwrap_or(0),
        };
        let added = v.get("added").and_then(Value::as_i64).unwrap_or(0);
        let meta = match v.get("error").and_then(Value::as_str) {
            Some(e) => Some(Err(e.to_string())),
            None => MapMeta::from_json(v).map(Ok),
        };
        Some(Self { path, stamp, added, meta })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Title,
    Artist,
    Mapper,
    Bpm,
    /// Newest first.
    Added,
    /// Best accuracy first; unplayed maps last.
    Best,
}

impl SortKey {
    pub const ALL: [SortKey; 6] = [Self::Title, Self::Artist, Self::Mapper, Self::Bpm, Self::Added, Self::Best];

    /// Name shown on the sort button.
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Mapper => "Mapper",
            Self::Bpm => "BPM",
            Self::Added => "Newest",
            Self::Best => "Best score",
        }
    }

    /// Next (`dir` = 1) or previous (-1) sort key, wrapping.
    pub fn step(self, dir: i32) -> Self {
        let i = Self::ALL.iter().position(|&k| k == self).unwrap_or(0) as i32;
        Self::ALL[(i + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// How the list is narrowed and ordered.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewOptions {
    pub query: String,
    pub sort: SortKey,
    pub favorites_only: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self { query: String::new(), sort: SortKey::Title, favorites_only: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub entries: Vec<LibraryEntry>,
    /// Level hashes.
    favorites: BTreeSet<String>,
}

impl Library {
    /// The maps found on disk (`(path, stamp)`, in discovery order), with whatever the saved
    /// index already knows about them. `now` dates maps seen for the first time. Returns the
    /// library and the entries that need indexing.
    pub fn reconcile(found: &[(String, FileStamp)], saved: &Library, now: i64) -> (Library, Vec<usize>) {
        let mut entries = Vec::with_capacity(found.len());
        let mut stale = Vec::new();
        for (path, stamp) in found {
            if entries.iter().any(|e: &LibraryEntry| &e.path == path) {
                continue;
            }
            let old = saved.entries.iter().find(|e| &e.path == path);
            match old {
                Some(e) if e.stamp == *stamp && e.meta.is_some() => entries.push(e.clone()),
                _ => {
                    stale.push(entries.len());
                    entries.push(LibraryEntry::new(path, *stamp, old.map_or(now, |e| e.added)));
                }
            }
        }
        (Library { entries, favorites: saved.favorites.clone() }, stale)
    }

    /// Index of the entry at `path`.
    pub fn find_path(&self, path: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.path == path)
    }

    /// Index of the entry with this level hash (case-insensitive).
    pub fn find_hash(&self, hash: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.hash().is_some_and(|h| h.eq_ignore_ascii_case(hash)))
    }

    /// Add a map (or reset an existing one for re-indexing). Returns its index.
    pub fn add(&mut self, path: &str, stamp: FileStamp, now: i64) -> usize {
        match self.find_path(path) {
            Some(i) => {
                self.entries[i].stamp = stamp;
                self.entries[i].meta = None;
                i
            }
            None => {
                self.entries.push(LibraryEntry::new(path, stamp, now));
                self.entries.len() - 1
            }
        }
    }

    /// Indexing finished for `path` (ignored if it has left the library meanwhile).
    pub fn set_meta(&mut self, path: &str, meta: Result<MapMeta, String>) -> Option<usize> {
        let i = self.find_path(path)?;
        self.entries[i].meta = Some(meta);
        Some(i)
    }

    /// Drop the entry at `path`.
    pub fn remove(&mut self, path: &str) {
        self.entries.retain(|e| e.path != path);
    }

    pub fn is_favorite(&self, hash: &str) -> bool {
        self.favorites.contains(hash)
    }

    /// Returns whether it is a favourite now.
    pub fn toggle_favorite(&mut self, hash: &str) -> bool {
        if !self.favorites.remove(hash) {
            self.favorites.insert(hash.to_string());
            return true;
        }
        false
    }

    /// Indices of the entries to show, in order. `best` gives a map's best accuracy by hash.
    pub fn view(&self, opts: &ViewOptions, best: &dyn Fn(&str) -> Option<f64>) -> Vec<usize> {
        let words: Vec<String> = opts.query.to_lowercase().split_whitespace().map(str::to_string).collect();
        let mut out: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                e.matches(&words) && (!opts.favorites_only || e.hash().is_some_and(|h| self.is_favorite(h)))
            })
            .collect();
        let key = |e: &LibraryEntry| -> Option<String> {
            let m = e.ok()?;
            Some(match opts.sort {
                SortKey::Artist => m.song_author.to_lowercase(),
                SortKey::Mapper => m.mapper.to_lowercase(),
                _ => String::new(),
            })
        };
        let title = |e: &LibraryEntry| e.title().to_lowercase();
        out.sort_by(|&a, &b| {
            let (ea, eb) = (&self.entries[a], &self.entries[b]);
            // Maps we can't read (or haven't read yet) go last, by name.
            let first = match (ea.ok(), eb.ok()) {
                (Some(ma), Some(mb)) => match opts.sort {
                    SortKey::Title => Ordering::Equal,
                    SortKey::Artist | SortKey::Mapper => key(ea).cmp(&key(eb)),
                    SortKey::Bpm => ma.bpm.total_cmp(&mb.bpm),
                    SortKey::Added => eb.added.cmp(&ea.added),
                    SortKey::Best => {
                        let (ba, bb) = (best(&ma.hash), best(&mb.hash));
                        // Some(x) before None, higher first.
                        bb.map(|v| (1, v)).partial_cmp(&ba.map(|v| (1, v))).unwrap_or(Ordering::Equal)
                    }
                },
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            };
            first.then_with(|| title(ea).cmp(&title(eb))).then_with(|| ea.path.cmp(&eb.path))
        });
        out
    }

    /// The index file (pretty JSON).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&json!({
            "version": FORMAT_VERSION,
            "favorites": self.favorites.iter().collect::<Vec<_>>(),
            "maps": self.entries.iter().map(LibraryEntry::to_json).collect::<Vec<_>>(),
        }))
        .unwrap_or_default()
    }

    /// Parse the saved index. Anything unreadable is dropped (it just gets indexed again).
    pub fn from_json(text: &str) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return Self::default() };
        let entries = v.get("maps").and_then(Value::as_array).map_or_else(Vec::new, |a| {
            a.iter().filter_map(LibraryEntry::from_json).collect()
        });
        let favorites = v
            .get("favorites")
            .and_then(Value::as_array)
            .map_or_else(BTreeSet::new, |a| a.iter().filter_map(|h| h.as_str().map(str::to_string)).collect());
        Self { entries, favorites }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::source::tests::make_zip;

    /// Test metadata with one Expert Standard difficulty.
    fn meta(title: &str, artist: &str, mapper: &str, bpm: f64, hash: &str) -> MapMeta {
        MapMeta {
            song_name: title.into(),
            song_sub_name: String::new(),
            song_author: artist.into(),
            mapper: mapper.into(),
            bpm,
            hash: hash.into(),
            difficulties: vec![("Standard".into(), Difficulty::Expert)],
        }
    }

    /// Test stamp of a given size.
    fn stamp(size: u64) -> FileStamp {
        FileStamp { size, modified: 100 }
    }

    /// A small indexed library for the sort/search tests.
    fn sample() -> Library {
        let mut lib = Library::default();
        for (k, (t, a, m, bpm)) in
            [("beta", "Zed", "mapperB", 180.0), ("Alpha", "yan", "mapperA", 90.0), ("gamma", "Xi", "mapperC", 120.0)]
                .into_iter()
                .enumerate()
        {
            let path = format!("user://maps/{t}.zip");
            let i = lib.add(&path, stamp(1), 10 + k as i64);
            lib.set_meta(&path, Ok(meta(t, a, m, bpm, &format!("h{k}"))));
            assert_eq!(i, k);
        }
        lib.add("user://maps/broken.zip", stamp(1), 50);
        lib.set_meta("user://maps/broken.zip", Err("bad zip".into()));
        lib.add("user://maps/aaa pending", stamp(1), 60);
        lib
    }

    #[test]
    fn names() {
        assert!(is_zip("x.ZIP"));
        assert!(!is_zip(".zip") && !is_zip("zip") && !is_zip("ü.zi"));
        assert_eq!(display_name("user://maps/1a0b6 (Empires).zip"), "1a0b6 (Empires)");
        assert_eq!(display_name("C:\\maps\\Folder\\"), "Folder");
    }

    #[test]
    fn sorts_and_searches() {
        let lib = sample();
        let titles = |v: Vec<usize>| v.iter().map(|&i| lib.entries[i].title()).collect::<Vec<_>>();
        let none = |_: &str| None;
        let mut opts = ViewOptions::default();
        // Unreadable and not-yet-indexed maps go last, by name.
        assert_eq!(titles(lib.view(&opts, &none)), ["Alpha", "beta", "gamma", "aaa pending", "broken"]);
        opts.sort = SortKey::Artist;
        assert_eq!(titles(lib.view(&opts, &none))[..3], ["gamma", "Alpha", "beta"]);
        opts.sort = SortKey::Bpm;
        assert_eq!(titles(lib.view(&opts, &none))[..3], ["Alpha", "gamma", "beta"]);
        opts.sort = SortKey::Added;
        assert_eq!(titles(lib.view(&opts, &none))[..3], ["gamma", "Alpha", "beta"]);
        opts.sort = SortKey::Best;
        let best = |h: &str| match h {
            "h0" => Some(0.5),
            "h2" => Some(0.9),
            _ => None,
        };
        assert_eq!(titles(lib.view(&opts, &best))[..3], ["gamma", "beta", "Alpha"]);

        // Every word must match somewhere: title, artist, mapper or file name.
        opts.sort = SortKey::Title;
        opts.query = "  MAPPERa ".into();
        assert_eq!(titles(lib.view(&opts, &none)), ["Alpha"]);
        opts.query = "a z".into();
        assert_eq!(titles(lib.view(&opts, &none)), ["beta"]);
        opts.query = "brok".into();
        assert_eq!(titles(lib.view(&opts, &none)), ["broken"]);
    }

    #[test]
    fn favorites() {
        let mut lib = sample();
        assert!(lib.toggle_favorite("h2"));
        let opts = ViewOptions { favorites_only: true, ..Default::default() };
        assert_eq!(lib.view(&opts, &|_| None), vec![2]);
        assert!(!lib.toggle_favorite("h2"));
        assert!(lib.view(&opts, &|_| None).is_empty());
    }

    #[test]
    fn reconcile_reuses_the_index_and_round_trips() {
        let mut saved = sample();
        saved.toggle_favorite("h1");
        let saved = Library::from_json(&saved.to_json());
        assert_eq!(saved.entries.len(), 5);
        assert_eq!(saved.entries[4].meta, None);
        assert_eq!(saved.entries[3].error(), Some("bad zip"));
        assert_eq!(saved.entries[1].ok().unwrap().difficulties, vec![("Standard".into(), Difficulty::Expert)]);

        let found = vec![
            ("user://maps/gamma.zip".to_string(), stamp(1)), // unchanged
            ("user://maps/beta.zip".to_string(), stamp(2)),  // changed size
            ("user://maps/new.zip".to_string(), stamp(1)),   // new
            ("user://maps/aaa pending".to_string(), stamp(1)), // never finished indexing
            ("user://maps/gamma.zip".to_string(), stamp(1)), // listed twice
        ];
        let (lib, stale) = Library::reconcile(&found, &saved, 999);
        assert_eq!(lib.entries.len(), 4);
        assert_eq!(stale, vec![1, 2, 3]);
        assert!(lib.entries[0].ok().is_some());
        assert_eq!(lib.entries[1].added, 10); // keeps its date
        assert_eq!(lib.entries[2].added, 999);
        assert!(lib.is_favorite("h1"));
        assert_eq!(lib.find_hash("H2"), Some(0));
        assert_eq!(Library::from_json("not json"), Library::default());
    }

    #[test]
    fn indexes_a_zip() {
        let bytes = make_zip(&[
            ("Info.dat", include_bytes!("../../fixtures/v2/Info.dat")),
            ("ExpertStandard.dat", include_bytes!("../../fixtures/v2/ExpertStandard.dat")),
            ("song.egg", b"OggS"),
        ]);
        let m = index_source(SourceSpec::Bytes(bytes)).unwrap();
        assert_eq!(m.hash.len(), 40);
        assert!(!m.difficulties.is_empty());
        assert_eq!(m.hardest(), m.difficulties.iter().map(|d| d.1).max());
        let no_song = make_zip(&[("Info.dat", include_bytes!("../../fixtures/v2/Info.dat"))]);
        assert!(index_source(SourceSpec::Bytes(no_song)).unwrap_err().contains("song"));
        assert!(index_source(SourceSpec::Bytes(b"junk".to_vec())).is_err());
    }
}
