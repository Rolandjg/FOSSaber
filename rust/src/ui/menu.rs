//! The VR menus (M6): Solo (pick a song and difficulty), settings and modifiers (with height
//! measuring and audio latency calibration), the song browser, the pause menu, and the buttons
//! under the results.
//!
//! The menu is three screens side by side, like a triple-monitor desk, so nothing hides behind a
//! "main menu": settings and modifiers on the left, the song list in the middle, the BeatSaver
//! browser on the right. The side panels are turned in toward the player. Each panel swaps its
//! own content for a sub-screen (the keyboard, filters, latency calibration) and goes back on its
//! own. A fourth, small panel holds the buttons under the results.
//!
//! It follows the [`GameSession`]'s [`Phase`]: all three panels in `Menu`, the pause screen on the
//! middle one in `Paused`, the results buttons in `Results`, and nothing while playing.
//!
//! Input: the saber [`Pointer`]s (trigger or poke) in VR, the mouse on the desktop (click on the
//! panel; Escape goes back). Button signals only queue an [`Action`]; the queue is worked off in
//! `process`, so no signal handler ever runs while the menu (or a panel) is borrowed.
//!
//! M7: Solo is the local library (search with the on-screen [`keyboard`](super::keyboard),
//! sort, favourites, characteristic and difficulty pickers, the local top scores, and the song's
//! preview playing while you look), and the Song Browser ([`browser`](super::browser)) searches
//! and downloads from BeatSaver.
//!
//! The settings are saved to `user://settings.json` on every change. `--demo` runs skip the menus
//! and use the default settings, with `--mod=no-bombs,ghost,…`, `--no-fail` and `--left-handed`;
//! `--ui-script` runs ([`script`]) use them too, and neither ever saves them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::collections::HashMap;

use godot::classes::control::SizeFlags;
use godot::classes::texture_rect::{ExpandMode, StretchMode};
use godot::classes::{
    AudioServer, AudioStreamPlayer, Button, Camera3D, Control, GridContainer, HSlider, INode3D, InputEvent, InputEventKey,
    InputEventMouseButton, InputEventMouseMotion, Label, Node3D, TextureRect, XrController3D,
};
use godot::global::{HorizontalAlignment, Key, MouseButton};
use godot::prelude::*;

use super::browser::{Browser, BrowserAction};
use super::keyboard::{self, Key as KbKey, KeyboardUi};
use super::tunes::HoverTunes;
use super::panel::VrPanel;
use super::pointer::Pointer;
use super::script::{self, UiScript};
use super::widgets::{self as w, add, ACCENT, DIM, TEXT};
use crate::audio;
use crate::cmdline;
use crate::game::calibration::{Calibration, MIN_TAPS};
use crate::game::modifiers::Modifiers;
use crate::game::settings::{height_from_eyes, hsv_to_rgb, rgb_to_hsv, Field, Settings, HEIGHT_RANGE};
use crate::game_session::{clock, GameSession, Phase};
use crate::maps::library::ViewOptions;
use crate::maps::model::{characteristics, same_characteristic, step_characteristic};
use crate::saber_hand::{PoseSource, SaberHand};
use crate::score_hud::group_thousands;
use crate::settings_store;
use crate::mods::catalog::{self, CatalogMod};
use crate::mods::host::{CatalogState, ModHost};
use crate::mods::settings as mod_settings;
use crate::xr_boot::XrBoot;

/// The three big panels: viewport size (px), width (m), and the middle one's distance (m).
const MAIN_PX: Vector2i = Vector2i::new(1280, 800);
const MAIN_WIDTH_M: f32 = 1.5;
const MAIN_DISTANCE: f32 = 1.6;
/// The strip of buttons under the results: viewport size (px) and width (m).
const RESULTS_PX: Vector2i = Vector2i::new(1040, 150);
const RESULTS_WIDTH_M: f32 = 1.2;
/// Song rows per page in Solo.
const ROWS: usize = 7;
/// The settings panel's tabs; the modifiers come first, they change from song to song.
const TAB_NAMES: [&str; 6] = ["Modifiers", "Practice", "Player", "Sabers", "Audio", "Comfort"];
const MODIFIERS_TAB: usize = 0;
const AUDIO_TAB: usize = 4;
/// Metronome for the latency calibration (s between clicks).
const METRONOME_PERIOD: f64 = 0.6;

/// The side panels: turned in toward the player by this much, around their inner edge.
const SIDE_YAW_DEG: f32 = 50.0;
/// Between the middle panel's edge and a side panel's (m), so the bezels don't touch.
const PANEL_GAP: f32 = 0.05;

/// The middle panel: the song list, and the pause menu.
const MAIN: usize = 0;
/// The small panel with the buttons under the results.
const RESULTS: usize = 1;
/// The left panel: settings and modifiers.
const LEFT: usize = 2;
/// The right panel: the song browser.
pub(super) const RIGHT: usize = 3;

/// What a panel can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    Solo,
    Settings,
    Calibrate,
    Pause,
    /// The right panel before the browser first goes online (it only does when asked to).
    Online,
    Browser,
    Filters,
    Keyboard,
    /// Picking one of the custom colours.
    ColorPick,
    /// "Delete this song?"
    ConfirmDelete,
    /// The installed mods: turn them on and off, install from GitHub.
    Mods,
    /// The picked mod's own settings panel.
    ModSettings,
    /// The catalog: mods anyone can install (see [`crate::mods::catalog`]).
    ModBrowse,
    /// Beside the Mods screen: the enabled mods in priority order (drag to reorder), and what
    /// the picked one adds, each part switchable.
    ModOrder,
}

impl Screen {
    /// The screen a panel goes back to.
    fn home(panel: usize) -> Screen {
        match panel {
            LEFT => Screen::Settings,
            RIGHT => Screen::Browser,
            _ => Screen::Solo,
        }
    }

    /// The panel a screen lives on (the keyboard lives on two; see [`KeyboardTarget::panel`]).
    fn panel(self) -> usize {
        match self {
            Screen::Settings | Screen::Calibrate | Screen::ColorPick => LEFT,
            Screen::Online | Screen::Browser | Screen::Filters | Screen::ModOrder => RIGHT,
            Screen::Solo | Screen::Pause | Screen::Keyboard | Screen::ConfirmDelete | Screen::Mods | Screen::ModSettings | Screen::ModBrowse => MAIN,
        }
    }

    /// Covers a panel's home screen, so Back has somewhere to go.
    fn is_sub(self) -> bool {
        matches!(
            self,
            Screen::Calibrate | Screen::Filters | Screen::Keyboard | Screen::Pause | Screen::ColorPick | Screen::ConfirmDelete | Screen::Mods | Screen::ModSettings | Screen::ModBrowse
        )
    }
}

/// Which search box the keyboard is typing into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyboardTarget {
    Library,
    Online,
    /// `owner/repo` of a mod to install.
    ModRepo,
    /// A search of the mod catalog.
    ModSearch,
}

impl KeyboardTarget {
    /// Where the keyboard comes up: over the search box it types into.
    fn panel(self) -> usize {
        match self {
            KeyboardTarget::Library | KeyboardTarget::ModRepo | KeyboardTarget::ModSearch => MAIN,
            KeyboardTarget::Online => RIGHT,
        }
    }
}

/// Everything a menu control can ask for; queued by signal handlers, run in `process`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Action {
    Open(Screen),
    /// Close the sub-screen on this panel.
    Back(usize),
    Quit,
    PickRow(usize),
    Page(i32),
    /// A difficulty face: the `n`-th level of the current characteristic, easiest first.
    PickDifficulty(usize),
    Characteristic(i32),
    Sort(i32),
    FavoritesOnly,
    Favorite,
    OpenKeyboard(KeyboardTarget),
    Key(KbKey),
    Browser(BrowserAction),
    Play,
    /// Ask before deleting the selected song, then do it.
    AskDelete,
    Delete,
    Adjust(Field, i32),
    /// A slider moved.
    SetNumber(Field, f32),
    /// Open the colour picker for one side of the scheme (0 left, 1 right).
    PickColor(usize),
    /// A palette tile: this colour for the side being picked.
    SetColor([f32; 3]),
    /// A hue / saturation / brightness slider (0, 1, 2) moved.
    SetHsv(usize, f32),
    Tab(usize),
    MeasureHeight,
    Recenter,
    /// A calibration tap at this metronome-clock time.
    Tap(f64),
    UseCalibration,
    Resume,
    Restart,
    /// Practice: back to the last checkpoint from the pause menu.
    Respawn,
    QuitToMenu,
    ResultsSongs,
    /// Mods screen: pick a row, turn the page, switch the picked mod on/off, delete it, reload all.
    ModRow(usize),
    ModPage(i32),
    ModToggle,
    ModDelete,
    ModReload,
    /// Browse screen: open it (and fetch the catalog), pick a row, turn the page, install the
    /// picked mod, fetch the catalog again.
    ModBrowse,
    BrowseRow(usize),
    BrowsePage(i32),
    BrowseInstall,
    BrowseRefresh,
    /// Mod settings: open the picked mod's panel, turn its page, and work its controls (by index).
    ModSettings,
    ModSetPage(i32),
    ModSetToggle(usize),
    ModSetStep(usize, i32),
    ModSetSlider(usize, f32),
    /// A slider was let go (controls that reload the mods apply then, not while dragging).
    ModSetSliderDone(usize),
    ModSetPress(usize),
    /// Priority panel: a row pressed, dragged and let go (row, pointer y in the row), its page,
    /// and switching one of the picked mod's features (by its place in the list).
    OrderPress(usize, f32),
    OrderMove(usize, f32),
    OrderRelease(usize, f32),
    OrderPage(i32),
    FeatureToggle(usize),
}

/// Actions queued by button signals, shared with every handler.
type Queue = Rc<RefCell<Vec<Action>>>;

/// The widgets of the built-in screens that get updated after building.
struct Ui {
    /// (panel, screen, its root)
    screens: Vec<(usize, Screen, Gd<Control>)>,
    rows: Vec<w::CardRow>,
    page_label: Gd<Label>,
    search: Gd<Button>,
    sort: Gd<Label>,
    favorites_only: Gd<Button>,
    favorite: Gd<Button>,
    cover: Gd<TextureRect>,
    details: Gd<Label>,
    characteristic: Gd<Label>,
    /// The characteristic stepper's row (hidden when the song has only one).
    characteristic_row: Gd<Control>,
    /// The picked difficulty's name, over its face buttons.
    difficulty: Gd<Label>,
    diff_faces: Vec<Gd<Button>>,
    best: Gd<Label>,
    mods_line: Gd<Label>,
    play: Gd<Button>,
    practice: Gd<Button>,
    respawn: Gd<Button>,
    fields: Vec<(Field, Gd<Label>)>,
    sliders: Vec<(Field, Gd<HSlider>)>,
    /// The scheme's [left, right] colours beside its name.
    swatches: Vec<Gd<Button>>,
    picker_title: Gd<Label>,
    picker_preview: Gd<Button>,
    /// Hue, saturation, brightness: (slider, value label).
    hsv_sliders: Vec<(Gd<HSlider>, Gd<Label>)>,
    delete: Gd<Button>,
    confirm_name: Gd<Label>,
    tabs: Vec<Gd<Control>>,
    tab_buttons: Vec<Gd<Button>>,
    mods_total: Gd<Label>,
    calib_status: Gd<Label>,
    calib_use: Gd<Button>,
    pause_info: Gd<Label>,
    /// One per panel that has a search box: (panel, keyboard).
    keyboards: Vec<(usize, KeyboardUi)>,
}

/// The menu node: owns the panels, pointers, settings and the action queue.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct MenuSystem {
    #[export]
    session: Option<Gd<GameSession>>,
    #[export]
    camera: Option<Gd<Camera3D>>,
    #[export]
    left_hand: Option<Gd<SaberHand>>,
    #[export]
    right_hand: Option<Gd<SaberHand>>,
    #[export]
    left_controller: Option<Gd<XrController3D>>,
    #[export]
    right_controller: Option<Gd<XrController3D>>,
    #[export]
    mods: Option<Gd<ModHost>>,

    settings: Settings,
    queue: Queue,
    /// Trigger held, [left, right]: set straight from the controller signals.
    triggers: Rc<Cell<[bool; 2]>>,
    panels: Vec<VrPanel>,
    pointers: Vec<Pointer>,
    #[init(val = 1)]
    active_pointer: usize,
    /// What each panel shows, by panel index (the results slot is unused).
    #[init(val = [Screen::Solo, Screen::Solo, Screen::Settings, Screen::Online])]
    shown: [Screen; 4],
    /// The panel the player used last: the song list's preview stays quiet while it's the browser.
    #[init(val = MAIN)]
    focus: usize,
    ui: Option<Ui>,
    page: usize,
    tab: usize,
    #[init(val = Calibration::new(METRONOME_PERIOD))]
    calibration: Calibration,
    metronome: Option<Gd<AudioStreamPlayer>>,
    click: Option<Gd<AudioStreamPlayer>>,
    confirm: Option<Gd<AudioStreamPlayer>>,
    hover: Option<Gd<AudioStreamPlayer>>,
    back_sound: Option<Gd<AudioStreamPlayer>>,
    tab_sound: Option<Gd<AudioStreamPlayer>>,
    key_click: Option<Gd<AudioStreamPlayer>>,
    /// The tune the keyboard plays as the pointer moves over its keys.
    tunes: Option<HoverTunes>,
    /// The scheme side the colour picker edits, and its colour as hue/saturation/brightness
    /// (kept, so the hue survives turning the saturation to 0).
    picking: usize,
    hsv: [f32; 3],
    /// Pitch variation for the keyboard clicks.
    key_seed: u32,
    shown_phase: Option<Phase>,
    /// The map whose cover is shown in Solo.
    shown_map: Option<usize>,
    /// The map Start at was set for (it goes back to the top for another song).
    start_map: Option<usize>,
    browser: Option<Browser>,
    /// Solo's list: library indices, filtered and sorted.
    view: Vec<usize>,
    view_opts: ViewOptions,
    /// (library generation, selected, loading) the Solo screen was last drawn for.
    seen: (u64, Option<usize>, Option<usize>),
    keyboard_target: Option<KeyboardTarget>,
    keyboard_text: String,
    is_xr: bool,
    demo: bool,
    mouse_on: Option<usize>,
    script: Option<UiScript>,
    /// Plays the chosen slash sound when it's changed.
    slash_preview: Option<Gd<AudioStreamPlayer>>,
    slash_take: u32,
    mods_ui: Option<ModsUi>,
    mod_page: usize,
    /// The picked mod's id.
    mod_selected: Option<String>,
    /// What the Mods screen was last drawn from (redrawn only when it changes).
    mods_drawn: String,
    /// Mods' (generation, colour generation) the settings were last applied for.
    mods_seen: (u64, u64, u64),
    mod_settings_ui: Option<ModSettingsUi>,
    mod_settings_page: usize,
    /// (mod id, page, layout generation) the settings rows were last built for.
    mod_settings_drawn: (String, usize, u64),
    mod_order_ui: Option<ModOrderUi>,
    order_page: usize,
    order_drag: Option<OrderDrag>,
    /// What the priority panel was last drawn from.
    order_drawn: String,
    /// What the right panel showed before the Mods screen took it over.
    right_before_mods: Option<Screen>,
    browse_ui: Option<BrowseUi>,
    browse_page: usize,
    /// The picked catalog mod's repo.
    browse_selected: Option<String>,
    browse_query: String,
    /// What the Browse screen was last drawn from.
    browse_drawn: String,
    base: Base<Node3D>,
}

/// The Browse screen's widgets.
struct BrowseUi {
    rows: Vec<Gd<Button>>,
    page: Gd<Label>,
    search: Gd<Button>,
    name: Gd<Label>,
    meta: Gd<Label>,
    repo: Gd<Label>,
    description: Gd<Label>,
    install: Gd<Button>,
    status: Gd<Label>,
}

/// The Mods screen's widgets.
struct ModsUi {
    rows: Vec<Gd<Button>>,
    page: Gd<Label>,
    name: Gd<Label>,
    meta: Gd<Label>,
    description: Gd<Label>,
    error: Gd<Label>,
    toggle: Gd<Button>,
    delete: Gd<Button>,
    settings: Gd<Button>,
    status: Gd<Label>,
}

/// The priority panel's widgets.
struct ModOrderUi {
    /// Per row: the button, its number, name and what it provides.
    rows: Vec<(Gd<Button>, Gd<Label>, Gd<Label>, Gd<Label>)>,
    pager: Gd<godot::classes::HBoxContainer>,
    page: Gd<Label>,
    name: Gd<Label>,
    /// Per feature cell: the switch and who has it instead.
    cells: Vec<(Gd<Control>, Gd<Button>, Gd<Label>)>,
}

/// A row being dragged on the priority panel.
#[derive(Debug, Clone, Copy)]
struct OrderDrag {
    /// Index in the priority order it started at, and where it would land now.
    from: usize,
    to: usize,
    /// Pointer y (in the row) when it was pressed.
    start_y: f32,
    moved: bool,
}

/// Enabled mods per page of the priority panel.
const ORDER_ROWS: usize = 6;
/// A press only becomes a drag past this many pixels.
const DRAG_SLOP: f32 = 14.0;

/// A mod's settings panel: rows built from what the mod declared.
struct ModSettingsUi {
    title: Gd<Label>,
    body: Gd<godot::classes::VBoxContainer>,
    pager: Gd<godot::classes::HBoxContainer>,
    page: Gd<Label>,
    /// The widgets showing values, by control index, to update in place.
    shown: Vec<(usize, ValueWidget)>,
}

/// A widget showing one mod setting's value.
enum ValueWidget {
    Toggle(Gd<Button>),
    Slider(Gd<HSlider>, Gd<Label>),
    Choice(Gd<Label>),
}

/// Rows on one page of a mod's settings.
const SETTING_ROWS: usize = 8;

#[godot_api]
impl INode3D for MenuSystem {
    /// Load the settings, make the sounds, panels, screens and pointers, and hook up the triggers.
    fn ready(&mut self) {
        // After the hands have placed the sabers this frame.
        self.base_mut().set_process_priority(20);
        audio::ensure_buses();
        self.is_xr = self.base().try_get_node_as::<XrBoot>("/root/XRBoot").is_some_and(|b| b.bind().is_xr);
        self.demo = cmdline::flag("--demo");

        let scripted = cmdline::value("--ui-script").is_some();
        self.settings = if self.demo || scripted { demo_settings() } else { settings_store::load() };

        let mut metronome = AudioStreamPlayer::new_alloc();
        metronome.set_stream(&audio::metronome(METRONOME_PERIOD));
        metronome.set_bus(audio::MUSIC_BUS);
        self.base_mut().add_child(&metronome);
        self.metronome = Some(metronome);
        // Menu sounds go through the UI bus's big reverb.
        let ui_player = |stream: Gd<godot::classes::AudioStreamWav>, me: &mut Self| {
            let mut p = AudioStreamPlayer::new_alloc();
            p.set_stream(&stream);
            p.set_bus(audio::UI_BUS);
            p.set_max_polyphony(6);
            me.base_mut().add_child(&p);
            p
        };
        self.click = Some(ui_player(audio::ui_click(), self));
        self.confirm = Some(ui_player(audio::ui_confirm(), self));
        self.hover = Some(ui_player(audio::ui_hover(), self));
        self.back_sound = Some(ui_player(audio::ui_back(), self));
        self.tab_sound = Some(ui_player(audio::ui_tab(), self));
        self.key_click = Some(ui_player(audio::ui_key(), self));
        let tune_players = (0..4).map(|_| ui_player(audio::ui_note(60), self)).collect();
        self.tunes = Some(HoverTunes::new(tune_players));

        let mut node = self.to_gd().upcast::<Node>();
        self.browser = Some(Browser::new(&mut node));
        let mut me = self.to_gd().upcast::<Node3D>();
        // In panel-index order: MAIN, RESULTS, LEFT, RIGHT.
        self.panels.push(VrPanel::new(&mut me, "MenuPanel", MAIN_PX, MAIN_WIDTH_M));
        self.panels.push(VrPanel::new(&mut me, "ResultsButtons", RESULTS_PX, RESULTS_WIDTH_M));
        self.panels.push(VrPanel::new(&mut me, "SettingsPanel", MAIN_PX, MAIN_WIDTH_M));
        self.panels.push(VrPanel::new(&mut me, "BrowserPanel", MAIN_PX, MAIN_WIDTH_M));
        self.build_ui();
        self.build_mods_screen();
        self.build_mod_settings_screen();
        self.build_mod_order_screen();
        self.build_browse_screen();
        if self.is_xr {
            // Show all VR menu panels (including the results buttons) on sharp composition layers.
            let mode = cmdline::value("--menu-layer").unwrap_or_else(|| "under".into());
            if mode != "off" {
                if let Some(mut origin) = self.camera.as_ref().and_then(|c| c.get_parent_node_3d()) {
                    for k in [MAIN, RESULTS, LEFT, RIGHT] {
                        self.panels[k].use_xr_layer(&mut origin, mode != "front");
                    }
                }
            }
        }
        for color in [Color::from_rgb(1.0, 0.4, 0.5), Color::from_rgb(0.4, 0.6, 1.0)] {
            self.pointers.push(Pointer::new(&mut me, color));
        }

        for (k, c) in [self.left_controller.clone(), self.right_controller.clone()].into_iter().enumerate() {
            let Some(c) = c else { continue };
            let t = self.triggers.clone();
            c.signals().button_pressed().connect(move |name: GString| set_trigger(&t, k, &name, true));
            let t = self.triggers.clone();
            c.signals().button_released().connect(move |name: GString| set_trigger(&t, k, &name, false));
        }

        if let Some(s) = cmdline::value("--ui-script") {
            self.script = Some(UiScript::new(script::parse(&s)));
        }
        self.apply_settings();
        self.refresh();
    }

    /// Per frame: follow the phase, move the pointers, run the script and queued actions, and
    /// keep the visible screens up to date.
    fn process(&mut self, delta: f64) {
        let Some(session) = self.session.clone() else { return };
        let phase = session.bind().phase();
        // Mods changed models or colours: push the settings (and their colours) out again.
        let seen = (crate::mods::generation(), crate::mods::colors_generation(), session.bind().colors_generation());
        if seen != self.mods_seen {
            self.mods_seen = seen;
            self.apply_settings();
        }
        let phase_changed = self.shown_phase != Some(phase);
        if phase_changed {
            self.on_phase(phase);
        }
        // Fast path during active gameplay: all panels and pointers are hidden, so skip panel
        // raycasts, pop updates, browser polling, and library checks once transitioned.
        if !phase_changed
            && matches!(phase, Phase::Playing | Phase::Countdown)
            && self.script.is_none()
            && self.queue.borrow().is_empty()
        {
            return;
        }
        self.update_pointers();
        let mut entered = None;
        for (i, p) in self.panels.iter_mut().enumerate() {
            p.sync_layer();
            if p.update_pops(delta as f32) {
                entered = Some(i);
            }
        }
        if let Some(i) = entered {
            if self.shown[i] == Screen::Keyboard {
                if let Some(t) = self.tunes.as_mut() {
                    t.play_next();
                }
            } else if let Some(h) = self.hover.as_mut() {
                h.play();
            }
        }
        let event = self.script.as_mut().and_then(|script| script.step(delta, &mut self.panels));
        match event {
            Some(script::Event::Pause) => self.session_mut().pause(),
            Some(script::Event::Shot(name)) => self.screenshot(&name),
            None => {}
        }
        let actions: Vec<Action> = self.queue.borrow_mut().drain(..).collect();
        for a in actions {
            self.handle(a);
        }
        // Start at belongs to one song: another song starts from the top.
        let selected = session.bind().selected_map();
        if selected != self.start_map {
            let had = self.start_map.is_some();
            self.start_map = selected;
            if had && self.settings.start_frac > 0.0 {
                self.settings.start_frac = 0.0;
                self.settings_changed();
            }
        }
        if self.shown[LEFT] == Screen::Calibrate {
            self.update_calibration_text();
        }
        if self.shown[MAIN] == Screen::Mods && self.panels[MAIN].is_visible() {
            self.refresh_mods();
        }
        if self.shown[MAIN] == Screen::ModSettings && self.panels[MAIN].is_visible() {
            self.refresh_mod_settings();
        }
        if self.shown[MAIN] == Screen::ModBrowse && self.panels[MAIN].is_visible() {
            self.refresh_browse();
        }
        if self.shown[RIGHT] == Screen::ModOrder && self.panels[RIGHT].is_visible() {
            self.refresh_mod_order();
        }
        let browsing = phase == Phase::Menu && matches!(self.shown[RIGHT], Screen::Browser | Screen::Filters);
        if let (Some(b), Some(s)) = (self.browser.as_mut(), self.session.as_mut()) {
            b.update(delta, s, browsing && self.panels[RIGHT].is_visible());
        }
        self.watch_library(phase);
    }

    /// Desktop input: real keys type into the on-screen keyboard, Escape goes back, and the mouse
    /// points at the panels from the camera.
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if self.demo {
            return;
        }
        if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
            let typing = self.keyboard_target.is_some_and(|t| self.panels[t.panel()].is_visible());
            if typing && key.is_pressed() {
                // The real keyboard types into the on-screen one.
                let k = match key.get_keycode() {
                    Key::ESCAPE => Some(KbKey::Cancel),
                    Key::ENTER | Key::KP_ENTER => Some(KbKey::Done),
                    Key::BACKSPACE => Some(KbKey::Backspace),
                    _ => char::from_u32(key.get_unicode() as u32).filter(|c| !c.is_control()).map(KbKey::Char),
                };
                if let Some(k) = k {
                    self.queue.borrow_mut().push(Action::Key(k));
                    self.base().get_viewport().unwrap().set_input_as_handled();
                }
                return;
            }
            if key.is_pressed() && !key.is_echo() && key.get_keycode() == Key::ESCAPE && self.panels[MAIN].is_visible() {
                // Back on the panel under the mouse, or else on whichever has a sub-screen up.
                let sub = |p: usize| self.shown[p].is_sub() && self.panels[p].is_visible();
                let under_mouse = self.mouse_on.filter(|&p| p != RESULTS && sub(p));
                let panel = under_mouse.or_else(|| [MAIN, RIGHT, LEFT].into_iter().find(|&p| sub(p)));
                if let Some(p) = panel {
                    self.queue.borrow_mut().push(Action::Back(p));
                }
                self.base().get_viewport().unwrap().set_input_as_handled();
            }
            return;
        }
        if self.is_xr {
            return;
        }
        // Desktop: the mouse is a pointer from the camera.
        let (pos, button) = if let Ok(m) = event.clone().try_cast::<InputEventMouseMotion>() {
            (m.get_position(), None)
        } else if let Ok(b) = event.try_cast::<InputEventMouseButton>() {
            if b.get_button_index() != MouseButton::LEFT {
                return;
            }
            (b.get_position(), Some(b.is_pressed()))
        } else {
            return;
        };
        let Some(cam) = self.camera.as_ref() else { return };
        let (o, d) = (cam.project_ray_origin(pos), cam.project_ray_normal(pos));
        // The nearest panel the ray hits: (panel, distance, pixel).
        let hit = self
            .panels
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.hit(o, d).map(|(dist, px)| (i, dist, px)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // Left the panel it was on (for another, or for none).
        let left_panel = self.mouse_on.is_some_and(|i| hit.is_none_or(|h| h.0 != i));
        if left_panel {
            let i = self.mouse_on.take().unwrap();
            self.panels[i].leave();
        }
        let Some((i, _, px)) = hit else { return };
        self.mouse_on = Some(i);
        match button {
            Some(true) => self.panels[i].press(px),
            Some(false) => self.panels[i].release(px),
            None => self.panels[i].hover(px),
        }
        self.base().get_viewport().unwrap().set_input_as_handled();
    }
}

/// Controller signal handler: record trigger `k` (0 left, 1 right) going down or up.
fn set_trigger(t: &Rc<Cell<[bool; 2]>>, k: usize, name: &GString, on: bool) {
    if *name == "trigger_click" {
        let mut v = t.get();
        v[k] = on;
        t.set(v);
    }
}

/// `--demo` runs: defaults, plus the modifiers from the command line.
fn demo_settings() -> Settings {
    let mut s = Settings::default();
    let names = cmdline::value("--mod").unwrap_or_default();
    s.modifiers = Modifiers::from_names(names.split(','));
    s.modifiers.no_fail |= cmdline::flag("--no-fail");
    s.left_handed = cmdline::flag("--left-handed");
    if let Some(g) = cmdline::value("--graphics").and_then(|g| crate::game::settings::Graphics::from_key(&g)) {
        s.graphics = g;
    }
    if let Some(st) = cmdline::value("--saber").and_then(|k| crate::game::settings::SaberStyle::from_key(&k)) {
        s.saber_style = st;
    }
    s
}

impl MenuSystem {
    /// The session, borrowed mutably; panics if the scene didn't wire one up.
    fn session_mut(&mut self) -> GdMut<'_, GameSession> {
        self.session.as_mut().expect("MenuSystem needs a session").bind_mut()
    }

    // ---- phases and panels ----

    /// The game phase changed: stop what shouldn't outlive the menu, pick each panel's screen,
    /// place and show the panels for the new phase.
    fn on_phase(&mut self, phase: Phase) {
        let from = self.shown_phase.replace(phase);
        if from == Some(Phase::Menu) && phase != Phase::Menu {
            // Off to play: no metronome, browser preview or keyboard left running under the song.
            self.close_keyboard();
            if self.shown[LEFT] == Screen::Calibrate {
                self.show(LEFT, Screen::Settings);
            }
            if let Some(b) = self.browser.as_mut() {
                b.stop_preview();
            }
        }
        match phase {
            Phase::Menu => {
                self.shown[MAIN] = Screen::Solo;
                self.give_back_right_panel();
                if from.is_none() {
                    self.rebuild_view();
                    self.show_selected_page();
                }
                self.place_panels();
            }
            Phase::Paused => {
                self.shown[MAIN] = Screen::Pause;
                self.give_back_right_panel();
                self.place_panels();
            }
            Phase::Results => {
                self.shown[MAIN] = Screen::Solo;
                self.give_back_right_panel();
                // Low, 1.42 m out and tilted back 30 deg, under the results display.
                let eye_y = self.camera.as_ref().map_or(1.7, |c| c.get_global_position().y);
                let y = (eye_y - 0.72).clamp(0.75, 1.15);
                let xf = Transform3D::new(Basis::from_axis_angle(Vector3::RIGHT, (-30.0_f32).to_radians()), Vector3::new(0.0, y, -1.42));
                self.panels[RESULTS].set_transform(xf);
            }
            _ => {}
        }
        let menu = !self.demo && phase == Phase::Menu;
        self.panels[MAIN].set_visible(menu || (!self.demo && phase == Phase::Paused));
        self.panels[LEFT].set_visible(menu);
        self.panels[RIGHT].set_visible(menu);
        self.panels[RESULTS].set_visible(!self.demo && phase == Phase::Results);
        self.sync_screens();
        self.refresh();
    }

    /// The middle panel in front of the player, a little below the eyes, with the side panels
    /// against its edges, turned in toward the player like the wings of a triple-monitor desk.
    fn place_panels(&mut self) {
        let eye_y = self.camera.as_ref().map_or(1.7, |c| c.get_global_position().y);
        let y = (eye_y - 0.25).clamp(0.9, 1.8);
        self.panels[MAIN].set_transform(Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, y, -MAIN_DISTANCE)));
        for (panel, side) in [(LEFT, -1.0_f32), (RIGHT, 1.0)] {
            let (pos, yaw) = side_panel(side, y);
            self.panels[panel].set_transform(Transform3D::new(Basis::from_axis_angle(Vector3::UP, yaw), pos));
        }
    }

    /// Show each panel's current screen and hide the rest.
    fn sync_screens(&mut self) {
        let shown = self.shown;
        if let Some(ui) = self.ui.as_mut() {
            for (p, s, c) in ui.screens.iter_mut() {
                c.set_visible(shown[*p] == *s);
            }
        }
    }

    /// Switch one panel to `screen`; the other panels stay as they are.
    fn show(&mut self, panel: usize, screen: Screen) {
        let from = self.shown[panel];
        if from == Screen::Calibrate && screen != Screen::Calibrate {
            if let Some(m) = self.metronome.as_mut() {
                m.stop();
            }
        }
        let metronome_playing = self.metronome.as_ref().is_some_and(|m| m.is_playing());
        if screen == Screen::Calibrate && (from != Screen::Calibrate || !metronome_playing) {
            self.calibration.clear();
            if let Some(m) = self.metronome.as_mut() {
                m.play();
            }
            if let Some(b) = self.browser.as_mut() {
                b.stop_preview();
            }
        }
        if let Some(b) = self.browser.as_mut() {
            if from == Screen::Filters && screen != Screen::Filters {
                b.apply_filters();
            }
            if screen == Screen::Filters && from != Screen::Filters {
                b.begin_filters();
            }
        }
        self.shown[panel] = screen;
        if panel == MAIN {
            if matches!(screen, Screen::Mods | Screen::ModSettings | Screen::ModBrowse) {
                // The priority list goes up beside the Mods screen.
                if self.shown[RIGHT] != Screen::ModOrder {
                    self.right_before_mods = Some(self.shown[RIGHT]);
                    self.shown[RIGHT] = Screen::ModOrder;
                    self.order_drawn.clear();
                }
            } else if screen != Screen::Keyboard {
                self.give_back_right_panel();
            }
        }
        self.sync_screens();
        if screen == Screen::Solo && from != Screen::Solo {
            self.rebuild_view();
            self.show_selected_page();
        }
        self.refresh();
    }

    /// The Mods screen closed: the right panel shows what it did before.
    fn give_back_right_panel(&mut self) {
        if self.shown[RIGHT] == Screen::ModOrder {
            self.shown[RIGHT] = self.right_before_mods.take().unwrap_or(Screen::home(RIGHT));
            self.order_drag = None;
        }
    }

    /// Close the sub-screen on `panel`, if it has one.
    fn back(&mut self, panel: usize) {
        match self.shown[panel] {
            Screen::Keyboard => self.handle(Action::Key(KbKey::Cancel)),
            Screen::Pause => self.session_mut().resume(),
            Screen::ModSettings | Screen::ModBrowse => self.show(panel, Screen::Mods),
            s if s.is_sub() => self.show(panel, Screen::home(panel)),
            _ => {}
        }
    }

    /// Put away the keyboard without searching.
    fn close_keyboard(&mut self) {
        if let Some(t) = self.keyboard_target.take() {
            if self.shown[t.panel()] == Screen::Keyboard {
                self.show(t.panel(), Screen::home(t.panel()));
            }
        }
    }

    /// The panel an action belongs to, for [`Self::focus`].
    fn action_panel(&self, a: Action) -> Option<usize> {
        match a {
            Action::PickRow(_)
            | Action::Page(_)
            | Action::PickDifficulty(_)
            | Action::Characteristic(_)
            | Action::Sort(_)
            | Action::FavoritesOnly
            | Action::Favorite
            | Action::AskDelete
            | Action::Delete
            | Action::Play
            | Action::ModRow(_)
            | Action::ModPage(_)
            | Action::ModToggle
            | Action::ModDelete
            | Action::ModReload
            | Action::ModBrowse
            | Action::BrowseRow(_)
            | Action::BrowsePage(_)
            | Action::BrowseInstall
            | Action::BrowseRefresh
            | Action::ModSettings
            | Action::ModSetPage(_)
            | Action::ModSetToggle(_)
            | Action::ModSetStep(..)
            | Action::ModSetSlider(..)
            | Action::ModSetSliderDone(_)
            | Action::ModSetPress(_) => Some(MAIN),
            Action::Browser(_)
            | Action::OrderPress(..)
            | Action::OrderMove(..)
            | Action::OrderRelease(..)
            | Action::OrderPage(_)
            | Action::FeatureToggle(_) => Some(RIGHT),
            Action::OpenKeyboard(t) => Some(t.panel()),
            Action::Key(_) => self.keyboard_target.map(KeyboardTarget::panel),
            Action::Open(s) => Some(s.panel()),
            Action::Back(p) => Some(p),
            Action::Adjust(..)
            | Action::SetNumber(..)
            | Action::PickColor(_)
            | Action::SetColor(_)
            | Action::SetHsv(..)
            | Action::Tab(_)
            | Action::MeasureHeight
            | Action::Recenter
            | Action::UseCalibration => Some(LEFT),
            _ => None,
        }
    }

    /// Rebuild Solo's list from the library.
    fn rebuild_view(&mut self) {
        let Some(session) = self.session.as_ref() else { return };
        let s = session.bind();
        let scores = s.scores();
        self.view = s.library().library().view(&self.view_opts, &|h| scores.best_fraction_for_map(h));
        let pages = self.pages();
        self.page = self.page.min(pages - 1);
    }

    /// Turn Solo to the page with the selected (or loading) map.
    fn show_selected_page(&mut self) {
        let sel = self.session.as_ref().and_then(|s| {
            let s = s.bind();
            s.loading_map().or(s.selected_map())
        });
        if let Some(pos) = sel.and_then(|i| self.view.iter().position(|&v| v == i)) {
            self.page = pos / ROWS;
        }
    }

    /// Each frame in the menus: keep Solo in step with the library and the song loading in the
    /// background, pick a song if none is, and play its preview unless the player is busy with
    /// the browser or the latency calibration.
    fn watch_library(&mut self, phase: Phase) {
        let Some(session) = self.session.clone() else { return };
        let (generation, selected, loading) = {
            let s = session.bind();
            (s.library().generation(), s.selected_map(), s.loading_map())
        };
        if phase != Phase::Menu || self.demo {
            return;
        }
        let solo_up = self.shown[MAIN] == Screen::Solo;
        let in_solo = solo_up && self.focus != RIGHT && self.shown[LEFT] != Screen::Calibrate;
        if (generation, selected, loading) != self.seen {
            let library_changed = generation != self.seen.0;
            self.seen = (generation, selected, loading);
            if library_changed {
                self.rebuild_view();
            }
            self.refresh();
        }
        if solo_up && selected.is_none() && loading.is_none() && !self.view.is_empty() && session.bind().message().is_empty() {
            let first = self.view[(self.page * ROWS).min(self.view.len() - 1)];
            self.session_mut().request_map(first);
        }
        if let Some(mut song) = session.bind().song() {
            let mut song = song.bind_mut();
            if in_solo && loading.is_none() && selected.is_some() {
                song.start_preview();
            } else if song.is_previewing() {
                song.stop_preview();
            }
        }
    }

    /// Drive both pointers from the hands (pinch ray, or saber blade plus trigger); the one that
    /// last pressed becomes active and the other hides.
    fn update_pointers(&mut self) {
        let menus_up = self.panels.iter().any(VrPanel::is_visible);
        let hands = [self.left_hand.clone(), self.right_hand.clone()];
        if !self.is_xr {
            // The desktop sabers are parked in front of the camera, right across the menu.
            for h in hands.iter().flatten() {
                h.clone().set_visible(!menus_up);
            }
        }
        let triggers = self.triggers.get();
        for k in 0..2 {
            // Bare hands point and pinch while a menu is up; the sabers wait for the song.
            if let Some(h) = hands[k].as_ref() {
                h.clone().bind_mut().set_menu_mode(self.is_xr && menus_up);
            }
            let tracked = hands[k].as_ref().filter(|h| self.is_xr && menus_up && h.is_visible_in_tree());
            // (ray start, ray end, pressed), or None for no pointer this frame.
            let input = tracked.and_then(|h| {
                let hb = h.bind();
                if let Some(ray) = hb.menu_ray() {
                    // A very short "blade" so a hand can never poke; the pinch is the click.
                    return Some((ray.origin, ray.origin + ray.dir * 0.03, ray.pinching));
                }
                if hb.source() == PoseSource::Hand {
                    return None; // palm up, or joints lost: no ray
                }
                let saber = hb.saber()?;
                let s = saber.bind();
                Some((s.blade_base(), s.blade_tip(), hb.source() == PoseSource::Controller && triggers[k]))
            });
            let Some((base, tip, down)) = input else {
                self.pointers[k].hide(&mut self.panels);
                continue;
            };
            let p = &mut self.pointers[k];
            p.trigger = down;
            let active = self.active_pointer == k;
            if p.update(base, tip, &mut self.panels, active) && !active {
                self.active_pointer = k;
                let other = 1 - k;
                self.pointers[other].hide(&mut self.panels);
            }
        }
    }

    // ---- actions ----

    /// Run one queued action: play its sound, move the focus, then do it.
    fn handle(&mut self, a: Action) {
        self.play_sound(a);
        if let Some(p) = self.action_panel(a) {
            if p == MAIN && self.focus == RIGHT {
                // Back to the song list: its preview takes over from the browser's.
                if let Some(b) = self.browser.as_mut() {
                    b.stop_preview();
                }
            }
            self.focus = p;
        }
        match a {
            Action::Open(s) => self.show(s.panel(), s),
            Action::Back(p) => self.back(p),
            Action::ModRow(row) => {
                let index = self.mod_page * ROWS + row;
                let id = self.mods.as_ref().and_then(|m| m.bind().entries().get(index).map(|e| e.manifest.id.clone()));
                if id.is_some() {
                    self.mod_selected = id;
                }
                self.refresh_mods();
            }
            Action::ModPage(dir) => {
                let n = self.mods.as_ref().map_or(0, |m| m.bind().entries().len());
                let pages = n.div_ceil(ROWS).max(1);
                self.mod_page = (self.mod_page as i32 + dir).rem_euclid(pages as i32) as usize;
                self.refresh_mods();
            }
            Action::ModToggle => {
                if let (Some(m), Some(id)) = (self.mods.as_mut(), self.mod_selected.clone()) {
                    let on = m.bind().entries().iter().find(|e| e.manifest.id == id).is_some_and(|e| e.enabled);
                    m.bind_mut().set_enabled(&id, !on);
                }
                self.refresh_mods();
            }
            Action::ModDelete => {
                if let (Some(m), Some(id)) = (self.mods.as_mut(), self.mod_selected.clone()) {
                    let _ = m.bind_mut().delete(&id);
                    self.mod_selected = None;
                }
                self.refresh_mods();
            }
            Action::ModBrowse => {
                if let Some(m) = self.mods.as_mut() {
                    m.bind_mut().fetch_catalog(false);
                }
                self.browse_drawn.clear();
                self.show(MAIN, Screen::ModBrowse);
            }
            Action::BrowseRow(row) => {
                let list = self.browse_list();
                if let Some(m) = list.get(self.browse_page * ROWS + row) {
                    self.browse_selected = Some(m.repo.clone());
                }
                self.refresh_browse();
            }
            Action::BrowsePage(dir) => {
                let pages = self.browse_list().len().div_ceil(ROWS).max(1);
                self.browse_page = (self.browse_page as i32 + dir).rem_euclid(pages as i32) as usize;
                self.refresh_browse();
            }
            Action::BrowseInstall => {
                let picked = self.browse_list().into_iter().find(|m| Some(&m.repo) == self.browse_selected.as_ref());
                if let (Some(host), Some(m)) = (self.mods.as_mut(), picked) {
                    let ok = host.bind().catalog_status(&m) != catalog::Status::NeedsNewerGame;
                    if ok && !host.bind().is_installing() {
                        host.bind_mut().install(&m.spec());
                    }
                }
                self.refresh_browse();
            }
            Action::BrowseRefresh => {
                if let Some(m) = self.mods.as_mut() {
                    m.bind_mut().fetch_catalog(true);
                }
                self.refresh_browse();
            }
            Action::ModSettings => {
                self.mod_settings_page = 0;
                self.mod_settings_drawn = Default::default();
                self.show(MAIN, Screen::ModSettings);
                self.refresh_mod_settings();
            }
            Action::ModSetPage(dir) => {
                let n = self.mod_selected.as_deref().and_then(mod_settings::items).map_or(0, |i| i.len());
                let pages = n.div_ceil(SETTING_ROWS).max(1);
                self.mod_settings_page = (self.mod_settings_page as i32 + dir).rem_euclid(pages as i32) as usize;
                self.refresh_mod_settings();
            }
            Action::ModSetToggle(i) => {
                self.change_mod_setting(i, |item| match item.value {
                    Some(mod_settings::Value::Bool(b)) => Some(mod_settings::Value::Bool(!b)),
                    _ => None,
                });
            }
            Action::ModSetStep(i, dir) => {
                self.change_mod_setting(i, |item| match &item.kind {
                    mod_settings::Kind::Choice { options } => mod_settings::step_choice(options, item.value.as_ref(), dir),
                    _ => None,
                });
            }
            Action::ModSetSlider(i, x) => {
                let id = self.mod_selected.clone().unwrap_or_default();
                let item = mod_settings::items(&id).and_then(|v| v.get(i).cloned());
                if let Some(item) = item {
                    mod_settings::set(&id, i, mod_settings::Value::Number(x as f64));
                    // Controls that reload the mods wait for the slider to be let go.
                    if !item.reload {
                        mod_settings::notify(&id, i, mod_settings::Input::Changed);
                    }
                }
                self.refresh_mod_settings();
            }
            Action::ModSetSliderDone(i) => {
                let id = self.mod_selected.clone().unwrap_or_default();
                let item = mod_settings::items(&id).and_then(|v| v.get(i).cloned());
                if item.is_some_and(|it| it.reload) {
                    mod_settings::notify(&id, i, mod_settings::Input::Changed);
                }
            }
            Action::ModSetPress(i) => {
                if let Some(id) = self.mod_selected.clone() {
                    mod_settings::notify(&id, i, mod_settings::Input::Pressed);
                }
            }
            Action::OrderPress(row, y) => {
                let at = self.order_page * ORDER_ROWS + row;
                if self.mods.as_ref().is_some_and(|m| at < m.bind().order().len()) {
                    self.order_drag = Some(OrderDrag { from: at, to: at, start_y: y, moved: false });
                }
                self.refresh_mod_order();
            }
            Action::OrderMove(_, y) => {
                let n = self.mods.as_ref().map_or(0, |m| m.bind().order().len());
                let pitch = self.order_row_pitch();
                if let Some(d) = self.order_drag.as_mut() {
                    let dy = y - d.start_y;
                    if dy.abs() > DRAG_SLOP {
                        d.moved = true;
                    }
                    if d.moved && n > 0 {
                        // Whole rows dragged past, clamped to the list.
                        let rows = (dy / pitch).round() as i64;
                        d.to = (d.from as i64 + rows).clamp(0, n as i64 - 1) as usize;
                    }
                }
                self.refresh_mod_order();
            }
            Action::OrderRelease(..) => {
                if let Some(d) = self.order_drag.take() {
                    if d.moved {
                        if d.to != d.from {
                            if let Some(m) = self.mods.as_mut() {
                                m.bind_mut().move_mod(d.from, d.to);
                            }
                        }
                    } else {
                        let id = self.mods.as_ref().and_then(|m| m.bind().order().get(d.from).cloned());
                        if id.is_some() {
                            self.mod_selected = id;
                        }
                        self.refresh_mods();
                    }
                }
                self.order_drawn.clear();
                self.refresh_mod_order();
            }
            Action::OrderPage(dir) => {
                let n = self.mods.as_ref().map_or(0, |m| m.bind().order().len());
                let pages = n.div_ceil(ORDER_ROWS).max(1);
                self.order_page = (self.order_page as i32 + dir).rem_euclid(pages as i32) as usize;
                self.refresh_mod_order();
            }
            Action::FeatureToggle(k) => {
                if let (Some(m), Some(id)) = (self.mods.as_mut(), self.mod_selected.clone()) {
                    let info = m.bind().features_of(&id);
                    if let Some(f) = info.get(k) {
                        let (feature, on) = (f.feature, f.on);
                        m.bind_mut().set_feature(&id, feature, !on);
                    }
                }
                self.refresh_mod_order();
            }
            Action::ModReload => {
                if let Some(m) = self.mods.as_mut() {
                    m.bind_mut().reload_all();
                }
                self.refresh_mods();
            }
            Action::Quit => self.base().get_tree().quit(),
            Action::PickRow(row) => {
                if let Some(&i) = self.view.get(self.page * ROWS + row) {
                    self.session_mut().request_map(i);
                }
                self.refresh();
            }
            Action::Page(dir) => {
                let pages = self.pages();
                self.page = (self.page as i32 + dir).rem_euclid(pages as i32) as usize;
                self.refresh();
            }
            Action::PickDifficulty(n) => {
                let next = self.session.as_ref().and_then(|s| s.bind().song()).and_then(|song| {
                    let song = song.bind();
                    let (cur, _) = song.difficulty_position();
                    let pick = *same_characteristic(song.difficulties(), cur).get(n)?;
                    (pick != cur).then_some(pick)
                });
                if let Some(next) = next {
                    let _ = self.session_mut().select_difficulty(next);
                }
                self.refresh();
            }
            Action::Characteristic(dir) => {
                let next = self.session.as_ref().and_then(|s| s.bind().song()).and_then(|song| {
                    let song = song.bind();
                    let (cur, n) = song.difficulty_position();
                    (n > 0).then(|| step_characteristic(song.difficulties(), cur, dir))
                });
                if let Some(next) = next {
                    let _ = self.session_mut().select_difficulty(next);
                }
                self.refresh();
            }
            Action::Sort(dir) => {
                self.view_opts.sort = self.view_opts.sort.step(dir);
                self.rebuild_view();
                self.show_selected_page();
                self.refresh();
            }
            Action::FavoritesOnly => {
                self.view_opts.favorites_only = !self.view_opts.favorites_only;
                self.page = 0;
                self.rebuild_view();
                self.refresh();
            }
            Action::Favorite => {
                let song = self.session.as_ref().and_then(|s| s.bind().song());
                let hash = song.and_then(|s| s.bind().level_hash().map(str::to_string));
                if let Some(h) = hash {
                    self.session_mut().library_mut().toggle_favorite(&h);
                    // The library generation changes: the list follows next frame.
                }
            }
            Action::OpenKeyboard(target) => {
                // One keyboard at a time: the other search box's closes without searching.
                self.close_keyboard();
                self.keyboard_text = match target {
                    KeyboardTarget::Library => self.view_opts.query.clone(),
                    KeyboardTarget::Online => self.browser.as_ref().map_or(String::new(), |b| b.search_text().to_string()),
                    KeyboardTarget::ModRepo => String::new(),
                    KeyboardTarget::ModSearch => self.browse_query.clone(),
                };
                self.keyboard_target = Some(target);
                // The middle panel's keyboard types a song search or a mod's GitHub repo.
                if let Some(ui) = self.ui.as_mut() {
                    let (title, done) = match target {
                        KeyboardTarget::Library => ("Search your songs", "Search"),
                        KeyboardTarget::Online => ("Search BeatSaver", "Search"),
                        KeyboardTarget::ModRepo => ("GitHub owner/repo", "Install"),
                        KeyboardTarget::ModSearch => ("Search mods", "Search"),
                    };
                    for (_, kb) in ui.keyboards.iter_mut().filter(|(p, _)| *p == target.panel()) {
                        kb.title.set_text(title);
                        kb.done.set_text(done);
                    }
                }
                if let Some(t) = self.tunes.as_mut() {
                    t.restart();
                }
                self.show(target.panel(), Screen::Keyboard);
            }
            Action::Key(k) => {
                if keyboard::apply(&mut self.keyboard_text, k) {
                    self.refresh();
                }
                if matches!(k, KbKey::Done | KbKey::Cancel) {
                    let target = self.keyboard_target.take();
                    if k == KbKey::Done {
                        let text = self.keyboard_text.trim().to_string();
                        match target {
                            Some(KeyboardTarget::Library) => {
                                self.view_opts.query = text;
                                self.page = 0;
                                self.rebuild_view();
                            }
                            Some(KeyboardTarget::Online) => {
                                if let Some(b) = self.browser.as_mut() {
                                    b.set_search_text(&text);
                                }
                            }
                            Some(KeyboardTarget::ModRepo) => {
                                if let (Some(m), false) = (self.mods.as_mut(), text.is_empty()) {
                                    m.bind_mut().install(&text);
                                }
                            }
                            Some(KeyboardTarget::ModSearch) => {
                                self.browse_query = text;
                                self.browse_page = 0;
                                self.browse_selected = None;
                            }
                            None => {}
                        }
                    }
                    match target {
                        // Back to the Mods screen it came from.
                        Some(KeyboardTarget::ModRepo) => self.show(MAIN, Screen::Mods),
                        Some(KeyboardTarget::ModSearch) => self.show(MAIN, Screen::ModBrowse),
                        Some(t) => self.show(t.panel(), Screen::home(t.panel())),
                        None => {}
                    }
                }
            }
            Action::Browser(b) => {
                let play = match (self.browser.as_mut(), self.session.as_mut()) {
                    (Some(browser), Some(session)) => browser.handle(b, session),
                    _ => None,
                };
                if let Some(i) = play {
                    // A downloaded map: picked in the song list, with the list cleared to show it.
                    if self.keyboard_target == Some(KeyboardTarget::Library) {
                        self.close_keyboard();
                    }
                    if let Some(b) = self.browser.as_mut() {
                        b.stop_preview();
                    }
                    self.focus = MAIN;
                    self.session_mut().request_map(i);
                    self.view_opts.query.clear();
                    self.view_opts.favorites_only = false;
                    self.page = 0;
                    self.rebuild_view();
                    self.show_selected_page();
                    self.refresh();
                }
            }
            Action::Play => {
                if self.session.as_ref().is_some_and(|s| s.bind().selected_map().is_some()) {
                    self.session_mut().start();
                }
            }
            Action::AskDelete => {
                let deletable = self.session.as_ref().is_some_and(|s| {
                    let s = s.bind();
                    s.selected_map().is_some_and(|i| s.can_delete(i))
                });
                if deletable {
                    self.close_keyboard();
                    self.show(MAIN, Screen::ConfirmDelete);
                }
            }
            Action::Delete => {
                let selected = self.session.as_ref().and_then(|s| s.bind().selected_map());
                if let Some(i) = selected {
                    if let Err(e) = self.session_mut().delete_map(i) {
                        godot_warn!("[Menu] delete failed: {e}");
                    }
                }
                self.rebuild_view();
                self.show(MAIN, Screen::Solo);
            }
            Action::Adjust(field, dir) => {
                field.adjust(&mut self.settings, dir);
                self.settings_changed();
                if field == Field::HitSound {
                    self.preview_slash();
                }
            }
            Action::SetNumber(field, v) => {
                field.set_number(&mut self.settings, v);
                self.settings_changed();
            }
            Action::PickColor(side) => {
                self.picking = side.min(1);
                self.hsv = rgb_to_hsv(self.settings.scheme_colors()[self.picking]);
                self.show(LEFT, Screen::ColorPick);
            }
            Action::SetColor(rgb) => {
                self.hsv = rgb_to_hsv(rgb);
                self.settings.set_custom_color(self.picking, rgb);
                self.settings_changed();
            }
            Action::SetHsv(k, v) => {
                self.hsv[k.min(2)] = v.clamp(0.0, 1.0);
                self.settings.set_custom_color(self.picking, hsv_to_rgb(self.hsv));
                self.settings_changed();
            }
            Action::Tab(t) => {
                self.tab = t;
                self.refresh();
            }
            Action::MeasureHeight => {
                let eye = self.camera.as_ref().map_or(1.7, |c| c.get_global_position().y - self.base().get_global_position().y);
                let h = height_from_eyes(eye).clamp(HEIGHT_RANGE.0, HEIGHT_RANGE.1);
                godot_print!("[Menu] measured eye height {eye:.2} m -> player height {h:.2} m");
                self.settings.player_height = h;
                self.settings_changed();
            }
            Action::Recenter => {
                self.base().get_tree().call_group(crate::main_scene::RECENTER_REQUEST_GROUP, "request_recenter", &[]);
            }
            Action::Tap(at) => {
                let off = self.calibration.tap(at);
                godot_print!("[Menu] calibration tap {:+.0} ms", off * 1000.0);
            }
            Action::UseCalibration => {
                if let Some(ms) = self.calibration.result_ms() {
                    self.settings.audio_latency_ms = ms.round();
                    self.settings.sanitize();
                    self.settings_changed();
                    self.show(LEFT, Screen::Settings);
                }
            }
            Action::Resume => self.session_mut().resume(),
            Action::Respawn => self.session_mut().respawn(),
            Action::Restart => self.session_mut().restart(),
            Action::QuitToMenu | Action::ResultsSongs => self.session_mut().quit_to_menu(),
        }
    }

    /// The menu sound for an action: lush triad bloom for Play, warm descending fifth for Back /
    /// Cancel, airy shimmer for tabs & toggles, glassy pluck for regular presses, light pitched
    /// mallet per key, tiny tick per slider step, nothing for calibration taps.
    fn play_sound(&mut self, a: Action) {
        let player = match a {
            Action::Tap(_) | Action::SetHsv(..) => None,
            Action::SetNumber(..) => self.hover.as_mut(),
            Action::Key(KbKey::Cancel) | Action::Back(_) | Action::QuitToMenu | Action::AskDelete => self.back_sound.as_mut(),
            Action::Key(_) => {
                // LCG step; the top 24 bits give r in [0, 1) for a +-6% pitch spread.
                self.key_seed = self.key_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let r = (self.key_seed >> 8) as f32 / (1u32 << 24) as f32;
                if let Some(k) = self.key_click.as_mut() {
                    k.set_pitch_scale(0.94 + 0.12 * r);
                }
                self.key_click.as_mut()
            }
            Action::Tab(_) | Action::FavoritesOnly | Action::Favorite | Action::ModToggle | Action::ModSetToggle(_) | Action::FeatureToggle(_) => {
                self.tab_sound.as_mut()
            }
            Action::OrderPress(..) | Action::OrderMove(..) => None,
            Action::Play => self.confirm.as_mut(),
            _ => self.click.as_mut(),
        };
        if let Some(p) = player {
            p.play();
        }
    }

    /// `--ui-script` `shot <name>`: the window as `user://screens/<name>.png`.
    fn screenshot(&self, name: &str) {
        let image = self.base().get_viewport().and_then(|v| v.get_texture()).and_then(|t| t.get_image());
        let Some(image) = image else { return };
        godot::classes::DirAccess::make_dir_recursive_absolute("user://screens");
        let path = format!("user://screens/{name}.png");
        let err = image.save_png(&path);
        godot_print!("[UiScript] shot {} ({err:?})", crate::map_library::globalize(&path));
        // And the menu panels themselves, full size, for checking layouts.
        for (k, suffix) in [(MAIN, "panel"), (LEFT, "left"), (RIGHT, "right")] {
            if let Some(panel) = self.panels.get(k).filter(|p| p.is_visible()).and_then(VrPanel::image) {
                panel.save_png(&format!("user://screens/{name}_{suffix}.png"));
            }
        }
    }

    /// A setting changed: apply it, save it (outside test runs), redraw.
    fn settings_changed(&mut self) {
        self.apply_settings();
        // Test runs (demo, scripted) never touch the player's saved settings.
        if !self.demo && self.script.is_none() {
            if let Err(e) = settings_store::save(&self.settings) {
                godot_warn!("[Menu] settings not saved: {e}");
            }
        }
        self.refresh();
    }

    /// Play a cut in the chosen slash style (each press a different take).
    fn preview_slash(&mut self) {
        let style = self.settings.hit_style;
        self.slash_take = self.slash_take.wrapping_add(1);
        let stream = audio::wav_f32(&crate::hit_styles::slash(style, self.slash_take));
        if self.slash_preview.is_none() {
            let mut p = AudioStreamPlayer::new_alloc();
            p.set_bus(audio::SFX_BUS);
            self.base_mut().add_child(&p);
            self.slash_preview = Some(p);
        }
        if let Some(p) = self.slash_preview.as_mut() {
            p.set_stream(&stream);
            p.play();
        }
    }

    /// Push the settings out to everything they affect.
    fn apply_settings(&mut self) {
        let s = self.settings.clone();
        audio::apply_volumes(&s);
        if let Some(session) = self.session.as_mut() {
            session.bind_mut().apply_settings(&s);
        }
        crate::graphics::apply(&self.base().clone().upcast(), s.graphics);
        if let Some(mut boot) = self.base().try_get_node_as::<XrBoot>("/root/XRBoot") {
            boot.bind_mut().set_render_scale(s.render_scale);
        }
        // The session's colours: the settings', a mod's, or the playing map's own.
        let colors = match self.session.as_ref() {
            Some(session) => session.bind().hand_colors(),
            None => crate::mods::hand_colors(&s),
        };
        for panel in self.panels.iter_mut() {
            panel.set_accent_colors(colors[0], colors[1]);
        }
        for (k, hand) in [self.left_hand.clone(), self.right_hand.clone()].into_iter().enumerate() {
            let Some(mut hand) = hand else { continue };
            let mut h = hand.bind_mut();
            h.set_haptics(s.haptics);
            h.set_accent(colors[k]);
            h.set_saber_offset(s.saber_forward_cm / 100.0, s.saber_up_cm / 100.0, s.saber_pitch_deg, s.saber_yaw_deg);
            if let Some(mut saber) = h.saber() {
                let mut sb = saber.bind_mut();
                sb.set_style(s.saber_style);
                sb.set_saber_color(colors[k]);
            }
            drop(h);
            if let Some(p) = self.pointers.get_mut(k) {
                p.set_color(colors[k]);
            }
        }
    }

    /// Solo's page count (at least one).
    fn pages(&self) -> usize {
        self.view.len().div_ceil(ROWS).max(1)
    }

    // ---- building ----

    /// Queue `a` whenever `b` is pressed.
    fn on(&self, b: &Gd<Button>, a: Action) {
        let q = self.queue.clone();
        b.signals().pressed().connect(move || q.borrow_mut().push(a));
    }

    /// Build the built-in screens on the three big panels and the results strip.
    fn build_ui(&mut self) {
        let mut main_root = self.panels[MAIN].content.clone();
        let mut left_root = self.panels[LEFT].content.clone();
        let mut right_root = self.panels[RIGHT].content.clone();
        let mut screens = Vec::new();
        let mut fields = Vec::new();
        // A new full-panel screen on `root`, registered for `sync_screens`; returns its column.
        let mut screen = |root: &mut Gd<Control>, panel: usize, s: Screen| {
            let mut c = Control::new_alloc();
            root.add_child(&c);
            c.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
            let v = w::backdrop(&mut c);
            screens.push((panel, s, c));
            v
        };

        // ---- middle: Solo, the local library ----
        let mut v = screen(&mut main_root, MAIN, Screen::Solo);
        // The name across the top, and Quit.
        let mut head = w::hbox();
        let mut logo = w::hbox();
        logo.add_theme_constant_override("separation", 0);
        add(&mut logo, &w::title("FOSS", 54, ACCENT));
        add(&mut logo, &w::title("ABER", 54, w::ACCENT_2));
        add(&mut head, &logo);
        add(&mut head, &w::expand_h(Control::new_alloc()));
        let mut mods_button = w::button("Mods");
        mods_button.set_custom_minimum_size(Vector2::new(130.0, w::ROW_H));
        self.on(&mods_button, Action::Open(Screen::Mods));
        add(&mut head, &mods_button);
        let mut quit = w::button("Quit");
        quit.set_custom_minimum_size(Vector2::new(130.0, w::ROW_H));
        self.on(&quit, Action::Quit);
        add(&mut head, &quit);
        add(&mut v, &head);
        let mut tools = w::hbox();
        let mut search = w::expand_h(w::button(""));
        search.set_text_alignment(HorizontalAlignment::LEFT);
        search.set_clip_text(true);
        self.on(&search, Action::OpenKeyboard(KeyboardTarget::Library));
        add(&mut tools, &search);
        let sort = w::stepper("Sort", 70.0, 190.0);
        self.on(&sort.less, Action::Sort(-1));
        self.on(&sort.more, Action::Sort(1));
        add(&mut tools, &sort.row);
        let mut favorites_only = w::button("★ only");
        favorites_only.set_toggle_mode(true);
        favorites_only.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&favorites_only, Action::FavoritesOnly);
        add(&mut tools, &favorites_only);
        add(&mut v, &tools);
        let mut body = w::hbox();
        body.set_v_size_flags(SizeFlags::EXPAND_FILL);
        let mut list = w::vbox();
        list.set_custom_minimum_size(Vector2::new(460.0, 0.0));
        let mut rows = Vec::new();
        for r in 0..ROWS {
            let row = w::card_row(26, 26.0);
            let mut b = row.button.clone();
            b.set_custom_minimum_size(Vector2::new(460.0, 58.0));
            self.on(&b, Action::PickRow(r));
            add(&mut list, &b);
            rows.push(row);
        }
        add(&mut list, &w::spacer());
        let mut pager = w::hbox();
        let prev = w::button("‹");
        self.on(&prev, Action::Page(-1));
        add(&mut pager, &prev);
        let page_label = w::expand_h(w::centered(w::label("", 24, DIM)));
        add(&mut pager, &page_label);
        let next = w::button("›");
        self.on(&next, Action::Page(1));
        add(&mut pager, &next);
        add(&mut list, &pager);
        add(&mut body, &list);
        let mut detail = w::expand_h(w::vbox());
        let mut top = w::hbox();
        let mut cover = TextureRect::new_alloc();
        cover.set_expand_mode(ExpandMode::IGNORE_SIZE);
        cover.set_stretch_mode(StretchMode::KEEP_ASPECT_CENTERED);
        cover.set_custom_minimum_size(Vector2::new(200.0, 200.0));
        add(&mut top, &cover);
        // The details, with the characteristic stepper under them (only shown for songs with more
        // than one).
        let mut about = w::expand_h(w::vbox());
        let details = w::wrapped("", 26, TEXT);
        add(&mut about, &details);
        let chars = w::compact_stepper(196.0);
        self.on(&chars.less, Action::Characteristic(-1));
        self.on(&chars.more, Action::Characteristic(1));
        add(&mut about, &chars.row);
        add(&mut top, &about);
        add(&mut detail, &top);
        // A face per difficulty, then the picked one's name.
        let mut faces_row = w::hbox();
        faces_row.add_theme_constant_override("separation", 8);
        let mut diff_faces = Vec::new();
        for n in 0..5 {
            let face = w::face_button(w::ROW_H);
            self.on(&face, Action::PickDifficulty(n));
            add(&mut faces_row, &face);
            diff_faces.push(face);
        }
        let mut difficulty = w::expand_h(w::title("", 36, TEXT));
        difficulty.set_vertical_alignment(godot::global::VerticalAlignment::CENTER);
        add(&mut faces_row, &difficulty);
        add(&mut detail, &faces_row);
        let best = w::wrapped("", 24, TEXT);
        add(&mut detail, &best);
        let mods_line = w::wrapped("", 24, DIM);
        add(&mut detail, &mods_line);
        add(&mut detail, &w::spacer());
        let mut actions = w::hbox();
        let mut favorite = w::button("☆");
        favorite.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        favorite.add_theme_font_size_override("font_size", 40);
        self.on(&favorite, Action::Favorite);
        add(&mut actions, &favorite);
        let mut delete = w::button("");
        delete.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        if let Some(icon) = w::trash_icon(40) {
            delete.set_button_icon(&icon);
        }
        delete.set_icon_alignment(HorizontalAlignment::CENTER);
        self.on(&delete, Action::AskDelete);
        add(&mut actions, &delete);
        // The modifiers are a tab on the left panel: this just turns to it.
        let mods = w::button("‹ Modifiers");
        self.on(&mods, Action::Tab(MODIFIERS_TAB));
        add(&mut actions, &mods);
        let mut practice = w::button("Practice");
        practice.set_toggle_mode(true);
        practice.set_custom_minimum_size(Vector2::new(170.0, w::ROW_H));
        self.on(&practice, Action::Adjust(Field::PracticeMode, 1));
        add(&mut actions, &practice);
        let mut play = w::expand_h(w::primary_button("Play"));
        play.add_theme_font_size_override("font_size", 40);
        self.on(&play, Action::Play);
        add(&mut actions, &play);
        add(&mut detail, &actions);
        add(&mut body, &detail);
        add(&mut v, &body);

        // ---- right: the song browser, its filters, and the switch that takes it online ----
        let mut v = screen(&mut right_root, RIGHT, Screen::Online);
        add(&mut v, &w::title("Get more songs", 44, ACCENT));
        add(&mut v, &w::spacer());
        let mut col = w::vbox();
        col.set_custom_minimum_size(Vector2::new(520.0, 0.0));
        let mut go = w::primary_button("Browse BeatSaver");
        go.set_custom_minimum_size(Vector2::new(0.0, 84.0));
        go.add_theme_font_size_override("font_size", 36);
        self.on(&go, Action::Open(Screen::Browser));
        add(&mut col, &go);
        add(&mut v, &centered_column(col));
        add(&mut v, &w::spacer());
        let mut v = screen(&mut right_root, RIGHT, Screen::Browser);
        let mut f = screen(&mut right_root, RIGHT, Screen::Filters);
        {
            // The browser builds its own widgets; it gets a queueing `on` like `Self::on`.
            let q = self.queue.clone();
            let on = move |b: &Gd<Button>, a: Action| {
                let q = q.clone();
                b.signals().pressed().connect(move || q.borrow_mut().push(a));
            };
            if let Some(browser) = self.browser.as_mut() {
                browser.build(&mut v, &mut f, &on);
            }
        }

        // Keyboards, over the search box they type into.
        let mut keyboards = Vec::new();
        for (panel, title) in [(MAIN, "Search your songs"), (RIGHT, "Search BeatSaver")] {
            let root = if panel == MAIN { &mut main_root } else { &mut right_root };
            let mut v = screen(root, panel, Screen::Keyboard);
            let q = self.queue.clone();
            let mut kb = keyboard::build(&mut v, &mut |b, k| {
                let q = q.clone();
                b.signals().pressed().connect(move || q.borrow_mut().push(Action::Key(k)));
            });
            kb.title.set_text(title);
            keyboards.push((panel, kb));
        }

        // ---- left: settings, with the modifiers as the first tab ----
        let mut v = screen(&mut left_root, LEFT, Screen::Settings);
        let mut head = w::hbox();
        add(&mut head, &w::title("Settings", 44, ACCENT));
        add(&mut head, &w::expand_h(Control::new_alloc()));
        let mut tab_buttons = Vec::new();
        for (t, name) in TAB_NAMES.into_iter().enumerate() {
            let mut b = w::button(name);
            b.set_custom_minimum_size(Vector2::new(140.0, w::ROW_H));
            b.set_toggle_mode(true);
            self.on(&b, Action::Tab(t));
            add(&mut head, &b);
            tab_buttons.push(b);
        }
        add(&mut v, &head);
        let tab_fields: [&[Field]; 6] = [
            &Field::MODIFIERS,
            &Field::PRACTICE,
            &[Field::Height, Field::LeftHanded, Field::Njs],
            &[Field::Colors, Field::MapColors, Field::SaberStyle, Field::SaberForward, Field::SaberUp, Field::SaberPitch, Field::SaberYaw, Field::Haptics],
            &[Field::MasterVolume, Field::MusicVolume, Field::SfxVolume, Field::HitSound, Field::Latency],
            &[Field::RaveLights, Field::ReduceFlashing, Field::CalmDebris, Field::Graphics, Field::Resolution],
        ];
        let mut tabs = Vec::new();
        let mut mods_total = None;
        let mut sliders = Vec::new();
        let mut swatches = Vec::new();
        for (t, list) in tab_fields.into_iter().enumerate() {
            let mut tab = w::vbox();
            tab.set_v_size_flags(SizeFlags::EXPAND_FILL);
            for &f in list {
                if let Some(range) = f.slider() {
                    let row = w::slider(f.label(), 440.0, range);
                    let q = self.queue.clone();
                    row.slider.signals().value_changed().connect(move |v: f64| q.borrow_mut().push(Action::SetNumber(f, v as f32)));
                    add(&mut tab, &row.row);
                    fields.push((f, row.value));
                    sliders.push((f, row.slider));
                    continue;
                }
                // The colour scheme leaves room for its two colours beside it: tap one to pick
                // your own.
                let value_width = if f == Field::Colors { 250.0 } else { 420.0 };
                let mut row = w::stepper(f.label(), 440.0, value_width);
                self.on(&row.less, Action::Adjust(f, -1));
                self.on(&row.more, Action::Adjust(f, 1));
                if f == Field::Colors {
                    for side in 0..2 {
                        let sw = w::swatch(Vector2::new(70.0, w::ROW_H));
                        self.on(&sw, Action::PickColor(side));
                        row.row.add_child(&sw);
                        swatches.push(sw);
                    }
                }
                add(&mut tab, &row.row);
                fields.push((f, row.value));
                if f == Field::Height {
                    let mut line = w::hbox();
                    let b = w::button("Measure my height");
                    self.on(&b, Action::MeasureHeight);
                    add(&mut line, &b);
                    if self.is_xr {
                        let b = w::button("Recenter view");
                        self.on(&b, Action::Recenter);
                        add(&mut line, &b);
                    }
                    add(&mut tab, &line);
                }
            }
            if t == MODIFIERS_TAB {
                let total = w::wrapped("", 28, TEXT);
                add(&mut tab, &total);
                mods_total = Some(total);
                add(&mut v, &tab);
                tabs.push(tab.upcast::<Control>());
                continue;
            }
            if t == AUDIO_TAB {
                let b = w::button("Calibrate latency…");
                self.on(&b, Action::Open(Screen::Calibrate));
                add(&mut tab, &b);
            }
            add(&mut v, &tab);
            tabs.push(tab.upcast::<Control>());
        }

        // Calibrate.
        let mut v = screen(&mut left_root, LEFT, Screen::Calibrate);
        add(&mut v, &w::title("Audio latency", 44, ACCENT));
        let mut tap = w::button("TAP");
        tap.set_v_size_flags(SizeFlags::EXPAND_FILL);
        tap.add_theme_font_size_override("font_size", 72);
        {
            let q = self.queue.clone();
            let m = self.metronome.clone();
            // On press, not release, and timed right here, so frame timing doesn't blur the taps.
            tap.signals().button_down().connect(move || {
                if let Some(at) = metronome_clock(&m) {
                    q.borrow_mut().push(Action::Tap(at));
                }
            });
        }
        add(&mut v, &tap);
        let calib_status = w::centered(w::label("", 30, TEXT));
        add(&mut v, &calib_status);
        let mut line = w::hbox();
        let back = w::expand_h(w::button("Cancel"));
        self.on(&back, Action::Back(LEFT));
        add(&mut line, &back);
        let calib_use = w::expand_h(w::button("Use this"));
        self.on(&calib_use, Action::UseCalibration);
        add(&mut line, &calib_use);
        add(&mut v, &line);

        // The colour picker: palette tiles, then hue / saturation / brightness.
        let mut v = screen(&mut left_root, LEFT, Screen::ColorPick);
        let mut head = w::hbox();
        let picker_title = w::title("", 44, ACCENT);
        add(&mut head, &picker_title);
        add(&mut head, &w::expand_h(Control::new_alloc()));
        let picker_preview = w::swatch(Vector2::new(180.0, w::ROW_H));
        add(&mut head, &picker_preview);
        let mut done = w::button("Done");
        done.set_custom_minimum_size(Vector2::new(160.0, w::ROW_H));
        self.on(&done, Action::Back(LEFT));
        add(&mut head, &done);
        add(&mut v, &head);
        let mut grid = GridContainer::new_alloc();
        grid.set_columns(12);
        grid.add_theme_constant_override("h_separation", 8);
        grid.add_theme_constant_override("v_separation", 8);
        // Rows of 12 hues at (saturation, value): vivid, pastel, deep; the last row (v < 0) is
        // a grey ramp from white down.
        for (s_, v_) in [(0.85, 1.0), (0.45, 1.0), (1.0, 0.62), (0.0, -1.0)] {
            for k in 0..12 {
                let hsv = if v_ < 0.0 { [0.0, 0.0, 1.0 - k as f32 / 13.0] } else { [k as f32 / 12.0, s_, v_] };
                let rgb = hsv_to_rgb(hsv);
                let mut tile = w::swatch(Vector2::new(90.0, 58.0));
                w::paint_swatch(&mut tile, Color::from_rgb(rgb[0], rgb[1], rgb[2]));
                self.on(&tile, Action::SetColor(rgb));
                grid.add_child(&tile);
            }
        }
        add(&mut v, &grid);
        let mut hsv_sliders = Vec::new();
        for (k, name) in ["Hue", "Saturation", "Brightness"].into_iter().enumerate() {
            let row = w::slider(name, 260.0, (0.0, 1.0, 0.005));
            let q = self.queue.clone();
            row.slider.signals().value_changed().connect(move |x: f64| q.borrow_mut().push(Action::SetHsv(k, x as f32)));
            add(&mut v, &row.row);
            hsv_sliders.push((row.slider, row.value));
        }

        // ---- middle: "delete this song?" ----
        let mut v = screen(&mut main_root, MAIN, Screen::ConfirmDelete);
        add(&mut v, &w::spacer());
        add(&mut v, &w::centered(w::title("Delete this song?", 64, ACCENT)));
        let mut confirm_name = w::centered(w::wrapped("", 32, TEXT));
        confirm_name.set_horizontal_alignment(HorizontalAlignment::CENTER);
        add(&mut v, &confirm_name);
        add(&mut v, &w::spacer());
        let mut col = w::vbox();
        col.set_custom_minimum_size(Vector2::new(520.0, 0.0));
        let mut yes = w::button("Delete");
        let mut red = w::blade(Color::from_rgba(0.42, 0.08, 0.14, 0.72), w::CUT, Some(Color::from_rgba(1.0, 0.42, 0.48, 0.90)), 2);
        red.set_content_margin(godot::builtin::Side::TOP, 4.0);
        red.set_content_margin(godot::builtin::Side::BOTTOM, 4.0);
        yes.add_theme_stylebox_override("normal", &red);
        let mut red_hover = w::blade(Color::from_rgba(0.62, 0.12, 0.20, 0.88), w::CUT, Some(Color::WHITE), 3);
        red_hover.set_shadow_color(Color::from_rgba(1.0, 0.35, 0.42, 0.38));
        red_hover.set_shadow_size(10);
        red_hover.set_content_margin(godot::builtin::Side::TOP, 4.0);
        red_hover.set_content_margin(godot::builtin::Side::BOTTOM, 4.0);
        yes.add_theme_stylebox_override("hover", &red_hover);
        self.on(&yes, Action::Delete);
        add(&mut col, &yes);
        let no = w::button("Cancel");
        self.on(&no, Action::Back(MAIN));
        add(&mut col, &no);
        add(&mut v, &centered_column(col));
        add(&mut v, &w::spacer());

        // ---- middle again: the pause menu ----
        let mut v = screen(&mut main_root, MAIN, Screen::Pause);
        add(&mut v, &w::spacer());
        add(&mut v, &w::centered(w::title("Paused", 80, ACCENT)));
        let pause_info = w::centered(w::label("", 28, DIM));
        add(&mut v, &pause_info);
        add(&mut v, &w::spacer());
        let mut col = w::vbox();
        col.set_custom_minimum_size(Vector2::new(520.0, 0.0));
        let mut respawn = None;
        for (text, a) in [
            ("Resume", Action::Resume),
            ("Last checkpoint", Action::Respawn),
            ("Restart", Action::Restart),
            ("Quit to menu", Action::QuitToMenu),
        ] {
            let b = w::button(text);
            self.on(&b, a);
            add(&mut col, &b);
            if a == Action::Respawn {
                respawn = Some(b);
            }
        }
        add(&mut v, &centered_column(col));
        add(&mut v, &w::spacer());

        // Results buttons: primary glowing Retry + clean secondary Pick another song.
        let mut strip = self.panels[RESULTS].content.clone();
        let mut v = w::backdrop(&mut strip);
        let mut line = w::hbox();
        line.set_v_size_flags(SizeFlags::EXPAND_FILL);
        let mut retry = w::expand_h(w::primary_button("Retry"));
        retry.set_v_size_flags(SizeFlags::EXPAND_FILL);
        self.on(&retry, Action::Restart);
        add(&mut line, &retry);
        let mut songs = w::expand_h(w::button("Pick another song"));
        songs.set_v_size_flags(SizeFlags::EXPAND_FILL);
        self.on(&songs, Action::ResultsSongs);
        add(&mut line, &songs);
        add(&mut v, &line);

        self.ui = Some(Ui {
            screens,
            rows,
            page_label,
            search,
            sort: sort.value,
            favorites_only,
            favorite,
            cover,
            details,
            characteristic: chars.value,
            characteristic_row: chars.row.upcast(),
            difficulty,
            diff_faces,
            best,
            mods_line,
            play,
            practice,
            respawn: respawn.expect("pause menu"),
            fields,
            sliders,
            swatches,
            picker_title,
            picker_preview,
            hsv_sliders,
            delete,
            confirm_name,
            tabs,
            tab_buttons,
            mods_total: mods_total.expect("modifiers tab"),
            calib_status,
            calib_use,
            pause_info,
            keyboards,
        });
        self.sync_screens();
    }

    // ---- refreshing ----

    /// Redraw the built-in screens from the settings, the session and the library.
    fn refresh(&mut self) {
        let Some(session) = self.session.clone() else { return };
        let s = self.settings.clone();
        let page = self.page;
        let tab = self.tab;
        let selected = session.bind().selected_map();
        let new_cover = selected != self.shown_map;
        self.shown_map = selected;
        let pages = self.pages();
        let scale_pending = self
            .base()
            .try_get_node_as::<XrBoot>("/root/XRBoot")
            .is_some_and(|b| b.bind().render_scale_pending(s.render_scale));
        let Some(ui) = self.ui.as_mut() else { return };
        let sess = session.bind();

        let song_length = sess.song().map_or(0.0, |s| s.bind().length());
        for (f, label) in ui.fields.iter_mut() {
            let text = match f {
                Field::StartAt if song_length > 0.0 => clock(s.start_frac as f64 * song_length),
                Field::StartAt => "—".to_string(),
                // The eye buffers are sized at launch; a new scale shows after a restart.
                Field::Resolution if scale_pending => format!("{} · restart", f.value(&s)),
                _ => f.value(&s),
            };
            label.set_text(&text);
        }
        ui.practice.set_pressed_no_signal(s.practice_mode);
        ui.respawn.set_visible(sess.is_practice_run());
        for (f, slider) in ui.sliders.iter_mut() {
            slider.set_value_no_signal(f.number(&s) as f64);
        }
        let scheme = s.scheme_colors();
        for (sw, c) in ui.swatches.iter_mut().zip(scheme) {
            w::paint_swatch(sw, Color::from_rgb(c[0], c[1], c[2]));
        }
        let picked = scheme[self.picking.min(1)];
        w::paint_swatch(&mut ui.picker_preview, Color::from_rgb(picked[0], picked[1], picked[2]));
        ui.picker_title.set_text(if self.picking == 0 { "Left colour" } else { "Right colour" });
        for (k, (slider, label)) in ui.hsv_sliders.iter_mut().enumerate() {
            slider.set_value_no_signal(self.hsv[k] as f64);
            // Hue in degrees, the others in percent.
            let text = if k == 0 { format!("{:.0}°", self.hsv[k] * 360.0) } else { format!("{:.0}%", self.hsv[k] * 100.0) };
            label.set_text(&text);
        }
        ui.mods_total.set_text(&format!("Score multiplier ×{:.2}\n{}", s.modifiers.multiplier(), s.modifiers.summary()));
        for (k, (t, b)) in ui.tabs.iter_mut().zip(ui.tab_buttons.iter_mut()).enumerate() {
            t.set_visible(k == tab);
            b.set_pressed_no_signal(k == tab);
        }

        // Solo.
        let entries = sess.library().entries();
        let lib = sess.library().library();
        let loading = sess.loading_map();
        let opts = &self.view_opts;
        let search_text = if opts.query.is_empty() { "Search…".to_string() } else { format!("Search:  {}", opts.query) };
        ui.search.set_text(&search_text);
        ui.sort.set_text(opts.sort.label());
        ui.favorites_only.set_pressed_no_signal(opts.favorites_only);
        let indexing = sess.library().indexing();
        let count = if self.view.len() == entries.len() {
            format!("{} song{}", self.view.len(), if self.view.len() == 1 { "" } else { "s" })
        } else {
            format!("{} of {} songs", self.view.len(), entries.len())
        };
        let busy = if indexing > 0 { format!("  ·  reading {indexing}…") } else { String::new() };
        ui.page_label.set_text(&format!("{count}  ·  page {}/{}{busy}", page + 1, pages));
        for (r, row) in ui.rows.iter_mut().enumerate() {
            // (library index, entry) for this row, if the page reaches it.
            let row_entry = self.view.get(page * ROWS + r).and_then(|&i| Some((i, entries.get(i)?)));
            match row_entry {
                Some((i, e)) => {
                    let mark = if Some(i) == loading { "… " } else if Some(i) == selected { "▸ " } else { "" };
                    let star = if e.hash().is_some_and(|h| lib.is_favorite(h)) { "★ " } else { "" };
                    let text = match e.ok() {
                        Some(m) => format!("{mark}{star}{} — {}", m.title(), m.song_author),
                        None if e.error().is_some() => format!("{mark}⚠ {}", e.title()),
                        None => format!("{mark}{}", e.title()),
                    };
                    row.label.set_text(&text);
                    let levels = e.ok().map_or(Vec::new(), |m| w::distinct_levels(m.difficulties.iter().map(|d| d.1)));
                    w::show_faces(&mut row.faces, &levels);
                    row.button.set_visible(true);
                }
                None => row.button.set_visible(false),
            }
        }
        let song = sess.song();
        let song = song.as_ref().map(|s| s.bind());
        // Everything the details need, or None until the song has fully loaded.
        let loaded = song.as_ref().and_then(|s| Some((s.info()?, s.difficulty()?, s.beatmap()?)));
        match loaded {
            Some((info, diff, map)) => {
                let length = song.as_ref().map_or(0.0, |s| s.length());
                let njs = s.njs_override.map_or(diff.njs, f64::from);
                // The mapper's own name for the difficulty, if any.
                let label = diff.label.as_deref().filter(|l| !l.trim().is_empty());
                let custom = label.map_or(String::new(), |l| format!("  “{}”", l.trim()));
                let loading_note = if loading.is_some() { "\nloading…" } else { "" };
                let text = format!(
                    "{}\n{}\nmapped by {}\n{:.0} BPM  ·  {}  ·  NJS {}{custom}\n{} notes · {} bombs · {} walls · {:.1} NPS{loading_note}",
                    info.title(),
                    info.song_author,
                    info.mapper,
                    info.bpm,
                    minutes(length),
                    njs,
                    map.notes.len(),
                    map.bombs.len(),
                    map.walls.len(),
                    map.nps()
                );
                ui.details.set_text(&text);
                let diffs = song.as_ref().map_or(&[][..], |s| s.difficulties());
                let (di, _) = song.as_ref().map_or((0, 0), |s| s.difficulty_position());
                let chars = characteristics(diffs);
                let ci = chars.iter().position(|c| c.eq_ignore_ascii_case(&diff.characteristic)).unwrap_or(0);
                ui.characteristic.set_text(&format!("{} ({}/{})", diff.characteristic, ci + 1, chars.len()));
                ui.characteristic_row.set_visible(chars.len() > 1);
                ui.difficulty.set_text(diff.difficulty.label());
                ui.difficulty.add_theme_color_override("font_color", w::difficulty_color(diff.difficulty));
                let same = same_characteristic(diffs, di);
                for (n, face) in ui.diff_faces.iter_mut().enumerate() {
                    match same.get(n).and_then(|&i| Some((i, w::difficulty_icon(diffs[i].difficulty)?))) {
                        Some((i, icon)) => {
                            face.set_button_icon(&icon);
                            face.set_pressed_no_signal(i == di);
                            face.set_visible(true);
                        }
                        None => face.set_visible(false),
                    }
                }
                let top = sess.level_key().map_or(&[][..], |k| sess.scores().scores(&k));
                // The top three local scores, one line each.
                let best_text = if top.is_empty() {
                    "No score yet on this difficulty".to_string()
                } else {
                    let mut lines: Vec<String> = Vec::new();
                    for (k, b) in top.iter().take(3).enumerate() {
                        let fc = if b.full_combo { "  FC" } else { "" };
                        let tags = if b.modifiers.is_empty() { String::new() } else { format!("  [{}]", b.modifiers) };
                        lines.push(format!("{}.  {}  {}  {:.1}%{fc}{tags}", k + 1, group_thousands(b.score), b.rank.label(), b.fraction * 100.0));
                    }
                    lines.join("\n")
                };
                ui.best.set_text(&best_text);
                let fav = song.as_ref().and_then(|s| s.level_hash()).is_some_and(|h| lib.is_favorite(h));
                ui.favorite.set_text(if fav { "★" } else { "☆" });
                ui.favorite.set_disabled(false);
                let deletable = selected.is_some_and(|i| sess.can_delete(i));
                ui.delete.set_disabled(loading.is_some() || !deletable);
                ui.confirm_name.set_text(&format!("{}\n{}", info.title(), info.song_author));
                ui.play.set_disabled(loading.is_some());
            }
            None => {
                let msg = sess.message();
                let text = if loading.is_some() {
                    "Loading…"
                } else if !msg.is_empty() {
                    msg
                } else if entries.is_empty() {
                    "No songs yet."
                } else if self.view.is_empty() {
                    "No songs match."
                } else {
                    "Pick a song on the left."
                };
                ui.details.set_text(text);
                ui.characteristic.set_text("—");
                ui.characteristic_row.set_visible(false);
                ui.difficulty.set_text("");
                for face in ui.diff_faces.iter_mut() {
                    face.set_visible(false);
                }
                ui.best.set_text("");
                ui.favorite.set_disabled(true);
                ui.delete.set_disabled(true);
                ui.play.set_disabled(true);
            }
        }
        if !sess.message().is_empty() && loaded.is_some() {
            // A map that failed to load, while the previous one is still up.
            let best = ui.best.get_text();
            ui.best.set_text(&format!("{}\n{best}", sess.message()));
        }
        let mut mods = s.modifiers.summary();
        if s.left_handed {
            mods += "   ·   left-handed";
        }
        if s.start_frac > 0.0 && song_length > 0.0 {
            mods += &format!("   ·   from {}", clock(s.start_frac as f64 * song_length));
        }
        ui.mods_line.set_text(&mods);
        if new_cover {
            match song.as_ref().and_then(|s| s.cover_texture()) {
                Some(tex) => ui.cover.set_texture(&tex),
                None => ui.cover.set_texture(Gd::<godot::classes::Texture2D>::null_arg()),
            }
        }

        // Keyboard.
        for (_, kb) in ui.keyboards.iter_mut() {
            kb.text.set_text(&format!("{}▏", self.keyboard_text));
        }

        // Pause.
        let pause = match loaded {
            Some((info, diff, _)) => {
                let t = song.as_ref().map_or(0.0, |s| s.time().max(0.0));
                let len = song.as_ref().map_or(0.0, |s| s.length());
                format!("{}  ·  {}\n{} / {}", info.title(), diff.display_name(), clock(t), clock(len))
            }
            None => String::new(),
        };
        ui.pause_info.set_text(&pause);
    }

    // ---- the Mods screen ----

    /// Build the Mods screen on the middle panel: the installed mods, the picked one's details
    /// and its buttons.
    fn build_mods_screen(&mut self) {
        let mut root = self.panels[MAIN].content.clone();
        let mut c = Control::new_alloc();
        root.add_child(&c);
        c.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
        let mut v = w::backdrop(&mut c);

        let mut head = w::hbox();
        add(&mut head, &w::title("Mods", 54, ACCENT));
        add(&mut head, &w::expand_h(Control::new_alloc()));
        let mut reload = w::button("Reload");
        reload.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&reload, Action::ModReload);
        add(&mut head, &reload);
        let mut back = w::button("Back");
        back.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&back, Action::Back(MAIN));
        add(&mut head, &back);
        add(&mut v, &head);

        let mut body = w::hbox();
        body.set_v_size_flags(SizeFlags::EXPAND_FILL);
        let mut list = w::vbox();
        list.set_custom_minimum_size(Vector2::new(460.0, 0.0));
        let mut rows = Vec::new();
        for r in 0..ROWS {
            let mut b = w::button("");
            b.set_text_alignment(HorizontalAlignment::LEFT);
            b.set_clip_text(true);
            b.set_toggle_mode(true);
            b.set_custom_minimum_size(Vector2::new(460.0, 58.0));
            b.add_theme_font_size_override("font_size", 26);
            self.on(&b, Action::ModRow(r));
            add(&mut list, &b);
            rows.push(b);
        }
        add(&mut list, &w::spacer());
        let mut pager = w::hbox();
        let prev = w::button("‹");
        self.on(&prev, Action::ModPage(-1));
        add(&mut pager, &prev);
        let page = w::expand_h(w::centered(w::label("", 24, DIM)));
        add(&mut pager, &page);
        let next = w::button("›");
        self.on(&next, Action::ModPage(1));
        add(&mut pager, &next);
        add(&mut list, &pager);
        add(&mut body, &list);

        let mut detail = w::expand_h(w::vbox());
        let name = w::title("", 40, TEXT);
        add(&mut detail, &name);
        let meta = w::label("", 24, DIM);
        add(&mut detail, &meta);
        let description = w::wrapped("", 26, TEXT);
        add(&mut detail, &description);
        let error = w::wrapped("", 24, Color::from_rgb(1.0, 0.45, 0.45));
        add(&mut detail, &error);
        add(&mut detail, &w::spacer());
        let mut actions = w::hbox();
        let mut delete = w::button("");
        delete.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        if let Some(icon) = w::trash_icon(40) {
            delete.set_button_icon(&icon);
        }
        delete.set_icon_alignment(HorizontalAlignment::CENTER);
        self.on(&delete, Action::ModDelete);
        add(&mut actions, &delete);
        let mut settings = w::button("Settings");
        settings.set_custom_minimum_size(Vector2::new(200.0, w::ROW_H));
        self.on(&settings, Action::ModSettings);
        add(&mut actions, &settings);
        let mut toggle = w::expand_h(w::button("On"));
        toggle.add_theme_font_size_override("font_size", 36);
        self.on(&toggle, Action::ModToggle);
        add(&mut actions, &toggle);
        add(&mut detail, &actions);
        add(&mut body, &detail);
        add(&mut v, &body);

        let mut foot = w::hbox();
        let mut browse = w::button("Browse");
        browse.set_custom_minimum_size(Vector2::new(200.0, w::ROW_H));
        self.on(&browse, Action::ModBrowse);
        add(&mut foot, &browse);
        let mut install = w::button("Install from GitHub");
        install.set_custom_minimum_size(Vector2::new(360.0, w::ROW_H));
        self.on(&install, Action::OpenKeyboard(KeyboardTarget::ModRepo));
        add(&mut foot, &install);
        let mut status = w::expand_h(w::label("", 24, DIM));
        status.set_clip_text(true);
        add(&mut foot, &status);
        add(&mut v, &foot);

        if let Some(ui) = self.ui.as_mut() {
            ui.screens.push((MAIN, Screen::Mods, c));
        }
        self.mods_ui = Some(ModsUi { rows, page, name, meta, description, error, toggle, delete, settings, status });
        self.sync_screens();
    }

    /// Redraw the Mods screen if anything on it changed.
    fn refresh_mods(&mut self) {
        let Some(host) = self.mods.clone() else { return };
        let host = host.bind();
        let entries = host.entries();
        // Nothing picked, or the picked mod is gone: pick the first.
        let still_there = |id: &String| entries.iter().any(|e| &e.manifest.id == id);
        if !self.mod_selected.as_ref().is_some_and(still_there) {
            self.mod_selected = entries.first().map(|e| e.manifest.id.clone());
        }
        let pages = entries.len().div_ceil(ROWS).max(1);
        self.mod_page = self.mod_page.min(pages - 1);
        // Everything the screen shows, as one string: redraw only when it changes.
        let entry_keys: Vec<String> = entries.iter().map(|e| format!("{}:{}:{:?}", e.manifest.id, e.enabled, e.error)).collect();
        let key = format!(
            "{}|{}|{}|{:?}|{}",
            mod_settings::layout_generation(),
            self.mod_page,
            host.status(),
            self.mod_selected,
            entry_keys.join(",")
        );
        if key == self.mods_drawn {
            return;
        }
        self.mods_drawn = key;
        let (page, selected) = (self.mod_page, self.mod_selected.clone());
        let Some(ui) = self.mods_ui.as_mut() else { return };
        for (r, b) in ui.rows.iter_mut().enumerate() {
            match entries.get(page * ROWS + r) {
                Some(e) => {
                    let mark = if e.error.is_some() && e.enabled { "⚠" } else if e.enabled { "●" } else { "○" };
                    b.set_text(&format!("{mark}  {}", e.manifest.name));
                    b.set_visible(true);
                    b.set_pressed_no_signal(selected.as_ref() == Some(&e.manifest.id));
                }
                None => b.set_visible(false),
            }
        }
        let page_text = if pages > 1 { format!("{} / {pages}", page + 1) } else { String::new() };
        ui.page.set_text(&page_text);
        if let Some(mut pager) = ui.page.get_parent().and_then(|p| p.try_cast::<Control>().ok()) {
            pager.set_visible(pages > 1);
        }
        match entries.iter().find(|e| Some(&e.manifest.id) == selected.as_ref()) {
            Some(e) => {
                let m = &e.manifest;
                ui.name.set_text(&m.name);
                let mut meta = Vec::new();
                if !m.version.is_empty() {
                    meta.push(format!("v{}", m.version));
                }
                if !m.author.is_empty() {
                    meta.push(m.author.clone());
                }
                if e.shipped {
                    meta.push("built in".into());
                }
                ui.meta.set_text(&meta.join("  ·  "));
                ui.description.set_text(&m.description);
                ui.error.set_text(e.error.as_deref().unwrap_or(""));
                ui.toggle.set_text(if e.enabled { "Turn off" } else { "Turn on" });
                ui.toggle.set_visible(true);
                ui.delete.set_visible(!e.shipped);
                ui.settings.set_visible(e.enabled && e.error.is_none() && mod_settings::has(&m.id));
            }
            None => {
                ui.name.set_text("No mods");
                for l in [&mut ui.meta, &mut ui.description, &mut ui.error] {
                    l.set_text("");
                }
                ui.toggle.set_visible(false);
                ui.delete.set_visible(false);
                ui.settings.set_visible(false);
            }
        }
        ui.status.set_text(host.status());
    }

    // ---- the Browse screen (the mod catalog) ----

    /// Build the Browse screen on the middle panel: a search, the catalog's mods, and the picked
    /// one's details with its install button.
    fn build_browse_screen(&mut self) {
        let mut root = self.panels[MAIN].content.clone();
        let mut c = Control::new_alloc();
        root.add_child(&c);
        c.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
        let mut v = w::backdrop(&mut c);

        let mut head = w::hbox();
        add(&mut head, &w::title("Browse", 54, ACCENT));
        let mut search = w::expand_h(w::button(""));
        search.set_text_alignment(HorizontalAlignment::LEFT);
        search.set_clip_text(true);
        self.on(&search, Action::OpenKeyboard(KeyboardTarget::ModSearch));
        add(&mut head, &search);
        let mut refresh = w::button("Refresh");
        refresh.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&refresh, Action::BrowseRefresh);
        add(&mut head, &refresh);
        let mut back = w::button("Back");
        back.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&back, Action::Back(MAIN));
        add(&mut head, &back);
        add(&mut v, &head);

        let mut body = w::hbox();
        body.set_v_size_flags(SizeFlags::EXPAND_FILL);
        let mut list = w::vbox();
        list.set_custom_minimum_size(Vector2::new(460.0, 0.0));
        let mut rows = Vec::new();
        for r in 0..ROWS {
            let mut b = w::button("");
            b.set_text_alignment(HorizontalAlignment::LEFT);
            b.set_clip_text(true);
            b.set_toggle_mode(true);
            b.set_custom_minimum_size(Vector2::new(460.0, 58.0));
            b.add_theme_font_size_override("font_size", 26);
            self.on(&b, Action::BrowseRow(r));
            add(&mut list, &b);
            rows.push(b);
        }
        add(&mut list, &w::spacer());
        let mut pager = w::hbox();
        let prev = w::button("‹");
        self.on(&prev, Action::BrowsePage(-1));
        add(&mut pager, &prev);
        let page = w::expand_h(w::centered(w::label("", 24, DIM)));
        add(&mut pager, &page);
        let next = w::button("›");
        self.on(&next, Action::BrowsePage(1));
        add(&mut pager, &next);
        add(&mut list, &pager);
        add(&mut body, &list);

        let mut detail = w::expand_h(w::vbox());
        let name = w::title("", 40, TEXT);
        add(&mut detail, &name);
        let meta = w::label("", 24, DIM);
        add(&mut detail, &meta);
        let repo = w::label("", 22, DIM);
        add(&mut detail, &repo);
        let description = w::wrapped("", 26, TEXT);
        add(&mut detail, &description);
        add(&mut detail, &w::spacer());
        let mut install = w::button("Install");
        install.add_theme_font_size_override("font_size", 36);
        self.on(&install, Action::BrowseInstall);
        add(&mut detail, &install);
        add(&mut body, &detail);
        add(&mut v, &body);

        let mut status = w::label("", 24, DIM);
        status.set_clip_text(true);
        add(&mut v, &status);

        if let Some(ui) = self.ui.as_mut() {
            ui.screens.push((MAIN, Screen::ModBrowse, c));
        }
        self.browse_ui = Some(BrowseUi { rows, page, search, name, meta, repo, description, install, status });
        self.sync_screens();
    }

    /// The catalog's mods matching the search, most stars first.
    fn browse_list(&self) -> Vec<CatalogMod> {
        let Some(host) = self.mods.as_ref() else { return Vec::new() };
        let mut list: Vec<CatalogMod> = host.bind().catalog().iter().filter(|m| catalog::matches(m, &self.browse_query)).cloned().collect();
        list.sort_by_key(|m| (std::cmp::Reverse(m.stars), m.name.to_lowercase()));
        list
    }

    /// Redraw the Browse screen if anything on it changed.
    fn refresh_browse(&mut self) {
        let list = self.browse_list();
        let Some(host) = self.mods.clone() else { return };
        let host = host.bind();
        if !self.browse_selected.as_ref().is_some_and(|r| list.iter().any(|m| &m.repo == r)) {
            self.browse_selected = list.first().map(|m| m.repo.clone());
        }
        let pages = list.len().div_ceil(ROWS).max(1);
        self.browse_page = self.browse_page.min(pages - 1);
        let statuses: Vec<catalog::Status> = list.iter().map(|m| host.catalog_status(m)).collect();
        // Everything the screen shows, as one string: redraw only when it changes.
        let key = format!(
            "{}|{}|{:?}|{:?}|{}|{}|{:?}|{:?}",
            self.browse_page,
            self.browse_query,
            self.browse_selected,
            host.catalog_state(),
            host.status(),
            host.is_installing(),
            statuses,
            list.iter().map(|m| (&m.repo, &m.sha)).collect::<Vec<_>>()
        );
        if key == self.browse_drawn {
            return;
        }
        self.browse_drawn = key;
        let (page, selected) = (self.browse_page, self.browse_selected.clone());
        let Some(ui) = self.browse_ui.as_mut() else { return };
        let search = if self.browse_query.is_empty() { "Search…".to_string() } else { format!("Search:  {}", self.browse_query) };
        ui.search.set_text(&search);
        for (r, b) in ui.rows.iter_mut().enumerate() {
            let i = page * ROWS + r;
            match list.get(i) {
                Some(m) => {
                    let mark = match statuses[i] {
                        catalog::Status::Installed => "●",
                        catalog::Status::Update => "↑",
                        _ => "○",
                    };
                    b.set_text(&format!("{mark}  {}", m.name));
                    b.set_visible(true);
                    b.set_pressed_no_signal(selected.as_ref() == Some(&m.repo));
                }
                None => b.set_visible(false),
            }
        }
        let page_text = if pages > 1 { format!("{} / {pages}", page + 1) } else { String::new() };
        ui.page.set_text(&page_text);
        if let Some(mut pager) = ui.page.get_parent().and_then(|p| p.try_cast::<Control>().ok()) {
            pager.set_visible(pages > 1);
        }
        let picked = list.iter().position(|m| Some(&m.repo) == selected.as_ref());
        match picked {
            Some(i) => {
                let m = &list[i];
                ui.name.set_text(&m.name);
                let mut meta = Vec::new();
                if !m.version.is_empty() {
                    meta.push(format!("v{}", m.version));
                }
                if !m.author.is_empty() {
                    meta.push(m.author.clone());
                }
                meta.push(format!("★ {}", m.stars));
                ui.meta.set_text(&meta.join("  ·  "));
                ui.repo.set_text(&m.repo);
                ui.description.set_text(&m.description);
                let (label, enabled) = match statuses[i] {
                    _ if host.is_installing() => ("Installing…", false),
                    catalog::Status::NotInstalled => ("Install", true),
                    catalog::Status::Update => ("Update", true),
                    catalog::Status::Installed => ("Reinstall", true),
                    catalog::Status::NeedsNewerGame => ("Needs a newer game", false),
                };
                ui.install.set_text(label);
                ui.install.set_disabled(!enabled);
                ui.install.set_visible(true);
            }
            None => {
                let empty = match host.catalog_state() {
                    CatalogState::Loading if host.catalog().is_empty() => "Loading…",
                    _ if !self.browse_query.is_empty() => "No matches",
                    _ => "No mods",
                };
                ui.name.set_text(empty);
                for l in [&mut ui.meta, &mut ui.repo, &mut ui.description] {
                    l.set_text("");
                }
                ui.install.set_visible(false);
            }
        }
        // Install progress first; else why the list may be stale.
        let status = match host.catalog_state() {
            _ if !host.status().is_empty() => host.status().to_string(),
            CatalogState::Failed(e) => format!("Can't load the mod list: {e}"),
            CatalogState::Loading if !host.catalog().is_empty() => "Updating…".to_string(),
            _ => String::new(),
        };
        ui.status.set_text(&status);
    }

    // ---- the priority panel (beside the Mods screen) ----

    /// Build the priority panel on the right: draggable rows of enabled mods, a pager, and the
    /// picked mod's feature switches.
    fn build_mod_order_screen(&mut self) {
        let mut root = self.panels[RIGHT].content.clone();
        let mut c = Control::new_alloc();
        root.add_child(&c);
        c.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
        let mut v = w::backdrop(&mut c);
        add(&mut v, &w::title("Priority", 54, ACCENT));

        let mut list = w::vbox();
        let mut rows = Vec::new();
        for r in 0..ORDER_ROWS {
            let mut b = w::button("");
            b.set_toggle_mode(true);
            b.set_custom_minimum_size(Vector2::new(0.0, 66.0));
            // Raw input rather than `pressed`, to get press, drag and release with the y in the row.
            let q = self.queue.clone();
            b.signals().gui_input().connect(move |ev: Gd<InputEvent>| {
                if let Ok(mb) = ev.clone().try_cast::<InputEventMouseButton>() {
                    if mb.get_button_index() == MouseButton::LEFT {
                        let y = mb.get_position().y;
                        let action = if mb.is_pressed() { Action::OrderPress(r, y) } else { Action::OrderRelease(r, y) };
                        q.borrow_mut().push(action);
                    }
                } else if let Ok(mm) = ev.try_cast::<InputEventMouseMotion>() {
                    if mm.get_button_mask().is_set(godot::global::MouseButtonMask::LEFT) {
                        q.borrow_mut().push(Action::OrderMove(r, mm.get_position().y));
                    }
                }
            });
            // Number, name and what it provides, laid over the button.
            let mut h = w::hbox();
            h.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
            h.set_offset(godot::builtin::Side::LEFT, 22.0);
            h.set_offset(godot::builtin::Side::RIGHT, -22.0);
            h.set_mouse_filter(godot::classes::control::MouseFilter::IGNORE);
            let mut num = w::label("", 26, DIM);
            num.set_custom_minimum_size(Vector2::new(44.0, 0.0));
            let mut name = w::expand_h(w::label("", 28, TEXT));
            name.set_clip_text(true);
            let mut gives = w::label("", 22, ACCENT);
            gives.set_horizontal_alignment(HorizontalAlignment::RIGHT);
            for l in [&mut num, &mut name, &mut gives] {
                l.set_mouse_filter(godot::classes::control::MouseFilter::IGNORE);
                l.set_vertical_alignment(godot::global::VerticalAlignment::CENTER);
                l.set_v_size_flags(SizeFlags::EXPAND_FILL);
                add(&mut h, l);
            }
            b.add_child(&h);
            add(&mut list, &b);
            rows.push((b, num, name, gives));
        }
        add(&mut v, &list);
        let mut pager = w::hbox();
        add(&mut pager, &w::expand_h(Control::new_alloc()));
        let mut prev = w::button("‹");
        prev.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        self.on(&prev, Action::OrderPage(-1));
        add(&mut pager, &prev);
        let mut page = w::centered(w::label("", 24, DIM));
        page.set_custom_minimum_size(Vector2::new(120.0, 0.0));
        add(&mut pager, &page);
        let mut next = w::button("›");
        next.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        self.on(&next, Action::OrderPage(1));
        add(&mut pager, &next);
        add(&mut pager, &w::expand_h(Control::new_alloc()));
        add(&mut v, &pager);
        add(&mut v, &w::spacer());

        let mut name = w::title("", 34, TEXT);
        name.set_clip_text(true);
        add(&mut v, &name);
        let mut grid = godot::classes::GridContainer::new_alloc();
        grid.set_columns(4);
        grid.add_theme_constant_override("h_separation", 12);
        grid.add_theme_constant_override("v_separation", 6);
        let mut cells = Vec::new();
        for k in 0..crate::mods::features::Feature::ALL.len() {
            let mut cell = w::vbox();
            cell.set_h_size_flags(SizeFlags::EXPAND_FILL);
            cell.add_theme_constant_override("separation", 2);
            let mut b = w::button("");
            b.set_toggle_mode(true);
            b.set_clip_text(true);
            b.set_custom_minimum_size(Vector2::new(0.0, w::ROW_H));
            b.add_theme_font_size_override("font_size", 26);
            self.on(&b, Action::FeatureToggle(k));
            cell.add_child(&b);
            let mut who = w::centered(w::label("", 20, DIM));
            who.set_clip_text(true);
            cell.add_child(&who);
            grid.add_child(&cell);
            cells.push((cell.upcast::<Control>(), b, who));
        }
        v.add_child(&grid);

        if let Some(ui) = self.ui.as_mut() {
            ui.screens.push((RIGHT, Screen::ModOrder, c));
        }
        self.mod_order_ui = Some(ModOrderUi { rows, pager, page, name, cells });
        self.sync_screens();
    }

    /// Pixels between one row of the priority list and the next.
    /// Falls back to 72 px before layout.
    fn order_row_pitch(&self) -> f32 {
        let Some(ui) = self.mod_order_ui.as_ref() else { return 72.0 };
        match (ui.rows.first(), ui.rows.get(1)) {
            (Some(a), Some(b)) => (b.0.get_position().y - a.0.get_position().y).max(1.0),
            _ => 72.0,
        }
    }

    /// Redraw the priority panel if anything on it changed.
    fn refresh_mod_order(&mut self) {
        let Some(host) = self.mods.clone() else { return };
        let host = host.bind();
        let mut order: Vec<String> = host.order().to_vec();
        let names: HashMap<String, String> =
            host.entries().iter().map(|e| (e.manifest.id.clone(), e.manifest.name.clone())).collect();
        let name_of = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
        // While dragging, show the order it would make.
        let mut dragged = None;
        if let Some(d) = self.order_drag.filter(|d| d.moved && d.from < order.len()) {
            let id = order.remove(d.from);
            let to = d.to.min(order.len());
            order.insert(to, id);
            dragged = Some(to);
        }
        let pages = order.len().div_ceil(ORDER_ROWS).max(1);
        self.order_page = self.order_page.min(pages - 1);
        let selected = self.mod_selected.clone();
        let infos: Vec<Vec<crate::mods::host::FeatureInfo>> = order.iter().map(|id| host.features_of(id)).collect();
        let picked = selected.as_ref().map(|id| host.features_of(id)).unwrap_or_default();
        let picked_on = selected.as_ref().is_some_and(|id| order.contains(id));
        let key = format!("{order:?}|{dragged:?}|{}|{selected:?}|{infos:?}|{picked:?}", self.order_page);
        if key == self.order_drawn {
            return;
        }
        self.order_drawn = key;
        let page = self.order_page;
        let Some(ui) = self.mod_order_ui.as_mut() else { return };
        for (r, (b, num, name, gives)) in ui.rows.iter_mut().enumerate() {
            let at = page * ORDER_ROWS + r;
            let Some(id) = order.get(at) else {
                b.set_visible(false);
                continue;
            };
            b.set_visible(true);
            num.set_text(&format!("{}", at + 1));
            name.set_text(&name_of(id));
            // What it provides right now: the exclusive features it wins, the stacking ones on.
            let provided = infos[at].iter().filter(|f| f.on && f.owner.as_deref() == Some(id.as_str()));
            let provides: Vec<&str> = provided.map(|f| f.feature.label()).collect();
            gives.set_text(&provides.join(" · "));
            // Highlight the dragged row while dragging, else the picked mod.
            let highlight = if dragged.is_some() { dragged == Some(at) } else { selected.as_deref() == Some(id.as_str()) };
            b.set_pressed_no_signal(highlight);
        }
        ui.page.set_text(&format!("{} / {pages}", page + 1));
        ui.pager.set_visible(pages > 1);
        let picked_name = if picked_on { selected.as_deref().map(&name_of).unwrap_or_default() } else { String::new() };
        ui.name.set_text(&picked_name);
        for (k, (cell, b, who)) in ui.cells.iter_mut().enumerate() {
            match picked.get(k).filter(|_| picked_on) {
                Some(f) => {
                    cell.set_visible(true);
                    b.set_text(f.feature.label());
                    b.set_pressed_no_signal(f.on);
                    let mine = selected.as_deref() == f.owner.as_deref();
                    // An exclusive feature another mod wins: name the winner and dim the switch.
                    let other = if f.feature.exclusive() && !mine { f.owner.as_deref().map(&name_of).map(|n| format!("▲ {n}")) } else { None };
                    who.set_text(&other.unwrap_or_default());
                    let overridden = f.on && !mine && f.feature.exclusive();
                    b.set_modulate(if overridden { Color::from_rgba(1.0, 1.0, 1.0, 0.55) } else { Color::WHITE });
                }
                None => cell.set_visible(false),
            }
        }
    }

    // ---- a mod's settings panel ----

    /// Build the empty mod settings screen on the middle panel; rows come per mod and page.
    fn build_mod_settings_screen(&mut self) {
        let mut root = self.panels[MAIN].content.clone();
        let mut c = Control::new_alloc();
        root.add_child(&c);
        c.set_anchors_and_offsets_preset(godot::classes::control::LayoutPreset::FULL_RECT);
        let mut v = w::backdrop(&mut c);

        let mut head = w::hbox();
        let mut title = w::expand_h(w::title("", 50, ACCENT));
        title.set_clip_text(true);
        add(&mut head, &title);
        let mut back = w::button("Back");
        back.set_custom_minimum_size(Vector2::new(150.0, w::ROW_H));
        self.on(&back, Action::Back(MAIN));
        add(&mut head, &back);
        add(&mut v, &head);

        let mut body = w::vbox();
        body.set_v_size_flags(SizeFlags::EXPAND_FILL);
        add(&mut v, &body);

        let mut pager = w::hbox();
        add(&mut pager, &w::expand_h(Control::new_alloc()));
        let mut prev = w::button("‹");
        prev.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        self.on(&prev, Action::ModSetPage(-1));
        add(&mut pager, &prev);
        let mut page = w::centered(w::label("", 26, DIM));
        page.set_custom_minimum_size(Vector2::new(140.0, 0.0));
        add(&mut pager, &page);
        let mut next = w::button("›");
        next.set_custom_minimum_size(Vector2::new(84.0, w::ROW_H));
        self.on(&next, Action::ModSetPage(1));
        add(&mut pager, &next);
        add(&mut pager, &w::expand_h(Control::new_alloc()));
        add(&mut v, &pager);

        if let Some(ui) = self.ui.as_mut() {
            ui.screens.push((MAIN, Screen::ModSettings, c));
        }
        self.mod_settings_ui = Some(ModSettingsUi { title, body, pager, page, shown: Vec::new() });
        self.sync_screens();
    }

    /// Set control `i` of the picked mod to what `next` makes of it, and tell the mod.
    fn change_mod_setting(&mut self, i: usize, next: impl FnOnce(&mod_settings::Item) -> Option<mod_settings::Value>) {
        let Some(id) = self.mod_selected.clone() else { return };
        let Some(item) = mod_settings::items(&id).and_then(|v| v.get(i).cloned()) else { return };
        if let Some(v) = next(&item) {
            mod_settings::set(&id, i, v);
            mod_settings::notify(&id, i, mod_settings::Input::Changed);
        }
        self.refresh_mod_settings();
    }

    /// Build the settings rows when the mod or page changes; otherwise just show the values.
    fn refresh_mod_settings(&mut self) {
        let id = self.mod_selected.clone().unwrap_or_default();
        let Some(items) = mod_settings::items(&id) else {
            // The mod went away (turned off, or failed to reload): back to the list.
            if self.shown[MAIN] == Screen::ModSettings {
                self.show(MAIN, Screen::Mods);
            }
            return;
        };
        let pages = items.len().div_ceil(SETTING_ROWS).max(1);
        self.mod_settings_page = self.mod_settings_page.min(pages - 1);
        let key = (id.clone(), self.mod_settings_page, mod_settings::layout_generation());
        if key != self.mod_settings_drawn {
            self.mod_settings_drawn = key;
            self.build_mod_settings_rows(&id, &items, pages);
        }
        let Some(ui) = self.mod_settings_ui.as_mut() else { return };
        for (i, widget) in ui.shown.iter_mut() {
            let Some(item) = items.get(*i) else { continue };
            let text = mod_settings::display(&item.kind, item.value.as_ref());
            match widget {
                ValueWidget::Toggle(b) => {
                    b.set_text(&text);
                    b.set_pressed_no_signal(item.value == Some(mod_settings::Value::Bool(true)));
                }
                ValueWidget::Slider(sl, label) => {
                    if let Some(mod_settings::Value::Number(n)) = item.value {
                        if (sl.get_value() - n).abs() > 1e-9 {
                            sl.set_value_no_signal(n);
                        }
                    }
                    label.set_text(&text);
                }
                ValueWidget::Choice(label) => label.set_text(&text),
            }
        }
    }

    /// Replace the settings rows with the current page of mod `id`'s declared controls.
    fn build_mod_settings_rows(&mut self, id: &str, items: &[mod_settings::Item], pages: usize) {
        use mod_settings::Kind;
        let name = self.mods.as_ref().and_then(|m| {
            let host = m.bind();
            host.entries().iter().find(|e| e.manifest.id == id).map(|e| e.manifest.name.clone())
        });
        let page = self.mod_settings_page;
        let q = self.queue.clone();
        let mut made: Vec<(usize, ValueWidget)> = Vec::new();
        let mut rows: Vec<Gd<Control>> = Vec::new();
        const NAME_W: f32 = 420.0;
        for (i, item) in items.iter().enumerate().skip(page * SETTING_ROWS).take(SETTING_ROWS) {
            let row: Gd<Control> = match &item.kind {
                Kind::Header => {
                    let mut l = w::title(&item.label, 36, ACCENT);
                    l.set_clip_text(true);
                    l.upcast()
                }
                Kind::Text => w::wrapped(&item.label, 26, DIM).upcast(),
                Kind::Toggle => {
                    let mut h = w::hbox();
                    let mut n = w::expand_h(w::label(&item.label, 30, TEXT));
                    n.set_clip_text(true);
                    add(&mut h, &n);
                    let mut b = w::button("");
                    b.set_toggle_mode(true);
                    b.set_custom_minimum_size(Vector2::new(200.0, w::ROW_H));
                    self.on(&b, Action::ModSetToggle(i));
                    add(&mut h, &b);
                    made.push((i, ValueWidget::Toggle(b)));
                    h.upcast()
                }
                Kind::Slider { min, max, step, .. } => {
                    let r = w::slider(&item.label, NAME_W, (*min as f32, *max as f32, *step as f32));
                    let mut sl = r.slider.clone();
                    // A fine slider when no step was asked for.
                    if *step <= 0.0 {
                        sl.set_step((max - min) / 1000.0);
                    }
                    if let Some(mod_settings::Value::Number(n)) = item.value {
                        sl.set_value_no_signal(n);
                    }
                    let q1 = q.clone();
                    sl.signals().value_changed().connect(move |x: f64| q1.borrow_mut().push(Action::ModSetSlider(i, x as f32)));
                    let q2 = q.clone();
                    sl.signals().drag_ended().connect(move |_changed: bool| q2.borrow_mut().push(Action::ModSetSliderDone(i)));
                    made.push((i, ValueWidget::Slider(sl, r.value.clone())));
                    r.row.upcast()
                }
                Kind::Choice { .. } => {
                    let r = w::stepper(&item.label, NAME_W, 420.0);
                    self.on(&r.less, Action::ModSetStep(i, -1));
                    self.on(&r.more, Action::ModSetStep(i, 1));
                    made.push((i, ValueWidget::Choice(r.value.clone())));
                    r.row.upcast()
                }
                Kind::Button => {
                    let mut b = w::button(&item.label);
                    b.set_custom_minimum_size(Vector2::new(0.0, w::ROW_H));
                    b.set_clip_text(true);
                    self.on(&b, Action::ModSetPress(i));
                    b.upcast()
                }
            };
            rows.push(row);
        }
        let Some(ui) = self.mod_settings_ui.as_mut() else { return };
        ui.title.set_text(&name.unwrap_or_else(|| id.to_string()));
        for mut child in ui.body.get_children().iter_shared() {
            ui.body.remove_child(&child);
            child.queue_free();
        }
        for r in rows {
            ui.body.add_child(&r);
        }
        ui.page.set_text(&format!("{} / {pages}", page + 1));
        ui.pager.set_visible(pages > 1);
        ui.shown = made;
    }

    /// Show the taps so far, the measured latency and spread, and the current setting.
    fn update_calibration_text(&mut self) {
        let (result, spread, taps) = (self.calibration.result_ms(), self.calibration.spread_ms(), self.calibration.taps());
        let current = self.settings.audio_latency_ms;
        let Some(ui) = self.ui.as_mut() else { return };
        let text = match (result, spread) {
            (Some(ms), Some(sp)) => format!("{taps} taps:  {ms:+.0} ms  (±{sp:.0})     now set: {current:+.0} ms"),
            _ => format!("{taps} of {MIN_TAPS} taps…     now set: {current:+.0} ms"),
        };
        ui.calib_status.set_text(&text);
        ui.calib_use.set_disabled(result.is_none());
        let label = result.map_or("Use this".to_string(), |ms| format!("Use {ms:+.0} ms"));
        ui.calib_use.set_text(&label);
    }
}

/// The metronome's clock, latency-compensated like the song clock (s since its first click).
fn metronome_clock(m: &Option<Gd<AudioStreamPlayer>>) -> Option<f64> {
    let player = m.as_ref().filter(|p| p.is_playing())?;
    let audio = AudioServer::singleton();
    Some(player.get_playback_position() as f64 + audio.get_time_since_last_mix() - audio.get_output_latency())
}

/// `m:ss`
fn minutes(t: f64) -> String {
    let s = t.max(0.0).round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `col` centred horizontally between two expanding spacers.
fn centered_column(col: Gd<godot::classes::VBoxContainer>) -> Gd<godot::classes::HBoxContainer> {
    let mut h = w::hbox();
    add(&mut h, &w::expand_h(Control::new_alloc()));
    add(&mut h, &col);
    add(&mut h, &w::expand_h(Control::new_alloc()));
    h
}

/// A side panel (`side` −1 left, +1 right) at height `y`: (centre, yaw). Its inner edge sits
/// [`PANEL_GAP`] past the middle panel's and it turns in toward the player around that edge.
fn side_panel(side: f32, y: f32) -> (Vector3, f32) {
    let yaw = -side * SIDE_YAW_DEG.to_radians();
    let edge = Vector3::new(side * (MAIN_WIDTH_M * 0.5 + PANEL_GAP), y, -MAIN_DISTANCE);
    let along = Basis::from_axis_angle(Vector3::UP, yaw) * Vector3::new(side * MAIN_WIDTH_M * 0.5, 0.0, 0.0);
    (edge + along, yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_panels_wrap_toward_the_player() {
        for side in [-1.0_f32, 1.0] {
            let (pos, yaw) = side_panel(side, 1.4);
            let basis = Basis::from_axis_angle(Vector3::UP, yaw);
            // Out to the side and closer than the middle panel, at the same height.
            assert!(pos.x * side > MAIN_WIDTH_M * 0.5 && pos.z > -MAIN_DISTANCE && pos.y == 1.4);
            // Facing the player: the panel's front (+Z) points back toward the origin.
            let to_player = (Vector3::new(0.0, 1.4, 0.0) - pos).normalized();
            assert!((basis * Vector3::BACK).dot(to_player) > 0.95);
            // About as far away as the middle panel, so it reads the same.
            let d = Vector2::new(pos.x, pos.z).length();
            assert!((d - MAIN_DISTANCE).abs() < 0.15, "{d}");
        }
    }
}
