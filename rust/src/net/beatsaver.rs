//! The BeatSaver API (`api.beatsaver.com`), pure Rust: building search URLs, reading the
//! responses, filters, and the paged result list the song browser shows. The HTTP itself goes
//! through Godot's `HTTPRequest` ([`http`](super::http)), so TLS works the same on every platform.
//!
//! Search: `GET /search/text/{page}?q=…&order=Latest|Relevance|Rating|Curated&…`, 20 maps a page.
//! Filters the API has are sent along (NPS, BPM, length, tags, ranked, curated, verified,
//! AI-made, mods); the difficulty filter isn't one of them, so it is applied here, and the list
//! fetches further pages until a filtered page is full ([`Browse`]).

use serde_json::Value;

use crate::maps::model::{is_playable_characteristic, Difficulty};

pub const API: &str = "https://api.beatsaver.com";
/// Generic on purpose: no player details go to BeatSaver.
pub const USER_AGENT: &str = "FOSSaber/0.1 (Godot)";
/// Pages fetched on their own (to fill a filtered view) before waiting for the player.
const MAX_AUTO_FETCH: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Latest,
    Relevance,
    Rating,
    Curated,
}

impl Order {
    pub const ALL: [Order; 4] = [Self::Latest, Self::Relevance, Self::Rating, Self::Curated];

    /// Name shown on the order button.
    pub fn label(self) -> &'static str {
        match self {
            Self::Latest => "Latest",
            Self::Relevance => "Relevance",
            Self::Rating => "Rating",
            Self::Curated => "Curated",
        }
    }

    /// Next (`dir` = 1) or previous (-1) order, wrapping.
    pub fn step(self, dir: i32) -> Self {
        let i = Self::ALL.iter().position(|&o| o == self).unwrap_or(0) as i32;
        Self::ALL[(i + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// A filter range: label, min, max (`None` = open).
type Band = (&'static str, Option<f64>, Option<f64>);

pub const NPS_BANDS: [Band; 6] = [
    ("Any", None, None),
    ("under 3", None, Some(3.0)),
    ("3 – 5", Some(3.0), Some(5.0)),
    ("5 – 7", Some(5.0), Some(7.0)),
    ("7 – 9", Some(7.0), Some(9.0)),
    ("9 and up", Some(9.0), None),
];
pub const BPM_BANDS: [Band; 5] = [
    ("Any", None, None),
    ("under 100", None, Some(100.0)),
    ("100 – 140", Some(100.0), Some(140.0)),
    ("140 – 180", Some(140.0), Some(180.0)),
    ("180 and up", Some(180.0), None),
];
/// Seconds.
pub const LENGTH_BANDS: [Band; 5] = [
    ("Any", None, None),
    ("under 2 min", None, Some(120.0)),
    ("2 – 4 min", Some(120.0), Some(240.0)),
    ("4 – 6 min", Some(240.0), Some(360.0)),
    ("6 min and up", Some(360.0), None),
];
/// BeatSaver tag slugs (genres first, then styles).
pub const TAGS: [&str; 21] = [
    "pop", "rock", "electronic", "hip-hop-rap", "dance", "house", "dubstep", "drum-and-bass", "metal", "anime",
    "j-pop", "k-pop", "vocaloid", "video-game-soundtrack", "tv-movie-soundtrack", "classical-orchestral", "tech",
    "speed", "balanced", "accuracy", "fitness",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Filters {
    /// Only maps with this (playable) difficulty. Applied here, not by the API.
    pub difficulty: Option<Difficulty>,
    /// Indices into [`NPS_BANDS`], [`BPM_BANDS`], [`LENGTH_BANDS`]; 0 = any.
    pub nps: usize,
    pub bpm: usize,
    pub length: usize,
    /// Index into [`TAGS`], `None` = any.
    pub tag: Option<usize>,
    pub ranked: bool,
    pub curated: bool,
    pub verified: bool,
    /// Show AI-made (automapped) maps too.
    pub ai: bool,
    /// Show maps that need Noodle or Mapping Extensions (we can't play those difficulties).
    pub modded: bool,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            difficulty: None,
            nps: 0,
            bpm: 0,
            length: 0,
            tag: None,
            ranked: false,
            curated: false,
            verified: false,
            ai: false,
            modded: false,
        }
    }
}

impl Filters {
    /// How many filters differ from the defaults.
    pub fn active(&self) -> usize {
        let d = Self::default();
        FilterField::ALL.iter().filter(|f| f.value(self) != f.value(&d)).count()
    }
}

/// One row on the filters screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterField {
    Difficulty,
    Nps,
    Bpm,
    Length,
    Tag,
    Ranked,
    Curated,
    Verified,
    Ai,
    Modded,
}

impl FilterField {
    pub const ALL: [FilterField; 10] = [
        Self::Difficulty,
        Self::Nps,
        Self::Bpm,
        Self::Length,
        Self::Tag,
        Self::Ranked,
        Self::Curated,
        Self::Verified,
        Self::Ai,
        Self::Modded,
    ];

    /// Row label in the filter panel.
    pub fn label(self) -> &'static str {
        match self {
            Self::Difficulty => "Difficulty",
            Self::Nps => "Notes/second",
            Self::Bpm => "BPM",
            Self::Length => "Length",
            Self::Tag => "Tag",
            Self::Ranked => "Ranked only",
            Self::Curated => "Curated only",
            Self::Verified => "Verified mappers",
            Self::Ai => "AI-made maps",
            Self::Modded => "Maps needing mods",
        }
    }

    /// Current setting of this field, as shown in the filter panel.
    pub fn value(self, f: &Filters) -> String {
        let on_off = |b: bool| if b { "On" } else { "Off" }.to_string();
        let show_hide = |b: bool| if b { "Show" } else { "Hide" }.to_string();
        match self {
            Self::Difficulty => f.difficulty.map_or("Any", Difficulty::label).to_string(),
            Self::Nps => NPS_BANDS[f.nps.min(NPS_BANDS.len() - 1)].0.to_string(),
            Self::Bpm => BPM_BANDS[f.bpm.min(BPM_BANDS.len() - 1)].0.to_string(),
            Self::Length => LENGTH_BANDS[f.length.min(LENGTH_BANDS.len() - 1)].0.to_string(),
            Self::Tag => f.tag.and_then(|t| TAGS.get(t)).map_or("Any", |t| t).to_string(),
            Self::Ranked => on_off(f.ranked),
            Self::Curated => on_off(f.curated),
            Self::Verified => on_off(f.verified),
            Self::Ai => show_hide(f.ai),
            Self::Modded => show_hide(f.modded),
        }
    }

    /// Step this field's setting by `dir`, wrapping (toggles just flip).
    pub fn adjust(self, f: &mut Filters, dir: i32) {
        let cycle = |i: usize, n: usize| (i as i32 + dir).rem_euclid(n as i32) as usize;
        match self {
            Self::Difficulty => {
                // Any, Easy … Expert+
                const LEVELS: [Option<Difficulty>; 6] = [
                    None,
                    Some(Difficulty::Easy),
                    Some(Difficulty::Normal),
                    Some(Difficulty::Hard),
                    Some(Difficulty::Expert),
                    Some(Difficulty::ExpertPlus),
                ];
                let i = LEVELS.iter().position(|&d| d == f.difficulty).unwrap_or(0);
                f.difficulty = LEVELS[cycle(i, LEVELS.len())];
            }
            Self::Nps => f.nps = cycle(f.nps, NPS_BANDS.len()),
            Self::Bpm => f.bpm = cycle(f.bpm, BPM_BANDS.len()),
            Self::Length => f.length = cycle(f.length, LENGTH_BANDS.len()),
            Self::Tag => {
                // None, 0 … n-1
                let i = f.tag.map_or(0, |t| t + 1);
                let next = cycle(i, TAGS.len() + 1);
                f.tag = next.checked_sub(1);
            }
            Self::Ranked => f.ranked = !f.ranked,
            Self::Curated => f.curated = !f.curated,
            Self::Verified => f.verified = !f.verified,
            Self::Ai => f.ai = !f.ai,
            Self::Modded => f.modded = !f.modded,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchQuery {
    pub text: String,
    pub order: Order,
    pub filters: Filters,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self { text: String::new(), order: Order::Rating, filters: Filters::default() }
    }
}

impl SearchQuery {
    /// The search URL for API page `page` (0-based).
    pub fn url(&self, page: u32) -> String {
        let f = &self.filters;
        let mut params: Vec<(&str, String)> = Vec::new();
        let text = self.text.trim();
        if !text.is_empty() {
            params.push(("q", text.to_string()));
        }
        params.push(("order", self.order.label().to_string()));
        if self.order == Order::Curated || f.curated {
            params.push(("curated", "true".into()));
        }
        let mut band = |bands: &[Band], i: usize, min: &'static str, max: &'static str, int: bool| {
            let (_, lo, hi) = bands[i.min(bands.len() - 1)];
            let fmt = |v: f64| if int { format!("{}", v as i64) } else { format!("{v}") };
            if let Some(v) = lo {
                params.push((min, fmt(v)));
            }
            if let Some(v) = hi {
                params.push((max, fmt(v)));
            }
        };
        band(&NPS_BANDS, f.nps, "minNps", "maxNps", false);
        band(&BPM_BANDS, f.bpm, "minBpm", "maxBpm", false);
        band(&LENGTH_BANDS, f.length, "minDuration", "maxDuration", true);
        if let Some(tag) = f.tag.and_then(|t| TAGS.get(t)) {
            params.push(("tags", tag.to_string()));
        }
        if f.ranked {
            params.push(("leaderboard", "Ranked".into()));
        }
        if f.verified {
            params.push(("verified", "true".into()));
        }
        // The API's automapper flag: left out = no AI maps, true = both.
        if f.ai {
            params.push(("automapper", "true".into()));
        }
        if !f.modded {
            params.push(("noodle", "false".into()));
            params.push(("me", "false".into()));
        }
        let query: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", percent_encode(v))).collect();
        format!("{API}/search/text/{page}?{}", query.join("&"))
    }
}

/// `application/x-www-form-urlencoded`-safe: everything but `A–Z a–z 0–9 - _ . ~` as `%XX`.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteDiff {
    pub characteristic: String,
    pub difficulty: Difficulty,
    pub njs: f64,
    pub nps: f64,
    pub notes: u32,
    pub bombs: u32,
    pub walls: u32,
    /// Needs Noodle or Mapping Extensions.
    pub needs_mods: bool,
}

impl RemoteDiff {
    /// Known characteristic and no mod requirements.
    pub fn is_playable(&self) -> bool {
        is_playable_characteristic(&self.characteristic) && !self.needs_mods
    }
}

/// One map from a search (its latest published version).
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteMap {
    /// The BeatSaver key, e.g. `"1a0b6"`.
    pub id: String,
    pub name: String,
    pub song_name: String,
    pub song_sub_name: String,
    pub song_author: String,
    pub mapper: String,
    pub bpm: f64,
    /// Seconds.
    pub duration: u32,
    pub upvotes: u32,
    pub downvotes: u32,
    /// BeatSaver's rating, 0–1.
    pub rating: f64,
    /// `YYYY-MM-DD`.
    pub uploaded: String,
    pub curated: bool,
    pub ranked: bool,
    pub ai: bool,
    pub tags: Vec<String>,
    /// Level hash of the version: matches [`MapPackage::level_hash`](crate::maps::package::MapPackage::level_hash).
    pub hash: String,
    pub download_url: String,
    pub cover_url: String,
    pub preview_url: String,
    pub diffs: Vec<RemoteDiff>,
}

impl RemoteMap {
    /// Song name (or map name if empty) plus sub-name.
    pub fn title(&self) -> String {
        let name = if self.song_name.trim().is_empty() { &self.name } else { &self.song_name };
        if self.song_sub_name.trim().is_empty() {
            name.clone()
        } else {
            format!("{name} {}", self.song_sub_name)
        }
    }

    /// Difficulties we can play.
    pub fn playable_diffs(&self) -> impl Iterator<Item = &RemoteDiff> {
        self.diffs.iter().filter(|d| d.is_playable())
    }

    /// Passes the filters the API can't apply.
    pub fn passes(&self, f: &Filters) -> bool {
        let mut candidates = self.diffs.iter().filter(|d| is_playable_characteristic(&d.characteristic));
        let usable = |d: &RemoteDiff| (f.modded || !d.needs_mods) && f.difficulty.is_none_or(|x| d.difficulty == x);
        candidates.any(|d| usable(d))
    }

    /// "Easy · Hard · Expert+" for Standard, plus the other characteristics' names.
    pub fn difficulty_summary(&self) -> String {
        let mut chars: Vec<(&str, Vec<&RemoteDiff>)> = Vec::new();
        for d in &self.diffs {
            match chars.iter_mut().find(|(c, _)| *c == d.characteristic) {
                Some((_, v)) => v.push(d),
                None => chars.push((&d.characteristic, vec![d])),
            }
        }
        chars
            .iter()
            .map(|(c, ds)| {
                let names: Vec<String> = ds
                    .iter()
                    .map(|d| if d.needs_mods { format!("{} (mods)", d.difficulty.label()) } else { d.difficulty.label().to_string() })
                    .collect();
                let tag = if is_playable_characteristic(c) { String::new() } else { " (can't play)".to_string() };
                format!("{c}{tag}: {}", names.join(" · "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One map from a search result (latest version); `None` if it has no versions.
    fn from_json(v: &Value) -> Option<Self> {
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let b = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let versions = v.get("versions")?.as_array()?;
        let version = versions
            .iter()
            .find(|x| x.get("state").and_then(Value::as_str) == Some("Published"))
            .or_else(|| versions.first())?;
        let hash = s(version, "hash").to_lowercase();
        let download_url = s(version, "downloadURL");
        if hash.is_empty() || !download_url.starts_with("https://") {
            return None;
        }
        let meta = v.get("metadata").cloned().unwrap_or(Value::Null);
        let stats = v.get("stats").cloned().unwrap_or(Value::Null);
        let diffs = version
            .get("diffs")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|d| {
                        Some(RemoteDiff {
                            characteristic: s(d, "characteristic"),
                            difficulty: Difficulty::parse(&s(d, "difficulty"))?,
                            njs: n(d, "njs"),
                            nps: n(d, "nps"),
                            notes: n(d, "notes") as u32,
                            bombs: n(d, "bombs") as u32,
                            walls: n(d, "obstacles") as u32,
                            needs_mods: b(d, "ne") || b(d, "me"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let https = |u: String| if u.starts_with("https://") { u } else { String::new() };
        Some(Self {
            id: s(v, "id"),
            name: s(v, "name"),
            song_name: s(&meta, "songName"),
            song_sub_name: s(&meta, "songSubName"),
            song_author: s(&meta, "songAuthorName"),
            mapper: s(&meta, "levelAuthorName"),
            bpm: n(&meta, "bpm"),
            duration: n(&meta, "duration").max(0.0) as u32,
            upvotes: n(&stats, "upvotes") as u32,
            downvotes: n(&stats, "downvotes") as u32,
            rating: n(&stats, "score"),
            uploaded: s(v, "uploaded").chars().take(10).collect(),
            curated: v.get("curatedAt").is_some_and(|c| !c.is_null()),
            ranked: b(v, "ranked") || b(v, "blRanked"),
            ai: b(v, "automapper"),
            tags: v
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            hash,
            download_url,
            cover_url: https(s(version, "coverURL")),
            preview_url: https(s(version, "previewURL")),
            diffs,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchPage {
    pub maps: Vec<RemoteMap>,
    pub pages: u32,
    pub total: u64,
}

/// Parse a `/search` response page.
pub fn parse_search(bytes: &[u8]) -> Result<SearchPage, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("BeatSaver sent something odd ({e})"))?;
    let docs = v.get("docs").and_then(Value::as_array).ok_or("BeatSaver sent no results list")?;
    let info = v.get("info");
    let num = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_u64).unwrap_or(0);
    Ok(SearchPage { maps: docs.iter().filter_map(RemoteMap::from_json).collect(), pages: num("pages") as u32, total: num("total") })
}

/// A message for a failed request to `server` (the name the player sees): `result` is Godot's
/// `HTTPRequest.Result`, `code` the HTTP status.
pub fn describe_failure(server: &str, result: i64, code: i64) -> String {
    match (result, code) {
        (0, 429) => format!("{server} is busy (too many requests). Try again in a minute."),
        (0, 404) => format!("Not found on {server}."),
        (0, c) if c >= 500 => format!("{server} is having trouble (HTTP {c}). Try again later."),
        (0, c) => format!("{server} answered HTTP {c}."),
        // CANT_CONNECT, CANT_RESOLVE, CONNECTION_ERROR, TLS_HANDSHAKE_ERROR, NO_RESPONSE
        (2..=6, _) => format!("Can't reach {server}. Is the headset online?"),
        (7, _) => "The download is too big.".into(),
        (10 | 11, _) => "Can't save the download. Is the storage full?".into(),
        (12, _) => "Too many redirects.".into(),
        (13, _) => "The request timed out.".into(),
        (r, _) => format!("Download failed (error {r})."),
    }
}

/// `"1a0b6 (Song - Mapper).zip"`, the usual BeatSaver file name, made safe for every filesystem.
pub fn zip_file_name(map: &RemoteMap) -> String {
    let raw = format!("{} ({} - {})", map.id, map.title(), map.mapper);
    let mut name: String = raw
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .take(100)
        .collect();
    name = name.trim_end_matches(['.', ' ']).to_string();
    format!("{name}.zip")
}

/// `m:ss`
pub fn minutes(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The search results the browser pages through: every API page fetched so far, filtered.
#[derive(Debug, Clone)]
pub struct Browse {
    pub query: SearchQuery,
    maps: Vec<RemoteMap>,
    next_page: u32,
    pages: Option<u32>,
    pub total: u64,
    generation: u64,
    in_flight: bool,
    pub error: Option<String>,
    auto_fetches: u32,
}

impl Browse {
    /// Fresh browse state for `query`; nothing fetched yet.
    pub fn new(query: SearchQuery) -> Self {
        Self {
            query,
            maps: Vec::new(),
            next_page: 0,
            pages: None,
            total: 0,
            generation: 1,
            in_flight: false,
            error: None,
            auto_fetches: 0,
        }
    }

    /// Start over with a new search (responses to the old one are ignored).
    pub fn restart(&mut self, query: SearchQuery) {
        let generation = self.generation + 1;
        *self = Self::new(query);
        self.generation = generation;
    }

    /// Fetched maps that pass the client-side filters.
    pub fn visible(&self) -> Vec<&RemoteMap> {
        self.maps.iter().filter(|m| m.passes(&self.query.filters)).collect()
    }

    /// A request is in flight.
    pub fn loading(&self) -> bool {
        self.in_flight
    }

    /// Every API page has been fetched.
    pub fn exhausted(&self) -> bool {
        self.pages.is_some_and(|p| self.next_page >= p)
    }

    /// The player moved to another page: allow a few more fetches to fill it.
    pub fn user_moved(&mut self) {
        self.auto_fetches = 0;
    }

    /// The next request needed to fill view page `page` (`rows` maps each): (generation, url).
    pub fn wanted(&mut self, page: usize, rows: usize) -> Option<(u64, String)> {
        if self.in_flight || self.exhausted() || self.error.is_some() || self.auto_fetches >= MAX_AUTO_FETCH {
            return None;
        }
        if self.visible().len() >= (page + 1) * rows {
            return None;
        }
        self.in_flight = true;
        self.auto_fetches += 1;
        Some((self.generation, self.query.url(self.next_page)))
    }

    /// A response arrived. Returns `false` if it was for an older search.
    pub fn receive(&mut self, generation: u64, result: Result<SearchPage, String>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.in_flight = false;
        match result {
            Ok(page) => {
                self.next_page += 1;
                self.pages = Some(page.pages);
                self.total = page.total;
                for m in page.maps {
                    if !self.maps.iter().any(|x| x.id == m.id) {
                        self.maps.push(m);
                    }
                }
            }
            Err(e) => self.error = Some(e),
        }
        true
    }

    /// Pages of `rows` maps known so far, and whether more may follow.
    pub fn view_pages(&self, rows: usize) -> (usize, bool) {
        (self.visible().len().div_ceil(rows).max(1), !self.exhausted())
    }

    /// Clear the error so the next [`wanted`](Self::wanted) retries.
    pub fn retry(&mut self) {
        self.error = None;
        self.auto_fetches = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../../fixtures/beatsaver/search.json");

    #[test]
    fn parses_a_search_page() {
        let page = parse_search(FIXTURE).unwrap();
        assert_eq!((page.pages, page.total), (9, 178));
        // The map without a version is skipped.
        assert_eq!(page.maps.len(), 2);
        let m = &page.maps[0];
        assert_eq!(m.id, "747");
        assert_eq!(m.title(), "Technologic");
        assert_eq!((m.song_author.as_str(), m.mapper.as_str()), ("Daft Punk", "Awfulnaut"));
        assert_eq!((m.bpm, m.duration), (127.45, 169));
        assert_eq!(m.uploaded, "2018-06-30");
        assert!(m.curated && !m.ranked && !m.ai);
        assert_eq!(m.tags, ["pop", "electronic", "rock"]);
        assert_eq!(m.hash, "831247d7d02e948e5d03622748bb130b5057023d");
        assert!(m.download_url.ends_with(".zip") && m.cover_url.ends_with(".jpg") && m.preview_url.ends_with(".mp3"));
        assert_eq!(m.diffs.len(), 3);
        assert_eq!(m.diffs[2].difficulty, Difficulty::Expert);
        assert!((m.rating - 0.9754).abs() < 1e-9);
        assert_eq!(m.difficulty_summary(), "Standard: Normal · Hard · Expert");

        let modded = &page.maps[1];
        assert!(modded.diffs[0].needs_mods);
        assert_eq!(modded.playable_diffs().count(), 1);
        assert_eq!(modded.difficulty_summary(), "Standard: Hard (mods) · Expert+");

        assert!(parse_search(b"{}").is_err());
        assert!(parse_search(b"<html>").is_err());
    }

    #[test]
    fn client_side_filters() {
        let page = parse_search(FIXTURE).unwrap();
        let modded = &page.maps[1];
        let mut f = Filters::default();
        assert!(modded.passes(&f));
        f.difficulty = Some(Difficulty::Hard);
        // Its only Hard needs mods.
        assert!(!modded.passes(&f));
        f.modded = true;
        assert!(modded.passes(&f));
        f.difficulty = Some(Difficulty::Easy);
        assert!(!page.maps[0].passes(&f));
    }

    #[test]
    fn builds_search_urls() {
        let mut q = SearchQuery::default();
        assert_eq!(q.url(0), "https://api.beatsaver.com/search/text/0?order=Rating&noodle=false&me=false");
        q.text = " daft punk & co ".into();
        q.order = Order::Curated;
        q.filters.nps = 2;
        q.filters.length = 4;
        q.filters.tag = Some(0);
        q.filters.ranked = true;
        q.filters.ai = true;
        q.filters.modded = true;
        q.filters.difficulty = Some(Difficulty::Hard); // not sent
        assert_eq!(
            q.url(3),
            "https://api.beatsaver.com/search/text/3?q=daft%20punk%20%26%20co&order=Curated&curated=true\
             &minNps=3&maxNps=5&minDuration=360&tags=pop&leaderboard=Ranked&automapper=true"
        );
        assert_eq!(percent_encode("ö/?"), "%C3%B6%2F%3F");
    }

    #[test]
    fn filter_fields_cycle() {
        let mut f = Filters::default();
        assert_eq!(f.active(), 0);
        FilterField::Difficulty.adjust(&mut f, -1);
        assert_eq!(f.difficulty, Some(Difficulty::ExpertPlus));
        FilterField::Tag.adjust(&mut f, 1);
        assert_eq!(FilterField::Tag.value(&f), "pop");
        FilterField::Tag.adjust(&mut f, -1);
        assert_eq!(f.tag, None);
        FilterField::Tag.adjust(&mut f, -1);
        assert_eq!(f.tag, Some(TAGS.len() - 1));
        FilterField::Nps.adjust(&mut f, -1);
        assert_eq!(FilterField::Nps.value(&f), "9 and up");
        FilterField::Ai.adjust(&mut f, 1);
        assert_eq!(FilterField::Ai.value(&f), "Show");
        assert_eq!(f.active(), 4);
    }

    #[test]
    fn file_names_are_safe() {
        let mut m = parse_search(FIXTURE).unwrap().maps.remove(0);
        assert_eq!(zip_file_name(&m), "747 (Technologic - Awfulnaut).zip");
        m.song_name = "AC/DC: <Back>?\u{7} ".into();
        m.mapper = "x...".into();
        assert_eq!(zip_file_name(&m), "747 (AC_DC_ _Back___  - x...).zip");
        m.song_name = "é".repeat(300);
        assert!(zip_file_name(&m).chars().count() <= 104);
        assert_eq!(minutes(169), "2:49");
    }

    #[test]
    fn browse_fetches_until_a_filtered_page_is_full() {
        let page = parse_search(FIXTURE).unwrap();
        let mut q = SearchQuery::default();
        q.filters.difficulty = Some(Difficulty::ExpertPlus); // only the second map has it
        let mut b = Browse::new(q.clone());
        let (generation, url) = b.wanted(0, 2).unwrap();
        assert!(url.contains("/search/text/0?"));
        assert!(b.wanted(0, 2).is_none(), "one request at a time");
        assert!(b.receive(generation, Ok(page.clone())));
        assert_eq!(b.visible().len(), 1);
        // Not full yet: fetch page 1. The same maps again are not duplicated.
        let (g, url) = b.wanted(0, 2).unwrap();
        assert!(url.contains("/search/text/1?"));
        b.receive(g, Ok(page.clone()));
        assert_eq!(b.visible().len(), 1);
        // Stops on its own after a few pages, until the player moves.
        for _ in 0..3 {
            let (g, _) = b.wanted(0, 2).unwrap();
            b.receive(g, Ok(page.clone()));
        }
        assert!(b.wanted(0, 2).is_none());
        b.user_moved();
        assert!(b.wanted(0, 2).is_some());

        // A new search ignores answers to the old one.
        b.restart(SearchQuery::default());
        assert!(!b.receive(generation, Ok(page.clone())));
        let (g, _) = b.wanted(0, 6).unwrap();
        b.receive(g, Err("offline".into()));
        assert!(b.wanted(0, 6).is_none());
        b.retry();
        let (g, _) = b.wanted(0, 6).unwrap();
        b.receive(g, Ok(SearchPage { maps: page.maps.clone(), pages: 1, total: 2 }));
        assert!(b.exhausted());
        assert_eq!(b.view_pages(6), (1, false));
        assert!(b.wanted(1, 6).is_none());
    }

    #[test]
    fn failures_read_well() {
        assert!(describe_failure("BeatSaver", 0, 429).contains("busy"));
        assert!(describe_failure("BeatSaver", 3, 0).contains("reach"));
        assert!(describe_failure("BeatSaver", 0, 503).contains("503"));
    }
}
