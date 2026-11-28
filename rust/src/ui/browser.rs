//! The online song browser (M7): search BeatSaver, sort and filter, see covers and details,
//! hear the preview, and download maps into `user://maps/`, where they join the library.
//!
//! Requests go out on three [`HttpLane`]s: one for searches, a few for covers and previews, one
//! for downloads (one at a time, streamed to a file). Downloads go to `user://maps/.downloads/`
//! first and are moved into `user://maps/` when complete, then indexed like any other map; one
//! that isn't a readable map is deleted again.
//!
//! The menu ([`MenuSystem`](super::menu::MenuSystem)) owns this, routes its button actions here
//! and calls [`Browser::update`] every frame, so downloads carry on behind the other screens.

use std::collections::{HashMap, HashSet, VecDeque};

use godot::classes::control::SizeFlags;
use godot::classes::texture_rect::{ExpandMode, StretchMode};
use godot::classes::{AudioStreamMp3, AudioStreamPlayer, Button, Control, DirAccess, ImageTexture, Label, Node, TextureRect, VBoxContainer};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

use super::menu::{Action, Screen};
use super::widgets::{self as w, add, ACCENT, DIM, TEXT};
use crate::game_session::GameSession;
use crate::map_library::{self, USER_MAPS};
use crate::net::beatsaver::{minutes, parse_search, zip_file_name, Browse, FilterField, Filters, RemoteMap, SearchQuery};
use crate::net::http::HttpLane;
use crate::score_hud::group_thousands;
use crate::song_player::image_texture;

pub const ROWS: usize = 6;
const ROW_H: f32 = 70.0;
const THUMB_PX: i32 = 160;
/// Covers kept in memory (a few pages' worth).
const COVER_CACHE: usize = 72;
const DOWNLOAD_DIR: &str = "user://maps/.downloads";
const MB: i32 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum BrowserAction {
    Row(usize),
    Page(i32),
    Sort(i32),
    Filter(FilterField, i32),
    ResetFilters,
    Preview,
    /// Download the selected map, or play it if it's already here.
    Get,
    Retry,
}

#[derive(Debug, Clone, PartialEq)]
enum Media {
    Cover(String),
    Preview(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Download {
    Running,
    /// Moved into the library at this path, being indexed.
    Installing(String),
    Failed(String),
}

struct Ui {
    rows: Vec<(Gd<TextureRect>, w::CardRow)>,
    page_label: Gd<Label>,
    status: Gd<Label>,
    retry: Gd<Button>,
    search: Gd<Button>,
    sort: Gd<Label>,
    filters: Gd<Button>,
    cover: Gd<TextureRect>,
    details: Gd<Label>,
    diffs: Gd<Label>,
    state: Gd<Label>,
    preview: Gd<Button>,
    get: Gd<Button>,
    filter_values: Vec<(FilterField, Gd<Label>)>,
}

pub(super) struct Browser {
    browse: Browse,
    /// What the filters screen edits; applied when it closes.
    draft: Filters,
    page: usize,
    /// BeatSaver id of the selected map.
    selected: Option<String>,
    api: HttpLane<u64>,
    media: HttpLane<Media>,
    dl: HttpLane<String>,
    covers: HashMap<String, Gd<ImageTexture>>,
    cover_order: VecDeque<String>,
    no_cover: HashSet<String>,
    /// By level hash.
    downloads: HashMap<String, (RemoteMap, Download)>,
    player: Gd<AudioStreamPlayer>,
    /// Hash of the map whose preview is loading or playing.
    previewing: Option<String>,
    started: bool,
    dirty: bool,
    progress_timer: f64,
    ui: Option<Ui>,
}

impl Browser {
    /// Build the browser: preview player, cleanup of stale partial downloads, empty state.
    pub(super) fn new(parent: &mut Gd<Node>) -> Self {
        let mut player = AudioStreamPlayer::new_alloc();
        player.set_name("BrowserPreview");
        player.set_bus(crate::audio::MUSIC_BUS);
        parent.add_child(&player);
        // Leftovers of downloads cut short last time.
        if DirAccess::dir_exists_absolute(DOWNLOAD_DIR) {
            for f in DirAccess::get_files_at(DOWNLOAD_DIR).as_slice() {
                DirAccess::remove_absolute(&format!("{DOWNLOAD_DIR}/{f}"));
            }
        }
        Self {
            browse: Browse::new(SearchQuery::default()),
            draft: Filters::default(),
            page: 0,
            selected: None,
            api: HttpLane::new(parent, "BeatSaverApi", 1, 20.0, 8 * MB),
            media: HttpLane::new(parent, "BeatSaverMedia", 3, 20.0, 8 * MB),
            dl: HttpLane::new(parent, "BeatSaverDownload", 1, 0.0, 400 * MB),
            covers: HashMap::new(),
            cover_order: VecDeque::new(),
            no_cover: HashSet::new(),
            downloads: HashMap::new(),
            player,
            previewing: None,
            started: false,
            dirty: true,
            progress_timer: 0.0,
            ui: None,
        }
    }

    /// Current search text.
    pub(super) fn search_text(&self) -> &str {
        &self.browse.query.text
    }

    /// New search text from the keyboard.
    pub(super) fn set_search_text(&mut self, text: &str) {
        if text.trim() != self.browse.query.text.trim() {
            let mut q = self.browse.query.clone();
            q.text = text.trim().to_string();
            self.restart(q);
        }
    }

    /// The filters screen is opening: edit a copy.
    pub(super) fn begin_filters(&mut self) {
        self.draft = self.browse.query.filters.clone();
        self.dirty = true;
    }

    /// The filters screen closed: search again if they changed.
    pub(super) fn apply_filters(&mut self) {
        if self.draft != self.browse.query.filters {
            let mut q = self.browse.query.clone();
            q.filters = self.draft.clone();
            self.restart(q);
        }
    }

    /// Start a fresh search: drop queued requests, reset page and selection.
    fn restart(&mut self, query: SearchQuery) {
        self.browse.restart(query);
        self.api.retain_queued(|_| false);
        self.page = 0;
        self.selected = None;
        self.stop_preview();
        self.dirty = true;
    }

    /// Stop the audio preview, if one is playing.
    pub(super) fn stop_preview(&mut self) {
        if let Some(h) = self.previewing.take() {
            self.media.cancel(&Media::Preview(h));
            self.player.stop();
            self.dirty = true;
        }
    }

    /// The selected map, if it is still in the visible results.
    fn selected_map(&self) -> Option<&RemoteMap> {
        let id = self.selected.as_ref()?;
        self.browse.visible().into_iter().find(|m| &m.id == id)
    }

    /// Library index of `map` if it is already downloaded.
    fn in_library(map: &RemoteMap, session: &GameSession) -> Option<usize> {
        let lib = session.library().library();
        let prefix = format!("{} (", map.id);
        lib.find_hash(&map.hash).or_else(|| {
            lib.entries.iter().position(|e| e.path.starts_with(USER_MAPS) && map_library::display_name(&e.path).starts_with(&prefix))
        })
    }

    /// Returns a library index to play, when the player picked a downloaded map.
    pub(super) fn handle(&mut self, a: BrowserAction, session: &mut Gd<GameSession>) -> Option<usize> {
        self.dirty = true;
        match a {
            BrowserAction::Row(r) => {
                let id = self.browse.visible().get(self.page * ROWS + r).map(|m| m.id.clone());
                if id.is_some() && id != self.selected {
                    self.stop_preview();
                    self.selected = id;
                }
            }
            BrowserAction::Page(dir) => {
                let shown = self.browse.visible().len();
                let last = if self.browse.exhausted() { shown.div_ceil(ROWS).max(1) - 1 } else { shown / ROWS };
                self.page = (self.page as i64 + dir as i64).clamp(0, last as i64) as usize;
                self.browse.user_moved();
            }
            BrowserAction::Sort(dir) => {
                let mut q = self.browse.query.clone();
                q.order = q.order.step(dir);
                self.restart(q);
            }
            BrowserAction::Filter(f, dir) => f.adjust(&mut self.draft, dir),
            BrowserAction::ResetFilters => self.draft = Filters::default(),
            BrowserAction::Retry => self.browse.retry(),
            BrowserAction::Preview => {
                let Some(map) = self.selected_map().cloned() else { return None };
                if self.previewing.as_deref() == Some(map.hash.as_str()) {
                    self.stop_preview();
                } else if !map.preview_url.is_empty() {
                    self.stop_preview();
                    if let Some(mut song) = session.bind().song() {
                        song.bind_mut().stop_preview();
                    }
                    self.media.get(Media::Preview(map.hash.clone()), &map.preview_url);
                    self.previewing = Some(map.hash);
                }
            }
            BrowserAction::Get => {
                let map = self.selected_map()?.clone();
                if let Some(i) = Self::in_library(&map, &session.bind()) {
                    self.stop_preview();
                    return Some(i);
                }
                let busy = matches!(self.downloads.get(&map.hash), Some((_, Download::Running | Download::Installing(_))));
                if !busy {
                    DirAccess::make_dir_recursive_absolute(DOWNLOAD_DIR);
                    let part = format!("{DOWNLOAD_DIR}/{}.part", map.hash);
                    godot_print!("[Browser] downloading {} ({})", map.id, map.title());
                    self.dl.download(map.hash.clone(), &map.download_url, &part);
                    self.downloads.insert(map.hash.clone(), (map, Download::Running));
                }
            }
        }
        None
    }

    /// Every frame: network, downloads, and (when `visible`) keeping the page filled and drawn.
    pub(super) fn update(&mut self, delta: f64, session: &mut Gd<GameSession>, visible: bool) {
        if visible && !self.started {
            self.started = true;
            self.dirty = true;
        }
        if !self.started {
            return;
        }
        for r in self.api.poll() {
            let result = r.result.and_then(|body| parse_search(&body));
            if let Err(e) = &result {
                godot_warn!("[Browser] search failed: {e}");
            }
            self.dirty |= self.browse.receive(r.tag, result);
        }
        if visible {
            if let Some((generation, url)) = self.browse.wanted(self.page, ROWS) {
                self.api.get(generation, &url);
                self.dirty = true;
            }
        }
        self.poll_media();
        if visible {
            self.want_covers();
        }
        self.poll_downloads(session);

        if self.previewing.is_some() && !self.player.is_playing() && !self.media.is_pending(&Media::Preview(self.previewing.clone().unwrap())) {
            // The clip ran out.
            self.previewing = None;
            self.dirty = true;
        }
        self.progress_timer -= delta;
        if self.progress_timer <= 0.0 && self.downloads.values().any(|(_, d)| *d == Download::Running) {
            self.progress_timer = 0.2;
            self.dirty = true;
        }
        if visible && self.dirty {
            self.dirty = false;
            self.refresh(&session.bind());
        }
    }

    /// Collect finished cover and preview fetches.
    fn poll_media(&mut self) {
        for r in self.media.poll() {
            match r.tag {
                Media::Cover(hash) => {
                    match r.result.ok().and_then(|b| image_texture(&b, THUMB_PX)) {
                        Some(tex) => {
                            self.covers.insert(hash.clone(), tex);
                            self.cover_order.push_back(hash);
                            while self.cover_order.len() > COVER_CACHE {
                                if let Some(old) = self.cover_order.pop_front() {
                                    self.covers.remove(&old);
                                }
                            }
                        }
                        None => {
                            self.no_cover.insert(hash);
                        }
                    }
                    self.dirty = true;
                }
                Media::Preview(hash) => {
                    if self.previewing.as_deref() != Some(hash.as_str()) {
                        continue;
                    }
                    match r.result.ok().and_then(|b| AudioStreamMp3::load_from_buffer(&PackedByteArray::from(b.as_slice()))) {
                        Some(stream) => {
                            self.player.set_stream(&stream);
                            self.player.play();
                        }
                        None => self.previewing = None,
                    }
                    self.dirty = true;
                }
            }
        }
    }

    /// Covers for the rows on this page (and the selected map), newest wishes first.
    fn want_covers(&mut self) {
        let visible = self.browse.visible();
        let mut wanted: Vec<(String, String)> = visible
            .iter()
            .skip(self.page * ROWS)
            .take(ROWS)
            .chain(self.selected.as_ref().and_then(|id| visible.iter().find(|m| &m.id == id)))
            .filter(|m| !m.cover_url.is_empty())
            .map(|m| (m.hash.clone(), m.cover_url.clone()))
            .collect();
        wanted.dedup();
        let keep: HashSet<String> = wanted.iter().map(|(h, _)| h.clone()).collect();
        self.media.retain_queued(|m| match m {
            Media::Cover(h) => keep.contains(h),
            Media::Preview(_) => true,
        });
        for (hash, url) in wanted {
            let tag = Media::Cover(hash.clone());
            if !self.covers.contains_key(&hash) && !self.no_cover.contains(&hash) && !self.media.is_pending(&tag) {
                self.media.get(tag, &url);
            }
        }
    }

    /// Collect finished downloads: move them into the user maps folder, add them to the library, track install.
    fn poll_downloads(&mut self, session: &mut Gd<GameSession>) {
        for r in self.dl.poll() {
            let Some((map, state)) = self.downloads.get_mut(&r.tag) else { continue };
            let part = format!("{DOWNLOAD_DIR}/{}.part", map.hash);
            match r.result {
                Ok(_) => {
                    let path = format!("{USER_MAPS}/{}", zip_file_name(map));
                    if godot::classes::FileAccess::file_exists(&path) {
                        DirAccess::remove_absolute(&path);
                    }
                    match DirAccess::rename_absolute(&part, &path) {
                        godot::global::Error::OK => {
                            godot_print!("[Browser] downloaded {}", path);
                            session.bind_mut().add_map(&path);
                            *state = Download::Installing(path);
                        }
                        e => *state = Download::Failed(format!("Can't save the map ({e:?}).")),
                    }
                }
                Err(e) => {
                    DirAccess::remove_absolute(&part);
                    *state = Download::Failed(e);
                }
            }
            self.dirty = true;
        }
        // Installed once indexed; a file that isn't a map goes away again.
        let mut s = session.bind_mut();
        for (_, state) in self.downloads.values_mut() {
            let Download::Installing(path) = state else { continue };
            let entry = s.library().library().find_path(path).map(|i| s.library().entries()[i].clone());
            match entry.and_then(|e| e.meta) {
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    godot_warn!("[Browser] {path} isn't a playable map: {e}");
                    DirAccess::remove_absolute(path.as_str());
                    s.library_mut().remove(path);
                    *state = Download::Failed(format!("Not a map we can read: {e}"));
                    self.dirty = true;
                }
                None => continue,
            }
        }
        let before = self.downloads.len();
        let lib = s.library().library();
        self.downloads.retain(|_, (_, d)| match d {
            Download::Installing(p) => !lib.find_path(p).is_some_and(|i| lib.entries[i].ok().is_some()),
            _ => true,
        });
        self.dirty |= self.downloads.len() != before;
    }

    // ---- building ----

    /// Build the browser screen into `v` and the filters screen into `filters`.
    pub(super) fn build(&mut self, v: &mut Gd<VBoxContainer>, filters: &mut Gd<VBoxContainer>, on: &dyn Fn(&Gd<Button>, Action)) {
        let b = |a: BrowserAction| Action::Browser(a);
        // Header: title, search, sort, filters.
        let mut head = w::hbox();
        add(&mut head, &w::title("BeatSaver", 44, ACCENT));
        let mut search = w::expand_h(w::button(""));
        search.set_text_alignment(HorizontalAlignment::LEFT);
        search.set_clip_text(true);
        on(&search, Action::OpenKeyboard(super::menu::KeyboardTarget::Online));
        add(&mut head, &search);
        let sort = w::stepper("Sort", 70.0, 170.0);
        on(&sort.less, b(BrowserAction::Sort(-1)));
        on(&sort.more, b(BrowserAction::Sort(1)));
        add(&mut head, &sort.row);
        let mut filter_button = w::button("Filters");
        filter_button.set_custom_minimum_size(Vector2::new(190.0, w::ROW_H));
        on(&filter_button, Action::Open(Screen::Filters));
        add(&mut head, &filter_button);
        add(v, &head);

        // Body: results on the left, the selected map on the right.
        let mut body = w::hbox();
        body.set_v_size_flags(SizeFlags::EXPAND_FILL);
        let mut list = w::vbox();
        list.set_custom_minimum_size(Vector2::new(620.0, 0.0));
        let mut rows = Vec::new();
        for r in 0..ROWS {
            let mut line = w::hbox();
            let thumb = thumb(ROW_H);
            add(&mut line, &thumb);
            let row = w::card_row(22, 26.0);
            let mut button = w::expand_h(row.button.clone());
            button.set_custom_minimum_size(Vector2::new(0.0, ROW_H));
            on(&button, b(BrowserAction::Row(r)));
            add(&mut line, &button);
            add(&mut list, &line);
            rows.push((thumb, row));
        }
        add(&mut list, &w::spacer());
        let mut pager = w::hbox();
        let prev = w::button("‹  Previous");
        on(&prev, b(BrowserAction::Page(-1)));
        add(&mut pager, &prev);
        let page_label = w::expand_h(w::centered(w::label("", 24, DIM)));
        add(&mut pager, &page_label);
        let next = w::button("Next  ›");
        on(&next, b(BrowserAction::Page(1)));
        add(&mut pager, &next);
        add(&mut list, &pager);
        add(&mut body, &list);

        let mut detail = w::expand_h(w::vbox());
        let mut top = w::hbox();
        let cover = thumb(180.0);
        add(&mut top, &cover);
        let details = w::wrapped("", 24, TEXT);
        add(&mut top, &details);
        add(&mut detail, &top);
        let diffs = w::wrapped("", 22, DIM);
        add(&mut detail, &diffs);
        let state = w::wrapped("", 26, ACCENT);
        add(&mut detail, &state);
        add(&mut detail, &w::spacer());
        let mut actions = w::hbox();
        let mut preview = w::button("▶  Preview");
        preview.set_custom_minimum_size(Vector2::new(220.0, w::ROW_H));
        on(&preview, b(BrowserAction::Preview));
        add(&mut actions, &preview);
        let mut get = w::expand_h(w::button("Download"));
        get.add_theme_font_size_override("font_size", 36);
        on(&get, b(BrowserAction::Get));
        add(&mut actions, &get);
        add(&mut detail, &actions);
        add(&mut body, &detail);
        add(v, &body);

        let mut foot = w::hbox();
        let status = w::wrapped("", 24, DIM);
        add(&mut foot, &status);
        let retry = w::button("Retry");
        on(&retry, b(BrowserAction::Retry));
        add(&mut foot, &retry);
        add(v, &foot);

        // Filters.
        let mut head = w::hbox();
        add(&mut head, &w::title("Filters", 44, ACCENT));
        add(&mut head, &w::expand_h(Control::new_alloc()));
        let reset = w::button("Reset all");
        on(&reset, b(BrowserAction::ResetFilters));
        add(&mut head, &reset);
        add(filters, &head);
        let mut cols = w::hbox();
        let mut filter_values = Vec::new();
        for half in FilterField::ALL.chunks(5) {
            let mut col = w::expand_h(w::vbox());
            for &f in half {
                let mut row = w::hbox();
                let mut name = w::label(f.label(), 24, TEXT);
                name.set_custom_minimum_size(Vector2::new(260.0, 0.0));
                add(&mut row, &name);
                let mut less = w::button("‹");
                less.set_custom_minimum_size(Vector2::new(72.0, w::ROW_H));
                on(&less, b(BrowserAction::Filter(f, -1)));
                add(&mut row, &less);
                let mut value = w::centered(w::label("", 26, Color::WHITE));
                value.set_custom_minimum_size(Vector2::new(160.0, 0.0));
                value.set_clip_text(true);
                add(&mut row, &value);
                let mut more = w::button("›");
                more.set_custom_minimum_size(Vector2::new(72.0, w::ROW_H));
                on(&more, b(BrowserAction::Filter(f, 1)));
                add(&mut row, &more);
                add(&mut col, &row);
                filter_values.push((f, value));
            }
            add(&mut cols, &col);
        }
        add(filters, &cols);
        add(filters, &w::spacer());
        let mut done = w::button("Done");
        done.set_custom_minimum_size(Vector2::new(240.0, w::ROW_H));
        on(&done, Action::Back(super::menu::RIGHT));
        add(filters, &done);

        self.ui = Some(Ui {
            rows,
            page_label,
            status,
            retry,
            search,
            sort: sort.value,
            filters: filter_button,
            cover,
            details,
            diffs,
            state,
            preview,
            get,
            filter_values,
        });
    }

    // ---- refreshing ----

    /// Push browser state into the widgets.
    fn refresh(&mut self, session: &GameSession) {
        let Some(ui) = self.ui.as_mut() else { return };
        let q = &self.browse.query;
        let search_label = if q.text.is_empty() { "Search…".to_string() } else { format!("Search:  {}", q.text) };
        ui.search.set_text(&search_label);
        ui.sort.set_text(q.order.label());
        let n = self.draft.active().max(q.filters.active());
        let filters_label = if n == 0 { "Filters".to_string() } else { format!("Filters ({})", q.filters.active()) };
        ui.filters.set_text(&filters_label);
        for (f, label) in ui.filter_values.iter_mut() {
            label.set_text(&f.value(&self.draft));
        }

        let visible = self.browse.visible();
        for (r, (thumb, row)) in ui.rows.iter_mut().enumerate() {
            match visible.get(self.page * ROWS + r) {
                Some(m) => {
                    let mark = if self.selected.as_ref() == Some(&m.id) { "▸ " } else { "" };
                    let state = match self.downloads.get(&m.hash) {
                        Some((_, Download::Running)) => match self.dl.progress(&m.hash) {
                            Some((got, total)) if total > 0 => format!("  ·  ↓ {}%", got * 100 / total),
                            _ => "  ·  ↓".to_string(),
                        },
                        Some((_, Download::Installing(_))) => "  ·  ↓".to_string(),
                        Some((_, Download::Failed(_))) => "  ·  failed".to_string(),
                        None if Self::in_library(m, session).is_some() => "  ·  ✓ in library".to_string(),
                        None => String::new(),
                    };
                    let levels = w::distinct_levels(m.playable_diffs().map(|d| d.difficulty));
                    w::show_faces(&mut row.faces, &levels);
                    let needs_mods = if levels.is_empty() { "  ·  needs mods" } else { "" };
                    row.label.set_text(&format!(
                        "{mark}{} — {}\n{}  ·  {:.0}%  ·  {}{needs_mods}{state}",
                        m.title(),
                        m.song_author,
                        m.mapper,
                        m.rating * 100.0,
                        minutes(m.duration)
                    ));
                    row.button.set_visible(true);
                    thumb.set_visible(true);
                    match self.covers.get(&m.hash) {
                        Some(t) => thumb.set_texture(t),
                        None => thumb.set_texture(Gd::<godot::classes::Texture2D>::null_arg()),
                    }
                }
                None => {
                    row.button.set_visible(false);
                    thumb.set_visible(false);
                }
            }
        }
        let (pages, more) = self.browse.view_pages(ROWS);
        ui.page_label.set_text(&format!("page {} / {}{}", self.page + 1, pages, if more { "+" } else { "" }));
        let status = if let Some(e) = &self.browse.error {
            e.clone()
        } else if self.browse.loading() {
            "Searching…".to_string()
        } else if visible.is_empty() {
            "No maps match. Try other words or fewer filters.".to_string()
        } else {
            format!("{} maps on BeatSaver", group_thousands(self.browse.total))
        };
        ui.status.set_text(&status);
        ui.retry.set_visible(self.browse.error.is_some());

        let selected = self.selected.as_ref().and_then(|id| visible.iter().find(|m| &m.id == id)).copied();
        match selected {
            Some(m) => {
                let mut badges = Vec::new();
                if m.curated {
                    badges.push("Curated");
                }
                if m.ranked {
                    badges.push("Ranked");
                }
                if m.ai {
                    badges.push("AI-made");
                }
                let tags = if m.tags.is_empty() { String::new() } else { format!("\n{}", m.tags.join(", ")) };
                let badges = if badges.is_empty() { String::new() } else { format!("\n{}", badges.join("  ·  ")) };
                ui.details.set_text(&format!(
                    "{}\n{}\nmapped by {}\n{:.0} BPM  ·  {}  ·  {:.0}%  (▲{} ▼{})\nuploaded {}{badges}{tags}",
                    m.title(),
                    m.song_author,
                    m.mapper,
                    m.bpm,
                    minutes(m.duration),
                    m.rating * 100.0,
                    group_thousands(m.upvotes as u64),
                    group_thousands(m.downvotes as u64),
                    m.uploaded
                ));
                ui.diffs.set_text(&m.difficulty_summary());
                match self.covers.get(&m.hash) {
                    Some(t) => ui.cover.set_texture(t),
                    None => ui.cover.set_texture(Gd::<godot::classes::Texture2D>::null_arg()),
                }
                let here = Self::in_library(m, session);
                let (state, get, enabled) = match (self.downloads.get(&m.hash).map(|d| &d.1), here) {
                    (Some(Download::Running), _) => {
                        let p = match self.dl.progress(&m.hash) {
                            Some((got, total)) if total > 0 => {
                                format!("Downloading…  {:.1} / {:.1} MB", got as f64 / 1e6, total as f64 / 1e6)
                            }
                            _ => "Downloading…".to_string(),
                        };
                        (p, "Download", false)
                    }
                    (Some(Download::Installing(_)), _) => ("Adding to your library…".to_string(), "Download", false),
                    (_, Some(_)) => ("In your library.".to_string(), "Play", true),
                    (Some(Download::Failed(e)), None) => (format!("Download failed: {e}"), "Try again", true),
                    (None, None) if m.playable_diffs().next().is_none() => {
                        ("Every difficulty needs mods we don't have.".to_string(), "Download", false)
                    }
                    (None, None) => (String::new(), "Download", true),
                };
                ui.state.set_text(&state);
                ui.get.set_text(get);
                ui.get.set_disabled(!enabled);
                let previewing = self.previewing.as_deref() == Some(m.hash.as_str());
                ui.preview.set_text(if previewing { "■  Stop" } else { "▶  Preview" });
                ui.preview.set_disabled(m.preview_url.is_empty());
            }
            None => {
                ui.details.set_text(if visible.is_empty() { "" } else { "Pick a map on the left." });
                ui.diffs.set_text("");
                ui.state.set_text("");
                ui.cover.set_texture(Gd::<godot::classes::Texture2D>::null_arg());
                ui.get.set_text("Download");
                ui.get.set_disabled(true);
                ui.preview.set_text("▶  Preview");
                ui.preview.set_disabled(true);
            }
        }
    }
}

/// An empty square cover thumbnail of `size` px.
fn thumb(size: f32) -> Gd<TextureRect> {
    let mut t = TextureRect::new_alloc();
    t.set_expand_mode(ExpandMode::IGNORE_SIZE);
    t.set_stretch_mode(StretchMode::KEEP_ASPECT_CENTERED);
    t.set_custom_minimum_size(Vector2::new(size, size));
    t
}
