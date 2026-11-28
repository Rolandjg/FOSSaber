//! Hover tracker for VR menu panels: notices hover changes so the menu can play hover sounds
//! and keyboard melodies. Hover visuals render inside the panel's own SubViewport (an earlier
//! version copied the button into a 3D slab, which lost the sharp composition-layer quality).

use godot::classes::{Button, Node3D};
use godot::prelude::*;

pub struct Pops {
    hovered: Option<InstanceId>,
}

impl Pops {
    /// No hover yet. The arguments are unused, kept for the call sites.
    pub fn new(_root: &mut Gd<Node3D>, _px: Vector2, _size_m: Vector2) -> Self {
        Self { hovered: None }
    }

    /// Clear hover tracking (the panel was hidden).
    pub fn clear(&mut self) {
        self.hovered = None;
    }

    /// Track the button under the pointer. Returns `true` when a new enabled, visible button
    /// just came under the pointer (so the menu plays its hover sound / keyboard melody).
    pub fn update(&mut self, _delta: f32, hovered: Option<Gd<Button>>, _down: bool) -> bool {
        let hovered = hovered.filter(|b| !b.is_disabled() && b.is_visible_in_tree());
        let id = hovered.as_ref().map(|b| b.instance_id());
        let entered = id.is_some() && id != self.hovered;
        self.hovered = id;
        entered
    }

    /// Buttons live flat on the panel's native composition layer, so plane hit-testing handles all clicks.
    pub fn hit(&self, _o: Vector3, _d: Vector3) -> Option<(f32, Vector2)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Pops;

    #[test]
    fn clear_resets_hover_state() {
        let mut pops = Pops { hovered: None };
        pops.clear();
        assert!(pops.hovered.is_none());
    }
}
