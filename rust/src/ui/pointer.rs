//! Saber pointers for the VR menus. Each saber casts a laser along its blade; where it meets a
//! panel it moves the panel's "mouse". Two ways to click:
//!
//! - **Trigger** (controllers): press and release.
//! - **Poke** (works with bare hands too): push the blade tip through the panel, then pull it
//!   back. The tip has to be in front of the panel first, so a blade that is already through a
//!   panel when it appears doesn't click anything.
//!
//! Only the active pointer (the one that clicked last) moves the mouse, so two lasers on one
//! panel don't fight over the hover.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{MeshInstance3D, Node3D, QuadMesh, ShaderMaterial};
use godot::prelude::*;

use super::panel::VrPanel;
use crate::mesh_build::shader_material;

/// The tip must come this far out in front of the panel to arm a poke (m).
const ARM_MARGIN: f32 = 0.01;
/// A poke presses once the tip is this deep, and lets go when it's back within the release depth.
const PRESS_DEPTH: f32 = 0.02;
const RELEASE_DEPTH: f32 = 0.005;
/// Laser length when it hits nothing.
const IDLE_LASER: f32 = 1.2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Poke {
    armed: bool,
    poking: bool,
}

impl Poke {
    /// `hit` is the distance from the blade base to the panel along the blade (`None`: not on a
    /// panel), `blade` the blade's length. Returns whether the poke is pressed.
    pub fn update(&mut self, hit: Option<f32>, blade: f32) -> bool {
        let Some(d) = hit else {
            *self = Self::default();
            return false;
        };
        let depth = blade - d;
        if depth < -ARM_MARGIN {
            self.armed = true;
        }
        if self.poking {
            if depth < RELEASE_DEPTH {
                self.poking = false;
                // Pulled back out: ready for the next poke once the tip clears the margin again.
                self.armed = false;
            }
        } else if self.armed && depth > PRESS_DEPTH {
            self.poking = true;
        }
        self.poking
    }
}

pub struct Pointer {
    laser: Gd<MeshInstance3D>,
    cursor: Gd<MeshInstance3D>,
    laser_mat: Gd<ShaderMaterial>,
    cursor_mat: Gd<ShaderMaterial>,
    /// Trigger held (controllers).
    pub trigger: bool,
    poke: Poke,
    /// Panel the pointer is on.
    on: Option<usize>,
    /// Panel the click started on.
    down_on: Option<usize>,
    was_down: bool,
}

impl Pointer {
    /// Build the laser beam and cursor dot, tinted `color`, under `parent`.
    pub fn new(parent: &mut Gd<Node3D>, color: Color) -> Self {
        let mut laser_mat = shader_material("pointer_laser.gdshader");
        let cv = Vector3::new(color.r, color.g, color.b).to_variant();
        laser_mat.set_shader_parameter("color", &cv);

        // A 1 × 1 ribbon along local Y; the shader turns it to the eye and draws the round beam
        // (its radii live there). Rows along the length let it widen with distance.
        let mut beam = QuadMesh::new_gd();
        beam.set_size(Vector2::new(1.0, 1.0));
        beam.set_subdivide_depth(7);
        let mut laser = MeshInstance3D::new_alloc();
        laser.set_mesh(&beam);
        laser.set_material_override(&laser_mat);
        laser.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        laser.set_as_top_level(true);
        laser.set_visible(false);
        parent.add_child(&laser);

        let mut dot = QuadMesh::new_gd();
        dot.set_size(Vector2::splat(0.036));
        let mut cursor_mat = shader_material("pointer_dot.gdshader");
        cursor_mat.set_shader_parameter("color", &cv);
        let mut cursor = MeshInstance3D::new_alloc();
        cursor.set_mesh(&dot);
        cursor.set_material_override(&cursor_mat);
        cursor.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        cursor.set_as_top_level(true);
        cursor.set_visible(false);
        parent.add_child(&cursor);

        Self {
            laser,
            cursor,
            laser_mat,
            cursor_mat,
            trigger: false,
            poke: Poke::default(),
            on: None,
            down_on: None,
            was_down: false,
        }
    }

    /// Retint laser and cursor.
    pub fn set_color(&mut self, c: Color) {
        let cv = Vector3::new(c.r, c.g, c.b).to_variant();
        self.laser_mat.set_shader_parameter("color", &cv);
        self.cursor_mat.set_shader_parameter("color", &cv);
    }

    /// Hide the laser and let go of everything.
    pub fn hide(&mut self, panels: &mut [VrPanel]) {
        self.release_all(panels);
        self.poke = Poke::default();
        self.laser.set_visible(false);
        self.cursor.set_visible(false);
    }

    /// Leave whichever panels this pointer was pressing or hovering.
    fn release_all(&mut self, panels: &mut [VrPanel]) {
        if let Some(j) = self.down_on.take() {
            panels[j].leave();
        }
        if let Some(j) = self.on.take() {
            panels[j].leave();
        }
        self.was_down = false;
    }

    /// One frame with the blade from `base` to `tip` (world space). Only an `active` pointer
    /// sends input. Returns true when this pointer started a click (and should become active).
    pub fn update(&mut self, base: Vector3, tip: Vector3, panels: &mut [VrPanel], active: bool) -> bool {
        let blade = (tip - base).length();
        let Some(dir) = (tip - base).try_normalized() else {
            self.hide(panels);
            return false;
        };
        let hit = panels
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.hit(base, dir).map(|(d, px)| (i, d, px)))
            .min_by(|a, b| a.1.total_cmp(&b.1));

        let poking = self.poke.update(hit.map(|h| h.1), blade);
        let down = self.trigger || poking;
        let clicked = down && !self.was_down && hit.is_some();

        // Draw the laser from the tip (or the base, while poking) out to the panel.
        let (start, end) = match hit {
            Some((_, d, _)) if d > blade => (tip, base + dir * d),
            Some((_, d, _)) => (base, base + dir * d),
            None => (tip, tip + dir * IDLE_LASER),
        };
        self.place_laser(start, end, hit.is_some());

        if !(active || clicked) {
            if self.on.is_some() || self.down_on.is_some() {
                self.release_all(panels);
            }
            self.was_down = down;
            return false;
        }

        match hit {
            Some((i, _, px)) => {
                if self.on != Some(i) {
                    if let Some(j) = self.on {
                        panels[j].leave();
                    }
                    self.on = Some(i);
                }
                if down && !self.was_down {
                    panels[i].press(px);
                    self.down_on = Some(i);
                } else if !down && self.was_down {
                    match self.down_on.take() {
                        Some(j) if j == i => panels[i].release(px),
                        Some(j) => panels[j].leave(),
                        None => {}
                    }
                } else {
                    panels[i].hover(px);
                }
            }
            None => {
                if self.on.is_some() || self.down_on.is_some() {
                    self.release_all(panels);
                }
            }
        }
        self.was_down = down;
        clicked
    }

    /// Stretch the laser from `start` to `end`; hidden when too short.
    fn place_laser(&mut self, start: Vector3, end: Vector3, on_panel: bool) {
        let len = (end - start).length();
        let on_panel_f = if on_panel { 1.0f32 } else { 0.0 };
        self.laser_mat.set_shader_parameter("on_panel", &on_panel_f.to_variant());
        if len < 0.005 {
            self.laser.set_visible(false);
        } else {
            // The beam quad runs along local Y (-0.5 at the hand, +0.5 at the end); map Y along start -> end.
            let y = (end - start) / len;
            let helper = if y.y.abs() > 0.95 { Vector3::RIGHT } else { Vector3::UP };
            let x = helper.cross(y).normalized();
            let z = x.cross(y);
            let basis = Basis::from_cols(x, y * len, z);
            self.laser.set_global_transform(Transform3D::new(basis, (start + end) * 0.5));
            self.laser.set_visible(true);
        }
        self.cursor.set_visible(on_panel);
        if on_panel {
            // Face back along the laser toward the player so the reticle quad is always clear.
            let z = (start - end).normalized_or_zero();
            let helper = if z.y.abs() > 0.95 { Vector3::RIGHT } else { Vector3::UP };
            let x = helper.cross(z).normalized();
            let y = z.cross(x);
            self.cursor.set_global_transform(Transform3D::new(Basis::from_cols(x, y, z), end + z * 0.004));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poke_needs_the_tip_in_front_first() {
        let mut p = Poke::default();
        // Blade already 5 cm through the panel when it shows up: nothing.
        assert!(!p.update(Some(0.95), 1.0));
        // Pull back out in front, then push through.
        assert!(!p.update(Some(1.05), 1.0));
        assert!(!p.update(Some(0.99), 1.0), "1 cm deep isn't a press yet");
        assert!(p.update(Some(0.97), 1.0));
        assert!(p.update(Some(0.99), 1.0), "held until it's nearly out");
        assert!(!p.update(Some(1.0), 1.0));
        // Needs re-arming before the next press.
        assert!(!p.update(Some(0.95), 1.0));
        assert!(!p.update(Some(1.02), 1.0));
        assert!(p.update(Some(0.95), 1.0));
    }

    #[test]
    fn poke_resets_off_panel() {
        let mut p = Poke::default();
        p.update(Some(1.1), 1.0);
        assert!(p.update(Some(0.9), 1.0));
        assert!(!p.update(None, 1.0));
        assert!(!p.update(Some(0.9), 1.0));
    }
}
