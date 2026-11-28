//! One sandboxed Lua 5.4 state per enabled mod.
//!
//! The sandbox: only the safe standard libraries (`string`, `table`, `math`, `utf8`,
//! `coroutine`, and a small `os` with `clock`, `time` and `date`), no `io`, no loading files or
//! bytecode; `require` only finds `.lua` files inside the mod's own folder. A call into a mod
//! gets a time budget (a stuck loop is stopped with an error instead of freezing the game) and
//! the state a memory cap. Errors are logged with the mod's name and kept for the menu; a mod
//! that keeps failing in a hook stops being called for it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use godot::prelude::*;
use mlua::{Function, HookTriggers, Lua, LuaOptions, MultiValue, StdLib, Table, Value, VmState};

use super::manifest::{Manifest, ENTRY_FILE};
use super::{api, model, NoteAdjust, NoteInfo};
use crate::maps::model::{Beatmap, Bomb, CutDirection, Hand, Note, Wall};

/// Time budgets: running `main.lua`, and any one event or hook call.
const LOAD_BUDGET: Duration = Duration::from_secs(10);
const CALL_BUDGET: Duration = Duration::from_millis(250);
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;
/// After this many errors in a row from one hook, it's switched off.
const MAX_HOOK_ERRORS: u32 = 20;

/// Lua registry keys for per-state bookkeeping.
const HANDLERS_KEY: &str = "jello.handlers";
const MODULES_KEY: &str = "jello.modules";
const NOTE_HOOK_KEY: &str = "jello.note_hook";
const NOTE_TABLE_KEY: &str = "jello.note_table";

/// What the API functions know about the mod they run for (Lua app data).
pub struct Ctx {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The mod's folder (`res://mods/x` or `user://mods/x`), no trailing slash.
    pub root: String,
    deadline: Cell<Option<Instant>>,
    pub has_note_hook: Cell<bool>,
    pub has_chart_hook: Cell<bool>,
    hook_errors: Cell<u32>,
}

impl Ctx {
    /// A path inside the mod's folder, or an error if it tries to leave it. `data/...` is the
    /// mod's data folder instead (`user://mod_data/<id>/`), where players can drop files for it
    /// (like a texture pack); mods only ever read files, never write them.
    pub fn path(&self, rel: &str) -> mlua::Result<String> {
        let rel = rel.trim().trim_start_matches("./");
        let absolute = rel.starts_with('/') || rel.contains(':'); // `/x`, `res://`, `C:`
        let escapes = rel.split('/').any(|p| p == "..");
        if rel.is_empty() || absolute || rel.contains('\\') || escapes {
            return Err(mlua::Error::runtime(format!("bad path {rel:?} (use a path inside your mod, like \"sounds/moo.ogg\")")));
        }
        match rel.strip_prefix("data/") {
            Some(rest) if !rest.is_empty() => Ok(format!("{}/{}", data_dir(&self.id), rest)),
            _ => Ok(format!("{}/{}", self.root, rel)),
        }
    }
}

/// A mod's data folder, for files players give it (read-only to the mod).
pub fn data_dir(id: &str) -> String {
    format!("user://mod_data/{id}")
}

/// A running mod: its Lua state and its latest error (shown in the menu).
pub struct ModRuntime {
    pub id: String,
    pub lua: Lua,
    pub error: RefCell<Option<String>>,
}

thread_local! {
    static RUNTIMES: RefCell<Vec<Rc<ModRuntime>>> = const { RefCell::new(Vec::new()) };
}

/// A snapshot of the loaded runtimes, so callers never hold the borrow across Lua calls.
fn runtimes() -> Vec<Rc<ModRuntime>> {
    RUNTIMES.with(|r| r.borrow().clone())
}

/// Whether any mod allowed gameplay has a `note_update` hook.
pub fn has_note_hook() -> bool {
    RUNTIMES.with(|r| {
        r.borrow().iter().any(|m| {
            let hooked = m.ctx().has_note_hook.get();
            hooked && super::features::allowed(&m.id, super::features::Feature::Gameplay)
        })
    })
}

/// Whether any mod allowed gameplay has a `chart` hook.
pub fn has_chart_hook() -> bool {
    RUNTIMES.with(|r| {
        r.borrow().iter().any(|m| {
            let hooked = m.ctx().has_chart_hook.get();
            hooked && super::features::allowed(&m.id, super::features::Feature::Gameplay)
        })
    })
}

/// Each mod's latest error (from loading or any later call): (id, message).
pub fn errors() -> Vec<(String, String)> {
    runtimes().iter().filter_map(|m| m.error.borrow().clone().map(|e| (m.id.clone(), e))).collect()
}

/// Drop every mod's Lua state.
pub fn unload_all() {
    let old = RUNTIMES.with(|r| std::mem::take(&mut *r.borrow_mut()));
    drop(old);
}

/// Start each mod (in order) from its `main.lua`. Returns each one's error, if it had one.
pub fn load_all(mods: &[(Manifest, String)]) -> Vec<(String, Option<String>)> {
    unload_all();
    let mut out = Vec::new();
    for (m, root) in mods {
        match ModRuntime::start(m, root) {
            Ok(rt) => {
                let err = rt.error.borrow().clone();
                RUNTIMES.with(|r| r.borrow_mut().push(Rc::new(rt)));
                out.push((m.id.clone(), err));
            }
            Err(e) => {
                godot_warn!("[mod {}] {e}", m.id);
                out.push((m.id.clone(), Some(e)));
            }
        }
    }
    out
}

impl ModRuntime {
    /// This mod's [`Ctx`] (always set in `start`).
    fn ctx(&self) -> mlua::AppDataRef<'_, Ctx> {
        self.lua.app_data_ref::<Ctx>().expect("mod context")
    }

    /// Build the sandboxed state, install the API and run `main.lua`. A Lua error in
    /// `main.lua` is kept in `error`; only setup failures return `Err`.
    fn start(m: &Manifest, root: &str) -> Result<Self, String> {
        let libs = StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default()).map_err(|e| e.to_string())?;
        // Best effort: not every Lua build supports a limit.
        let _ = lua.set_memory_limit(MEMORY_LIMIT);
        lua.set_app_data(Ctx {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            root: root.trim_end_matches('/').to_string(),
            deadline: Cell::new(None),
            has_note_hook: Cell::new(false),
            has_chart_hook: Cell::new(false),
            hook_errors: Cell::new(0),
        });
        // Check the deadline every 10k VM instructions; abort the call once it's passed.
        lua.set_hook(HookTriggers::new().every_nth_instruction(10_000), |lua, _| {
            let deadline = lua.app_data_ref::<Ctx>().and_then(|c| c.deadline.get());
            let late = deadline.is_some_and(|d| Instant::now() > d);
            if late {
                return Err(mlua::Error::runtime("took too long (stuck in a loop?)"));
            }
            Ok(VmState::Continue)
        })
        .map_err(|e| e.to_string())?;
        let rt = Self { id: m.id.clone(), lua, error: RefCell::new(None) };
        rt.sandbox().map_err(|e| format!("setting up Lua: {e}"))?;
        api::install(&rt.lua).map_err(|e| format!("setting up the API: {e}"))?;

        let entry = format!("{}/{ENTRY_FILE}", root.trim_end_matches('/'));
        let code = model::read_bytes(&entry).ok_or_else(|| format!("{ENTRY_FILE} not found"))?;
        rt.ctx().deadline.set(Some(Instant::now() + LOAD_BUDGET));
        let result = rt.lua.load(&code[..]).set_name(format!("@{ENTRY_FILE}")).exec();
        rt.ctx().deadline.set(None);
        if let Err(e) = result {
            let msg = describe(&e);
            godot_warn!("[mod {}] {msg}", m.id);
            *rt.error.borrow_mut() = Some(msg);
        } else {
            godot_print!("[mod {}] loaded {} {}", m.id, m.name, m.version);
        }
        Ok(rt)
    }

    /// Strip what a mod mustn't have and add the safe bits back.
    fn sandbox(&self) -> mlua::Result<()> {
        let lua = &self.lua;
        let g = lua.globals();
        for name in ["dofile", "loadfile", "load", "collectgarbage"] {
            g.raw_set(name, Value::Nil)?;
        }
        // `load` for source text only (no bytecode), in the mod's own globals.
        g.raw_set(
            "load",
            lua.create_function(|lua, (code, name): (mlua::LuaString, Option<String>)| {
                let bytes = code.as_bytes();
                // 0x1b (ESC) starts every Lua bytecode chunk.
                if bytes.first() == Some(&0x1b) {
                    return Err(mlua::Error::runtime("load: precompiled chunks aren't allowed"));
                }
                let chunk_name = format!("={}", name.unwrap_or_else(|| "load".into()));
                lua.load(&bytes[..]).set_name(chunk_name).into_function()
            })?,
        )?;
        let os = lua.create_table()?;
        let started = Instant::now();
        os.set("clock", lua.create_function(move |_, ()| Ok(started.elapsed().as_secs_f64()))?)?;
        os.set(
            "time",
            lua.create_function(|_, ()| {
                let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                Ok(since_epoch.map_or(0, |d| d.as_secs()) as i64)
            })?,
        )?;
        os.set(
            "date",
            lua.create_function(|lua, ()| {
                let d = godot::classes::Time::singleton().get_datetime_dict_from_system();
                let t = lua.create_table()?;
                for k in ["year", "month", "day", "hour", "minute", "second", "weekday"] {
                    t.set(k, d.get(k).map_or(0, |v| v.try_to::<i64>().unwrap_or(0)))?;
                }
                Ok(t)
            })?,
        )?;
        g.raw_set("os", os)?;
        lua.set_named_registry_value(HANDLERS_KEY, lua.create_table()?)?;
        lua.set_named_registry_value(MODULES_KEY, lua.create_table()?)?;
        // require("lib.util") → lib/util.lua in the mod's folder, run once.
        g.raw_set(
            "require",
            lua.create_function(|lua, name: String| {
                let modules: Table = lua.named_registry_value(MODULES_KEY)?;
                if let Ok(v) = modules.raw_get::<Value>(name.as_str()) {
                    if !v.is_nil() {
                        return Ok(v);
                    }
                }
                let rel = format!("{}.lua", name.replace('.', "/"));
                let path = lua.app_data_ref::<Ctx>().unwrap().path(&rel)?;
                let code = model::read_bytes(&path).ok_or_else(|| mlua::Error::runtime(format!("require: {rel} not found in the mod")))?;
                let v: Value = lua.load(&code[..]).set_name(format!("@{rel}")).call(name.clone())?;
                let v = if v.is_nil() { Value::Boolean(true) } else { v };
                modules.raw_set(name.as_str(), v.clone())?;
                Ok(v)
            })?,
        )?;
        Ok(())
    }

    /// Call `f` within the time budget; errors are logged and kept.
    fn call<R: mlua::FromLuaMulti>(&self, what: &str, f: &Function, args: MultiValue) -> Option<R> {
        // Release the app-data borrow before calling: the API functions borrow it too.
        let ctx = self.ctx();
        ctx.deadline.set(Some(Instant::now() + CALL_BUDGET));
        drop(ctx);
        let r = f.call::<R>(args);
        self.ctx().deadline.set(None);
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                let msg = format!("{what}: {}", describe(&e));
                // Log only new errors, not the same one every frame.
                if self.error.borrow().as_deref() != Some(msg.as_str()) {
                    godot_warn!("[mod {}] {msg}", self.id);
                }
                *self.error.borrow_mut() = Some(msg);
                None
            }
        }
    }

    /// The mod's handlers for `event`, in registration order.
    fn handlers(&self, event: &str) -> Vec<Function> {
        let Ok(all) = self.lua.named_registry_value::<Table>(HANDLERS_KEY) else { return Vec::new() };
        let Ok(list) = all.raw_get::<Table>(event) else { return Vec::new() };
        list.sequence_values::<Function>().filter_map(Result::ok).collect()
    }
}

/// Register `f` for `event` (from `on(event, f)`).
pub fn add_handler(lua: &Lua, event: &str, f: Function) -> mlua::Result<()> {
    if event == "note_update" || event == "chart" {
        // Rewriting charts and moving notes are gameplay (gated when they run).
        super::features::touch(&lua.app_data_ref::<Ctx>().unwrap().id, super::features::Feature::Gameplay);
    }
    if event == "note_update" {
        lua.set_named_registry_value(NOTE_HOOK_KEY, f)?;
        lua.app_data_ref::<Ctx>().unwrap().has_note_hook.set(true);
        return Ok(());
    }
    if event == "chart" {
        lua.app_data_ref::<Ctx>().unwrap().has_chart_hook.set(true);
    }
    let all: Table = lua.named_registry_value(HANDLERS_KEY)?;
    let list: Table = match all.raw_get::<Value>(event)? {
        Value::Table(t) => t,
        _ => {
            let t = lua.create_table()?;
            all.raw_set(event, t.clone())?;
            t
        }
    };
    list.raw_push(f)
}

/// Hand `event` to every mod listening for it; `args` builds the arguments in each mod's state.
pub fn dispatch(event: &str, args: &dyn Fn(&Lua) -> mlua::Result<MultiValue>) {
    for rt in runtimes() {
        let handlers = rt.handlers(event);
        if handlers.is_empty() {
            continue;
        }
        let a = match args(&rt.lua) {
            Ok(a) => a,
            Err(e) => {
                godot_warn!("[mod {}] {event}: {e}", rt.id);
                continue;
            }
        };
        for f in handlers {
            rt.call::<()>(event, &f, a.clone());
        }
    }
}

/// The player changed (or pressed) control `index` on mod `id`'s settings panel: call the
/// control's own function, then the mod's `on("setting")` handlers (for values).
pub fn deliver_setting(id: &str, index: usize, input: super::settings::Input) {
    let Some(rt) = runtimes().into_iter().find(|r| r.id == id) else { return };
    let Some(item) = super::settings::items(id).and_then(|i| i.get(index).cloned()) else { return };
    let value = item
        .value
        .as_ref()
        .and_then(|v| super::api::setting_value_to_lua(&rt.lua, v).ok())
        .unwrap_or(Value::Nil);
    if let Some(f) = super::api::setting_callback(&rt.lua, index) {
        rt.call::<()>("settings", &f, MultiValue::from_iter([value.clone()]));
    }
    if input == super::settings::Input::Changed && !item.key.is_empty() {
        let key = match rt.lua.create_string(&item.key) {
            Ok(k) => Value::String(k),
            Err(_) => return,
        };
        for f in rt.handlers("setting") {
            rt.call::<()>("setting", &f, MultiValue::from_iter([key.clone(), value.clone()]));
        }
    }
}

// ---- the per-note hook ----

/// Lua name of a hand.
fn hand_name(h: Hand) -> &'static str {
    match h {
        Hand::Left => "left",
        Hand::Right => "right",
    }
}

/// Fill `t` with what mods know about a note (shared by events and the note hook).
pub fn fill_note(t: &Table, n: &NoteInfo) -> mlua::Result<()> {
    t.raw_set("id", n.id)?;
    t.raw_set("color", if n.kind == "bomb" { "bomb" } else { hand_name(n.hand) })?;
    t.raw_set("kind", n.kind)?;
    t.raw_set("time", n.time)?;
    t.raw_set("x", n.x)?;
    t.raw_set("y", n.y)?;
    // 1-based, like Lua lists: which of the models given to notes.set_model it wears.
    t.raw_set("variant", n.variant.map(|k| k + 1))?;
    match n.direction {
        Some((x, y)) => {
            t.raw_set("dx", x)?;
            t.raw_set("dy", y)?;
            t.raw_set("dot", false)?;
        }
        None => {
            t.raw_set("dx", 0.0)?;
            t.raw_set("dy", 0.0)?;
            t.raw_set("dot", true)?;
        }
    }
    Ok(())
}

/// Ask the mods how a live note should be moved this frame (`progress`: 0 when it appears, 1
/// at the player). The first mod with a hook that answers wins.
pub fn note_update(n: &NoteInfo, progress: f32, position: Vector3) -> Option<NoteAdjust> {
    // Loaded lowest priority first: ask the top mod first.
    for rt in runtimes().into_iter().rev() {
        let ctx = rt.ctx();
        if !ctx.has_note_hook.get() || !super::features::allowed(&rt.id, super::features::Feature::Gameplay) {
            continue;
        }
        drop(ctx);
        let Ok(f) = rt.lua.named_registry_value::<Function>(NOTE_HOOK_KEY) else { continue };
        // One table reused for every note (called per note per frame: avoid garbage).
        let t = match rt.lua.named_registry_value::<Table>(NOTE_TABLE_KEY) {
            Ok(t) => t,
            Err(_) => {
                let Ok(t) = rt.lua.create_table() else { continue };
                let _ = rt.lua.set_named_registry_value(NOTE_TABLE_KEY, t.clone());
                t
            }
        };
        if fill_note(&t, n).is_err() {
            continue;
        }
        let _ = t.raw_set("progress", progress);
        let _ = t.raw_set("position", api::vec_table(&rt.lua, position).ok());
        let args = MultiValue::from_iter([Value::Table(t)]);
        let result = rt.call::<Value>("note_update", &f, args);
        let ctx = rt.ctx();
        match result {
            None => {
                ctx.hook_errors.set(ctx.hook_errors.get() + 1);
                if ctx.hook_errors.get() >= MAX_HOOK_ERRORS {
                    godot_warn!("[mod {}] note_update keeps failing: switched off", rt.id);
                    ctx.has_note_hook.set(false);
                }
                continue;
            }
            Some(Value::Table(r)) => {
                ctx.hook_errors.set(0);
                let mut adj = NoteAdjust::default();
                if let Ok(v) = r.raw_get::<Value>("offset") {
                    adj.offset = api::to_vec(&v).unwrap_or(Vector3::ZERO);
                }
                if let Ok(v) = r.raw_get::<Value>("rotation") {
                    // Mods give degrees.
                    adj.rotation = api::to_vec(&v).unwrap_or(Vector3::ZERO) * (std::f32::consts::PI / 180.0);
                }
                if let Ok(Some(s)) = r.raw_get::<Option<f32>>("scale") {
                    adj.scale = s;
                }
                if let Ok(Some(v)) = r.raw_get::<Option<bool>>("visible") {
                    adj.visible = v;
                }
                return Some(adj);
            }
            // Non-table answer: no change from this mod, ask the next one.
            Some(_) => ctx.hook_errors.set(0),
        }
    }
    None
}

// ---- the chart hook ----

/// Lua names of the cut directions.
const DIRECTIONS: [(&str, CutDirection); 9] = [
    ("up", CutDirection::Up),
    ("down", CutDirection::Down),
    ("left", CutDirection::Left),
    ("right", CutDirection::Right),
    ("up_left", CutDirection::UpLeft),
    ("up_right", CutDirection::UpRight),
    ("down_left", CutDirection::DownLeft),
    ("down_right", CutDirection::DownRight),
    ("any", CutDirection::Any),
];

/// Lua name of a cut direction.
fn direction_name(d: CutDirection) -> &'static str {
    DIRECTIONS.iter().find(|(_, x)| *x == d).map_or("any", |(n, _)| n)
}

/// The chart as a Lua table (`bpm`, `notes`, `bombs`, `walls`) for the chart hook.
fn chart_table(lua: &Lua, map: &Beatmap, bpm: f64) -> mlua::Result<Table> {
    let chart = lua.create_table()?;
    chart.set("bpm", bpm)?;
    let notes = lua.create_table()?;
    for n in &map.notes {
        let t = lua.create_table()?;
        t.set("beat", n.beat)?;
        t.set("time", map.timing.beat_to_seconds(n.beat))?;
        t.set("lane", n.lane)?;
        t.set("layer", n.layer)?;
        t.set("color", hand_name(n.hand))?;
        t.set("direction", direction_name(n.direction))?;
        t.set("angle", n.angle_offset)?;
        notes.raw_push(t)?;
    }
    chart.set("notes", notes)?;
    let bombs = lua.create_table()?;
    for b in &map.bombs {
        let t = lua.create_table()?;
        t.set("beat", b.beat)?;
        t.set("time", map.timing.beat_to_seconds(b.beat))?;
        t.set("lane", b.lane)?;
        t.set("layer", b.layer)?;
        bombs.raw_push(t)?;
    }
    chart.set("bombs", bombs)?;
    let walls = lua.create_table()?;
    for w in &map.walls {
        let t = lua.create_table()?;
        t.set("beat", w.beat)?;
        t.set("time", map.timing.beat_to_seconds(w.beat))?;
        t.set("duration", w.duration)?;
        t.set("lane", w.lane)?;
        t.set("layer", w.layer)?;
        t.set("width", w.width)?;
        t.set("height", w.height)?;
        walls.raw_push(t)?;
    }
    chart.set("walls", walls)?;
    Ok(chart)
}

/// Read a chart table back (a mod may have added, removed or changed anything in it).
fn read_chart(chart: &Table, map: &mut Beatmap) -> mlua::Result<()> {
    // An object's beat, from `beat` and/or `time`.
    let beat_of = |t: &Table, map: &Beatmap| -> mlua::Result<f64> {
        // `time` (seconds) wins if a mod changed it and not `beat`.
        let beat: Option<f64> = t.get("beat")?;
        let time: Option<f64> = t.get("time")?;
        Ok(match (beat, time) {
            (Some(b), Some(s)) if (map.timing.beat_to_seconds(b) - s).abs() > 1e-4 => map.timing.seconds_to_beat(s),
            (Some(b), _) => b,
            (None, Some(s)) => map.timing.seconds_to_beat(s),
            (None, None) => return Err(mlua::Error::runtime("chart: every object needs a beat or a time")),
        })
    };
    if let Ok(notes) = chart.get::<Table>("notes") {
        let mut out = Vec::new();
        for t in notes.sequence_values::<Table>() {
            let t = t?;
            let color: String = t.get::<Option<String>>("color")?.unwrap_or_else(|| "left".into());
            let dir: String = t.get::<Option<String>>("direction")?.unwrap_or_else(|| "any".into());
            let direction = DIRECTIONS.iter().find(|(n, _)| *n == dir).map_or(CutDirection::Any, |(_, d)| *d);
            out.push(Note {
                beat: beat_of(&t, map)?,
                lane: t.get::<Option<i32>>("lane")?.unwrap_or(1).clamp(-50, 50),
                layer: t.get::<Option<i32>>("layer")?.unwrap_or(0).clamp(-50, 50),
                hand: if color == "right" { Hand::Right } else { Hand::Left },
                direction,
                angle_offset: t.get::<Option<f32>>("angle")?.unwrap_or(0.0),
            });
        }
        out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        map.notes = out;
    }
    if let Ok(bombs) = chart.get::<Table>("bombs") {
        let mut out = Vec::new();
        for t in bombs.sequence_values::<Table>() {
            let t = t?;
            out.push(Bomb {
                beat: beat_of(&t, map)?,
                lane: t.get::<Option<i32>>("lane")?.unwrap_or(1),
                layer: t.get::<Option<i32>>("layer")?.unwrap_or(0),
            });
        }
        out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        map.bombs = out;
    }
    if let Ok(walls) = chart.get::<Table>("walls") {
        let mut out = Vec::new();
        for t in walls.sequence_values::<Table>() {
            let t = t?;
            out.push(Wall {
                beat: beat_of(&t, map)?,
                duration: t.get::<Option<f64>>("duration")?.unwrap_or(1.0).max(0.0),
                lane: t.get::<Option<i32>>("lane")?.unwrap_or(0),
                layer: t.get::<Option<i32>>("layer")?.unwrap_or(0),
                width: t.get::<Option<i32>>("width")?.unwrap_or(1).max(1),
                height: t.get::<Option<i32>>("height")?.unwrap_or(5).max(1),
            });
        }
        out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        map.walls = out;
    }
    Ok(())
}

/// Run every mod's `chart` handlers over the chart, in load order.
pub fn transform_chart(map: &Beatmap, bpm: f64) -> Option<Beatmap> {
    let mut out = map.clone();
    let mut changed = false;
    for rt in runtimes() {
        let handlers = rt.handlers("chart");
        if handlers.is_empty() || !super::features::allowed(&rt.id, super::features::Feature::Gameplay) {
            continue;
        }
        let Ok(mut chart) = chart_table(&rt.lua, &out, bpm) else { continue };
        for f in handlers {
            let args = MultiValue::from_iter([Value::Table(chart.clone())]);
            // A handler may edit the table in place or return a new one.
            if let Some(Value::Table(t)) = rt.call::<Value>("chart", &f, args) {
                chart = t;
            }
        }
        match read_chart(&chart, &mut out) {
            Ok(()) => changed = true,
            Err(e) => {
                let msg = format!("chart: {}", describe(&e));
                godot_warn!("[mod {}] {msg}", rt.id);
                *rt.error.borrow_mut() = Some(msg);
            }
        }
    }
    changed.then_some(out)
}

/// A Lua error as one readable line (plus its traceback's first lines, if any).
fn describe(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { traceback, cause } => {
            let tb: Vec<&str> = traceback.lines().skip(1).take(3).map(str::trim).collect();
            format!("{} ({})", describe(cause), tb.join(" < "))
        }
        mlua::Error::RuntimeError(m) | mlua::Error::SyntaxError { message: m, .. } => m.lines().next().unwrap_or(m).to_string(),
        mlua::Error::MemoryError(_) => "out of memory".into(),
        other => other.to_string().lines().next().unwrap_or("error").to_string(),
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    /// A context for a mod `farm` in `res://mods/farm`.
    fn ctx() -> Ctx {
        Ctx {
            id: "farm".into(),
            name: "Farm".into(),
            version: String::new(),
            root: "res://mods/farm".into(),
            deadline: Cell::new(None),
            has_note_hook: Cell::new(false),
            has_chart_hook: Cell::new(false),
            hook_errors: Cell::new(0),
        }
    }

    /// Paths can't escape the mod folder; `data/` maps to the data folder.
    #[test]
    fn paths_stay_inside_the_mod_or_its_data_folder() {
        let c = ctx();
        assert_eq!(c.path("lib/a.lua").unwrap(), "res://mods/farm/lib/a.lua");
        assert_eq!(c.path("data/pack/grass.png").unwrap(), "user://mod_data/farm/pack/grass.png");
        assert_eq!(c.path("data/").unwrap(), "res://mods/farm/data/");
        for bad in ["../x", "data/../../x", "/etc/passwd", "user://x", "a\\b"] {
            assert!(c.path(bad).is_err(), "{bad}");
        }
    }
}
