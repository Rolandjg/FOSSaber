//! The Graphics setting: which of the arena's effects are drawn.
//!
//! Costly pieces join a Godot group when they're built: [`MEDIUM`] ones show from Medium up,
//! [`HIGH`] ones only on High.
//!
//! | | Low | Medium | High |
//! |---|---|---|---|
//! | Haze shafts around lasers, haze at the tunnel's end, mist far below the track | | ✓ | ✓ |
//! | Dust motes, blade lights | | ✓ | ✓ |
//! | Show lights on the cubes | 2 | 4 | 5 |

use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::game::settings::Graphics;

pub const MEDIUM: &str = "gfx_medium";
pub const HIGH: &str = "gfx_high";

/// Tag `node` so it shows only from `level` up.
pub fn tag<T: Inherits<Node>>(node: &mut Gd<T>, level: Graphics) {
    match level {
        Graphics::Low => {}
        Graphics::Medium => node.upcast_mut().add_to_group(MEDIUM),
        Graphics::High => node.upcast_mut().add_to_group(HIGH),
    }
}

/// Show and hide the tagged nodes for `quality`. `any` is any node in the scene tree.
pub fn apply(any: &Gd<Node>, quality: Graphics) {
    if !any.is_inside_tree() {
        return;
    }
    let tree = any.get_tree();
    for (group, on) in [(MEDIUM, quality != Graphics::Low), (HIGH, quality == Graphics::High)] {
        for node in tree.get_nodes_in_group(group).iter_shared() {
            if let Ok(mut n) = node.try_cast::<Node3D>() {
                n.set_visible(on);
            }
        }
    }
}
