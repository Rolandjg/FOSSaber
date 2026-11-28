//! Mod settings: a panel in the Mods menu with whatever controls a mod asks for (toggles,
//! sliders, choices, buttons, headings and text), declared from Lua with `settings.*`.
//!
//! The controls are plain data here, so the menu can draw them without touching Lua. When the
//! player changes one, the menu sets the value (and saves it) straight away and queues a
//! notice; the mod host hands the notices to the mod on its next frame (its `changed` /
//! `press` functions and `on("setting")`), or reloads the mods if the control asked for that.
//! Values are saved per mod in `user://mod_data/<id>.settings.json`.

use std::cell::RefCell;

use serde_json::{Map, Value as J};

/// The most controls one mod can add.
pub const MAX_ITEMS: usize = 64;
const DATA_DIR: &str = "user://mod_data";

/// A control's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// What sort of control it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Header,
    Text,
    Toggle,
    Slider { min: f64, max: f64, step: f64, unit: String },
    Choice { options: Vec<String> },
    Button,
}

/// One row on a mod's settings panel.
#[derive(Debug, Clone)]
pub struct Item {
    /// What the mod calls it (empty for headers, text and buttons without one).
    pub key: String,
    pub label: String,
    pub kind: Kind,
    /// Toggles, sliders and choices have one.
    pub value: Option<Value>,
    /// Changing it runs the mods again from the top (for things only read at load).
    pub reload: bool,
}

/// What the player did to a control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Changed,
    Pressed,
}

/// Every mod's controls, plus the player's inputs waiting for the host.
#[derive(Default)]
struct Store {
    /// (mod id, controls), in the order mods added them.
    pages: Vec<(String, Vec<Item>)>,
    /// (mod id, control index, what happened)
    inputs: Vec<(String, usize, Input)>,
    /// Goes up when controls are added or removed (the menu rebuilds its rows).
    layout: u64,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

/// Run `f` on the store. Never call Lua inside.
fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|s| f(&mut s.borrow_mut()))
}

/// Forget every mod's controls (the mods are about to load again).
pub fn clear() {
    with(|s| {
        s.pages.clear();
        s.inputs.clear();
        s.layout += 1;
    });
}

/// Goes up whenever controls are added or cleared.
pub fn layout_generation() -> u64 {
    with(|s| s.layout)
}

/// Add a control to `id`'s panel; returns its index.
pub fn add(id: &str, item: Item) -> Result<usize, String> {
    with(|s| {
        let page = match s.pages.iter().position(|(m, _)| m == id) {
            Some(i) => &mut s.pages[i].1,
            None => {
                s.pages.push((id.to_string(), Vec::new()));
                &mut s.pages.last_mut().unwrap().1
            }
        };
        if page.len() >= MAX_ITEMS {
            return Err(format!("settings: at most {MAX_ITEMS} controls"));
        }
        if !item.key.is_empty() && page.iter().any(|i| i.key == item.key) {
            return Err(format!("settings: there's already a setting called {:?}", item.key));
        }
        page.push(item);
        s.layout += 1;
        Ok(page.len() - 1)
    })
}

/// `id`'s controls (`None` if it has none).
pub fn items(id: &str) -> Option<Vec<Item>> {
    let page = with(|s| s.pages.iter().find(|(m, _)| m == id).map(|(_, p)| p.clone()));
    page.filter(|p| !p.is_empty())
}

/// Whether `id` has any controls.
pub fn has(id: &str) -> bool {
    with(|s| s.pages.iter().any(|(m, p)| m == id && !p.is_empty()))
}

/// The current value of `id`'s setting `key`.
pub fn value(id: &str, key: &str) -> Option<Value> {
    with(|s| {
        let (_, page) = s.pages.iter().find(|(m, _)| m == id)?;
        page.iter().find(|i| i.key == key)?.value.clone()
    })
}

/// Index of `key` in `id`'s panel.
pub fn index_of(id: &str, key: &str) -> Option<usize> {
    with(|s| {
        let (_, page) = s.pages.iter().find(|(m, _)| m == id)?;
        page.iter().position(|i| !i.key.is_empty() && i.key == key)
    })
}

/// Set control `index` of `id` (made to fit: clamped, snapped, a real option) and save.
/// Returns the value it ended up with.
pub fn set(id: &str, index: usize, v: Value) -> Option<Value> {
    let v = with(|s| {
        let (_, page) = s.pages.iter_mut().find(|(m, _)| m == id)?;
        let item = page.get_mut(index)?;
        let v = normalize(&item.kind, &v)?;
        item.value = Some(v.clone());
        Some(v)
    })?;
    save(id);
    Some(v)
}

/// The player changed or pressed control `index` of `id`: tell the mod on the host's next frame.
pub fn notify(id: &str, index: usize, input: Input) {
    with(|s| s.inputs.push((id.to_string(), index, input)));
}

/// Drain the queued inputs.
pub fn take_inputs() -> Vec<(String, usize, Input)> {
    with(|s| std::mem::take(&mut s.inputs))
}

/// `v` made to fit a control of `kind` (`None` if it can't be).
pub fn normalize(kind: &Kind, v: &Value) -> Option<Value> {
    match (kind, v) {
        (Kind::Toggle, Value::Bool(b)) => Some(Value::Bool(*b)),
        (Kind::Slider { min, max, step, .. }, Value::Number(n)) => {
            // Tolerate min > max from the mod.
            let (lo, hi) = (min.min(*max), min.max(*max));
            let mut x = n.clamp(lo, hi);
            if *step > 0.0 {
                // Snap to the nearest step counted from `lo`.
                x = (lo + ((x - lo) / step).round() * step).clamp(lo, hi);
                // Keep 0.1-style steps clean (no 0.30000000000000004).
                x = (x * 1e9).round() / 1e9;
            }
            Some(Value::Number(x))
        }
        (Kind::Choice { options }, Value::Text(t)) => options.iter().find(|o| *o == t).map(|o| Value::Text(o.clone())),
        // A number picks an option by its 1-based Lua index.
        (Kind::Choice { options }, Value::Number(n)) => {
            let i = *n as i64 - 1;
            if i < 0 {
                return None;
            }
            options.get(i as usize).map(|o| Value::Text(o.clone()))
        }
        _ => None,
    }
}

/// The value a control should start with: what was saved, if it still fits, or `default`.
pub fn initial(kind: &Kind, saved: Option<&J>, default: Value) -> Value {
    saved.and_then(from_json).and_then(|v| normalize(kind, &v)).unwrap_or(default)
}

/// The next choice `dir` steps from `current` (wrapping around).
pub fn step_choice(options: &[String], current: Option<&Value>, dir: i32) -> Option<Value> {
    if options.is_empty() {
        return None;
    }
    let at = match current {
        Some(Value::Text(t)) => options.iter().position(|o| o == t).unwrap_or(0),
        _ => 0,
    };
    let n = options.len() as i32;
    let next = (at as i32 + dir).rem_euclid(n) as usize;
    Some(Value::Text(options[next].clone()))
}

/// How a value reads in the panel.
pub fn display(kind: &Kind, v: Option<&Value>) -> String {
    match (kind, v) {
        (Kind::Toggle, Some(Value::Bool(b))) => (if *b { "On" } else { "Off" }).into(),
        (Kind::Slider { step, unit, .. }, Some(Value::Number(n))) => {
            let whole_steps = *step >= 1.0;
            let free_and_whole = *step <= 0.0 && n.fract() == 0.0;
            let decimals = if whole_steps || free_and_whole {
                0
            } else {
                // Enough decimals to show the step (0.25 → 2, 0.1 → 1).
                let shows_step = |d: &i32| {
                    let scaled = step * 10f64.powi(*d);
                    (scaled.round() - scaled).abs() < 1e-6
                };
                (1..=4).find(shows_step).unwrap_or(4) as usize
            };
            format!("{n:.decimals$}{unit}")
        }
        (Kind::Choice { .. }, Some(Value::Text(t))) => t.clone(),
        _ => String::new(),
    }
}

/// A value as JSON (non-finite numbers become null).
pub fn to_json(v: &Value) -> J {
    match v {
        Value::Bool(b) => J::Bool(*b),
        Value::Number(n) => serde_json::Number::from_f64(*n).map_or(J::Null, J::Number),
        Value::Text(t) => J::String(t.clone()),
    }
}

/// A JSON value back as a setting value (arrays, objects, null: none).
fn from_json(v: &J) -> Option<Value> {
    match v {
        J::Bool(b) => Some(Value::Bool(*b)),
        J::Number(n) => n.as_f64().map(Value::Number),
        J::String(s) => Some(Value::Text(s.clone())),
        _ => None,
    }
}

// ---- saving ----

/// Where `id`'s values are saved.
fn file(id: &str) -> String {
    format!("{DATA_DIR}/{id}.settings.json")
}

/// What `id` saved last time.
pub fn load_saved(id: &str) -> Map<String, J> {
    crate::user_files::read(&file(id))
        .and_then(|t| serde_json::from_str::<J>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Save `id`'s values (on top of what's saved, so settings a mod stops showing keep theirs).
fn save(id: &str) {
    let mut data = load_saved(id);
    with(|s| {
        if let Some((_, page)) = s.pages.iter().find(|(m, _)| m == id) {
            for i in page.iter().filter(|i| !i.key.is_empty()) {
                if let Some(v) = &i.value {
                    data.insert(i.key.clone(), to_json(v));
                }
            }
        }
    });
    let _ = godot::classes::DirAccess::make_dir_recursive_absolute(DATA_DIR);
    if let Err(e) = crate::user_files::write_atomic(&file(id), &J::Object(data).to_string()) {
        godot::global::godot_warn!("[mod {id}] can't save settings: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unitless slider kind.
    fn slider(min: f64, max: f64, step: f64) -> Kind {
        Kind::Slider { min, max, step, unit: String::new() }
    }

    /// Sliders clamp and snap; choices accept a known option or a 1-based index.
    #[test]
    fn values_are_made_to_fit() {
        assert_eq!(normalize(&slider(0.0, 1.0, 0.1), &Value::Number(0.33)), Some(Value::Number(0.3)));
        assert_eq!(normalize(&slider(0.0, 10.0, 1.0), &Value::Number(42.0)), Some(Value::Number(10.0)));
        assert_eq!(normalize(&Kind::Toggle, &Value::Number(1.0)), None);
        let choice = Kind::Choice { options: vec!["A".into(), "B".into()] };
        assert_eq!(normalize(&choice, &Value::Text("B".into())), Some(Value::Text("B".into())));
        assert_eq!(normalize(&choice, &Value::Text("C".into())), None);
        assert_eq!(normalize(&choice, &Value::Number(1.0)), Some(Value::Text("A".into())));
    }

    /// A saved value is used only if it still fits the control.
    #[test]
    fn saved_values_win_only_if_they_still_fit() {
        let choice = Kind::Choice { options: vec!["A".into(), "B".into()] };
        assert_eq!(initial(&choice, Some(&J::from("B")), Value::Text("A".into())), Value::Text("B".into()));
        assert_eq!(initial(&choice, Some(&J::from("gone")), Value::Text("A".into())), Value::Text("A".into()));
        assert_eq!(initial(&Kind::Toggle, None, Value::Bool(true)), Value::Bool(true));
    }

    /// Choice stepping wraps; slider text uses as many decimals as the step needs.
    #[test]
    fn choices_wrap_and_values_read_well() {
        let o: Vec<String> = vec!["A".into(), "B".into(), "C".into()];
        assert_eq!(step_choice(&o, Some(&Value::Text("A".into())), -1), Some(Value::Text("C".into())));
        assert_eq!(step_choice(&o, Some(&Value::Text("C".into())), 1), Some(Value::Text("A".into())));
        assert_eq!(display(&slider(0.0, 1.0, 0.05), Some(&Value::Number(0.25))), "0.25");
        assert_eq!(display(&Kind::Slider { min: 0.0, max: 100.0, step: 5.0, unit: "%".into() }, Some(&Value::Number(40.0))), "40%");
        assert_eq!(display(&Kind::Toggle, Some(&Value::Bool(false))), "Off");
    }
}
