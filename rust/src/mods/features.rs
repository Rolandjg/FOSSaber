//! Who gets what when several mods are on: priority order and per-mod feature switches.
//!
//! The player lines the enabled mods up in the Mods menu (top = highest priority). Each mod's
//! API calls fall into a [`Feature`] (its notes, its sabers, its world, …). For an *exclusive*
//! feature only one mod gets it: the highest one in the order that adds it and that the player
//! hasn't switched it off for. Everyone else's calls for that feature are quietly ignored (their
//! world objects are built but hidden), so a mod's background and another mod's sabers can go
//! together. *Stacking* features (gameplay rules, render effects) apply from every mod that
//! has them switched on.
//!
//! Which features a mod adds is only known once its Lua has run, so the host remembers what each
//! mod used last time ([`Store::known`], saved with the enabled list). Gating during a load uses
//! that; if a load finds a mod using something new, the host loads once more with the full
//! picture (see [`finish_load`]).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

/// A group of mod API calls that can be owned or switched off per mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feature {
    Notes,
    Bombs,
    Sabers,
    Colors,
    Sounds,
    World,
    Gameplay,
    Effects,
}

impl Feature {
    pub const ALL: [Feature; 8] =
        [Feature::Notes, Feature::Bombs, Feature::Sabers, Feature::Colors, Feature::Sounds, Feature::World, Feature::Gameplay, Feature::Effects];

    /// The name saved in `user://mods.json`.
    pub fn key(self) -> &'static str {
        match self {
            Feature::Notes => "notes",
            Feature::Bombs => "bombs",
            Feature::Sabers => "sabers",
            Feature::Colors => "colors",
            Feature::Sounds => "sounds",
            Feature::World => "world",
            Feature::Gameplay => "gameplay",
            Feature::Effects => "effects",
        }
    }

    /// The name shown in the Mods menu.
    pub fn label(self) -> &'static str {
        match self {
            Feature::Notes => "Notes",
            Feature::Bombs => "Bombs",
            Feature::Sabers => "Sabers",
            Feature::Colors => "Colours",
            Feature::Sounds => "Sounds",
            Feature::World => "World",
            Feature::Gameplay => "Gameplay",
            Feature::Effects => "Effects",
        }
    }

    /// The feature saved under `k`.
    pub fn from_key(k: &str) -> Option<Feature> {
        Feature::ALL.into_iter().find(|f| f.key() == k)
    }

    /// Only one mod gets it (the rest stack).
    pub fn exclusive(self) -> bool {
        !matches!(self, Feature::Gameplay | Feature::Effects)
    }
}

/// A set of features (sorted, for stable saving).
pub type Set = BTreeSet<Feature>;

/// Priority order, switches and usage, shared by the host and the API.
#[derive(Default)]
struct Store {
    /// Enabled mods, highest priority first.
    order: Vec<String>,
    /// Features the player switched off, per mod.
    off: HashMap<String, Set>,
    /// What each mod used on its last full load.
    known: HashMap<String, Set>,
    /// What each mod has used since this load began.
    seen: HashMap<String, Set>,
    /// A load is running (new features wait for [`finish_load`] instead of joining `known`).
    loading: bool,
    /// `known` changed outside a load: the host should save it.
    dirty: bool,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

/// Run `f` on the store.
fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|s| f(&mut s.borrow_mut()))
}

/// The host's view of things, pushed before every load.
pub fn configure(order: &[String], off: &HashMap<String, Set>, known: &HashMap<String, Set>) {
    with(|s| {
        s.order = order.to_vec();
        s.off = off.clone();
        s.known = known.clone();
    });
}

/// A load is starting: forget what was seen last time.
pub fn begin_load() {
    with(|s| {
        s.seen.clear();
        s.loading = true;
    });
}

/// A load finished: what each loaded mod used becomes what it's known to use. Returns whether
/// that changed who owns anything (the host then loads again so gating is right from the start).
pub fn finish_load(loaded: &[String]) -> bool {
    with(|s| {
        s.loading = false;
        // Who gating assumed at the start of the load (from `known` alone).
        let known_owner = |f: Feature| {
            let known_user = |id: &&String| s.known.get(*id).is_some_and(|k| k.contains(&f)) && !is_off(s, id, f);
            s.order.iter().find(known_user).cloned()
        };
        let before: Vec<Option<String>> = Feature::ALL.iter().map(|&f| known_owner(f)).collect();
        let mut changed_sets = false;
        for id in loaded {
            let seen = s.seen.get(id).cloned().unwrap_or_default();
            if s.known.get(id) != Some(&seen) {
                s.known.insert(id.clone(), seen);
                changed_sets = true;
            }
        }
        if changed_sets {
            s.dirty = true;
        }
        // A second pass only matters where gating may have guessed wrong: an exclusive feature
        // whose owner changed and that more than one mod wants.
        if !changed_sets {
            return false;
        }
        Feature::ALL.iter().enumerate().any(|(i, &f)| {
            let owner_moved = owner_in(s, f) != before[i];
            let wanted_by = s.order.iter().filter(|id| uses(s, id, f) && !is_off(s, id, f)).count();
            f.exclusive() && owner_moved && wanted_by > 1
        })
    })
}

/// What each mod is known to use (for saving).
pub fn known() -> HashMap<String, Set> {
    with(|s| s.known.clone())
}

/// `known` grew since it was last saved (a mod used something new after loading).
pub fn take_dirty() -> bool {
    with(|s| std::mem::take(&mut s.dirty))
}

/// Whether `id` uses `f`, by last load's record or this load's calls.
fn uses(s: &Store, id: &str, f: Feature) -> bool {
    s.known.get(id).is_some_and(|k| k.contains(&f)) || s.seen.get(id).is_some_and(|k| k.contains(&f))
}

/// Whether the player switched `f` off for `id`.
fn is_off(s: &Store, id: &str, f: Feature) -> bool {
    s.off.get(id).is_some_and(|o| o.contains(&f))
}

/// The highest-priority mod using `f` with it switched on.
fn owner_in(s: &Store, f: Feature) -> Option<String> {
    s.order.iter().find(|id| uses(s, id, f) && !is_off(s, id, f)).cloned()
}

/// Whether `id` may change `f`: switched on, and the owner if `f` is exclusive.
fn allowed_in(s: &Store, id: &str, f: Feature) -> bool {
    if is_off(s, id, f) {
        return false;
    }
    if !f.exclusive() {
        return true;
    }
    match owner_in(s, f) {
        Some(o) => o == id,
        // Nobody known yet (this mod hasn't been seen using it either): let it through.
        None => true,
    }
}

/// Mod `id` is about to change feature `f`: note that it uses it, and say whether it may.
pub fn touch(id: &str, f: Feature) -> bool {
    with(|s| {
        s.seen.entry(id.to_string()).or_default().insert(f);
        // Outside a load, new use goes straight into `known` (and needs saving).
        if !s.loading && s.known.entry(id.to_string()).or_default().insert(f) {
            s.dirty = true;
        }
        allowed_in(s, id, f)
    })
}

/// Whether mod `id` may change feature `f`, without counting it as using it (resets).
pub fn allowed(id: &str, f: Feature) -> bool {
    with(|s| allowed_in(s, id, f))
}

/// The mod that gets exclusive feature `f` (or the first one with a stacking feature on).
pub fn owner(f: Feature) -> Option<String> {
    with(|s| owner_in(s, f))
}

/// What mod `id` adds (known or seen this load).
pub fn used_by(id: &str) -> Set {
    with(|s| {
        let mut out = s.known.get(id).cloned().unwrap_or_default();
        if let Some(seen) = s.seen.get(id) {
            out.extend(seen.iter().copied());
        }
        out
    })
}

/// Rank of `id` in the priority order (0 = top); mods not in it sort last.
pub fn rank(id: &str) -> usize {
    with(|s| s.order.iter().position(|o| o == id).unwrap_or(usize::MAX))
}

/// A feature set from a JSON array of keys (unknown keys are skipped).
pub fn parse_set(v: &serde_json::Value) -> Set {
    let Some(a) = v.as_array() else { return Set::default() };
    a.iter().filter_map(|x| x.as_str().and_then(Feature::from_key)).collect()
}

/// A feature set as a JSON array of keys.
pub fn set_json(s: &Set) -> serde_json::Value {
    serde_json::Value::Array(s.iter().map(|f| serde_json::Value::from(f.key())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Configure the store as the host would, with nothing seen yet.
    fn setup(order: &[&str], known: &[(&str, &[Feature])], off: &[(&str, &[Feature])]) {
        let order: Vec<String> = order.iter().map(|s| s.to_string()).collect();
        let k = known.iter().map(|(id, f)| (id.to_string(), f.iter().copied().collect())).collect();
        let o = off.iter().map(|(id, f)| (id.to_string(), f.iter().copied().collect())).collect();
        configure(&order, &o, &k);
        with(|s| s.seen.clear());
    }

    /// The top mod using an exclusive feature gets it.
    #[test]
    fn the_top_mod_wins_exclusive_features() {
        setup(&["farm", "jello"], &[("farm", &[Feature::World, Feature::Sabers]), ("jello", &[Feature::Sabers, Feature::Notes])], &[]);
        assert!(allowed("farm", Feature::Sabers));
        assert!(!allowed("jello", Feature::Sabers));
        assert!(allowed("jello", Feature::Notes));
        assert_eq!(owner(Feature::World).as_deref(), Some("farm"));
    }

    /// A switched-off feature goes to the next mod down.
    #[test]
    fn switching_a_feature_off_hands_it_down() {
        setup(&["farm", "jello"], &[("farm", &[Feature::Sabers]), ("jello", &[Feature::Sabers])], &[("farm", &[Feature::Sabers])]);
        assert!(!allowed("farm", Feature::Sabers));
        assert!(allowed("jello", Feature::Sabers));
        assert_eq!(owner(Feature::Sabers).as_deref(), Some("jello"));
    }

    /// Stacking features apply from every mod that has them on.
    #[test]
    fn stacking_features_apply_from_everyone_on() {
        setup(&["a", "b"], &[("a", &[Feature::Effects]), ("b", &[Feature::Effects])], &[("b", &[Feature::Gameplay])]);
        assert!(allowed("a", Feature::Effects) && allowed("b", Feature::Effects));
        assert!(!allowed("b", Feature::Gameplay));
    }

    /// New, uncontested features don't force a reload.
    #[test]
    fn a_feature_nobody_else_wants_needs_no_second_load() {
        setup(&["a", "b"], &[], &[]);
        begin_load();
        assert!(touch("b", Feature::World));
        assert!(touch("a", Feature::Sabers));
        assert!(!finish_load(&["a".into(), "b".into()]));
    }

    /// A newly discovered contest for an exclusive feature forces one reload.
    #[test]
    fn a_new_rival_triggers_a_second_load() {
        // Loaded bottom first: "low" grabs the sabers before "top" is known to have them.
        setup(&["top", "low"], &[], &[]);
        begin_load();
        assert!(touch("low", Feature::Sabers));
        assert!(touch("top", Feature::Sabers));
        assert!(finish_load(&["top".into(), "low".into()]));
        // Second pass: the lower mod is turned away from the start.
        begin_load();
        assert!(!touch("low", Feature::Sabers));
        assert!(touch("top", Feature::Sabers));
        assert!(!finish_load(&["top".into(), "low".into()]));
    }
}
