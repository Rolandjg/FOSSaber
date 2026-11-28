//! Floating hit feedback: the cut's score (colour-coded by how good it was), or a symbol for a
//! mistake: a red X for a miss, a yellow dash for a wrong-direction cut, a red dash for the
//! wrong colour.
//!
//! A cut's text appears straight away with the points known so far and finishes once the
//! follow-through has been rated; then it floats off and fades. Pooled Label3Ds, no allocation
//! during play once the pool has grown.

use godot::classes::base_material_3d::BillboardMode;
use godot::classes::label_3d::DrawFlags;
use godot::classes::{Label3D, Node3D};
use godot::prelude::*;

use crate::fonts::{configure_label_3d, hud_font};

const POOL_MAX: usize = 24;
/// Seconds a finished popup stays before it is gone (it fades over the last part).
const LIFETIME: f32 = 0.72;
const FADE: f32 = 0.34;
/// Elastic pop-in duration (s).
const POP_IN: f32 = 0.095;
/// Drift (m/s): away from the player and slightly up.
const DRIFT: Vector3 = Vector3::new(0.0, 0.28, -1.35);
/// Text appears this far beyond the cut (further from the player), so it isn't in your face.
pub const AHEAD: Vector3 = Vector3::new(0.0, 0.15, -1.2);

/// Handle to a popup that may be updated later. Stale handles (recycled popup) are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupId {
    index: usize,
    generation: u32,
}

struct Popup {
    label: Gd<Label3D>,
    position: Vector3,
    color: Color,
    base_scale: f32,
    /// Total elapsed life since spawn (drives the punch-in scale curve).
    elapsed: f32,
    /// Seconds since the text became final (`None` while the score is still counting).
    age: Option<f32>,
    live: bool,
    generation: u32,
    born: u64,
}

#[derive(Default)]
pub struct HitPopups {
    popups: Vec<Popup>,
    spawned: u64,
}

/// Colour for a finished cut's score (0..115).
pub fn score_color(total: u32) -> Color {
    match total {
        115 => Color::from_rgb(0.75, 0.98, 1.0),
        110.. => Color::from_rgb(1.0, 0.96, 0.72),
        105.. => Color::from_rgb(1.0, 0.84, 0.32),
        100.. => Color::from_rgb(0.45, 1.0, 0.52),
        90.. => Color::from_rgb(0.95, 0.95, 0.32),
        80.. => Color::from_rgb(1.0, 0.6, 0.22),
        _ => Color::from_rgb(1.0, 0.35, 0.35),
    }
}

/// Emphasis scale for a finished score (perfect 115s and 110+ cuts punch slightly larger).
fn score_scale(text: &str) -> f32 {
    match text.parse::<u32>() {
        Ok(115) => 1.24,
        Ok(110..) => 1.12,
        Ok(105..) => 1.05,
        _ => 1.0,
    }
}

/// Elastic punch-in curve: 0.55 → 1.16 → 1.0 over [`POP_IN`] seconds.
fn pop_scale(elapsed: f32) -> f32 {
    if elapsed >= POP_IN {
        return 1.0;
    }
    let u = (elapsed / POP_IN).clamp(0.0, 1.0);
    let overshoot = (u * std::f32::consts::PI).sin() * 0.22;
    0.58 + 0.42 * u + overshoot
}

pub const PENDING_COLOR: Color = Color::from_rgba(0.85, 0.85, 0.9, 0.75);
pub const BAD_COLOR: Color = Color::from_rgb(1.0, 0.25, 0.25);
pub const MISS_COLOR: Color = Color::from_rgb(1.0, 0.2, 0.2);
pub const WRONG_DIRECTION_COLOR: Color = Color::from_rgb(1.0, 0.85, 0.15);
pub const WRONG_COLOR_COLOR: Color = Color::from_rgb(1.0, 0.2, 0.2);

const TEXT_SIZE: i32 = 64;
const MARK_SIZE: i32 = 130;

/// A mistake, shown as a symbol instead of a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Miss,
    WrongDirection,
    WrongColor,
}

impl Mark {
    /// Text shown for this mark.
    fn glyph(self) -> &'static str {
        match self {
            Mark::Miss => "X",
            Mark::WrongDirection | Mark::WrongColor => "—",
        }
    }

    /// Colour of this mark.
    fn color(self) -> Color {
        match self {
            Mark::Miss => MISS_COLOR,
            Mark::WrongDirection => WRONG_DIRECTION_COLOR,
            Mark::WrongColor => WRONG_COLOR_COLOR,
        }
    }
}

impl HitPopups {
    /// Show `text` at `position` (parent space). `finished` popups start fading right away.
    pub fn spawn(&mut self, parent: &mut Gd<Node3D>, position: Vector3, text: &str, color: Color, finished: bool) -> PopupId {
        self.spawn_sized(parent, position, text, color, finished, TEXT_SIZE)
    }

    /// Show a mistake's symbol at `position`; it fades right away.
    pub fn spawn_mark(&mut self, parent: &mut Gd<Node3D>, position: Vector3, mark: Mark) {
        self.spawn_sized(parent, position, mark.glyph(), mark.color(), true, MARK_SIZE);
    }

    /// Show `text` at `position` with font `size`; `finished` popups also fade out.
    fn spawn_sized(&mut self, parent: &mut Gd<Node3D>, position: Vector3, text: &str, color: Color, finished: bool, size: i32) -> PopupId {
        let index = self.acquire(parent);
        self.spawned += 1;
        let p = &mut self.popups[index];
        p.generation = p.generation.wrapping_add(1);
        p.position = position + AHEAD;
        p.color = color;
        p.base_scale = if finished { score_scale(text) } else { 1.0 };
        p.elapsed = 0.0;
        p.age = finished.then_some(0.0);
        p.live = true;
        p.born = self.spawned;
        p.label.set_text(text);
        p.label.set_font_size(size);
        p.label.set_outline_size((size / 14).clamp(3, 8));
        p.label.set_position(p.position);
        p.label.set_scale(Vector3::splat(p.base_scale * pop_scale(0.0)));
        apply_color(&mut p.label, color, 1.0);
        p.label.set_visible(true);
        PopupId { index, generation: p.generation }
    }

    /// Change a popup's text; `finished` starts its float-away.
    pub fn update(&mut self, id: PopupId, text: &str, color: Color, finished: bool) {
        let Some(p) = self.popups.get_mut(id.index).filter(|p| p.live && p.generation == id.generation) else { return };
        p.label.set_text(text);
        p.color = color;
        if finished {
            let s = score_scale(text);
            if s > p.base_scale {
                // Re-trigger a crisp final pop for 110+ / 115 finishes.
                p.elapsed = POP_IN * 0.35;
            }
            p.base_scale = s;
            if p.age.is_none() {
                p.age = Some(0.0);
            }
        }
        apply_color(&mut p.label, color, 1.0);
    }

    /// Advance all live popups: scale punch, then drift and fade for finished ones.
    pub fn step(&mut self, dt: f32) {
        for p in self.popups.iter_mut().filter(|p| p.live) {
            p.elapsed += dt;
            let scale = p.base_scale * pop_scale(p.elapsed);
            let Some(age) = p.age.as_mut() else {
                p.label.set_scale(Vector3::splat(scale));
                continue;
            };
            *age += dt;
            let age = *age;
            if age >= LIFETIME {
                p.live = false;
                p.label.set_visible(false);
                continue;
            }
            // Ease-out drift: quick initial separation, gliding softly as it fades.
            let ease = (1.0 - (age / LIFETIME) * 0.55).max(0.35);
            p.position += DRIFT * (dt * ease);
            p.label.set_position(p.position);
            let fade_out = ((LIFETIME - age) / FADE).min(1.0);
            p.label.set_scale(Vector3::splat(scale * (0.9 + 0.1 * fade_out)));
            apply_color(&mut p.label, p.color, fade_out * fade_out);
        }
    }

    /// Hide all popups.
    pub fn clear(&mut self) {
        for p in self.popups.iter_mut() {
            p.live = false;
            p.label.set_visible(false);
        }
    }

    /// Index of a free popup slot: an idle one, the oldest when full, else a new label.
    fn acquire(&mut self, parent: &mut Gd<Node3D>) -> usize {
        if let Some(i) = self.popups.iter().position(|p| !p.live) {
            return i;
        }
        if self.popups.len() >= POOL_MAX {
            // Recycle the oldest.
            return (0..self.popups.len()).min_by_key(|&i| self.popups[i].born).unwrap();
        }
        let mut label = Label3D::new_alloc();
        if let Some(font) = hud_font() {
            label.set_font(&font);
        }
        label.set_pixel_size(0.0016);
        label.set_font_size(TEXT_SIZE);
        label.set_outline_size((TEXT_SIZE / 14).clamp(3, 8));
        label.set_billboard_mode(BillboardMode::ENABLED);
        label.set_draw_flag(DrawFlags::DISABLE_DEPTH_TEST, true);
        configure_label_3d(&mut label);
        label.set_render_priority(10);
        label.set_outline_render_priority(9);
        label.set_visible(false);
        parent.add_child(&label);
        self.popups.push(Popup {
            label,
            position: Vector3::ZERO,
            color: Color::WHITE,
            base_scale: 1.0,
            elapsed: 0.0,
            age: None,
            live: false,
            generation: 0,
            born: 0,
        });
        self.popups.len() - 1
    }
}

/// Tint label and outline, scaled by `alpha`.
fn apply_color(label: &mut Gd<Label3D>, c: Color, alpha: f32) {
    label.set_modulate(Color::from_rgba(c.r, c.g, c.b, c.a * alpha));
    label.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.04, 0.62 * c.a * alpha));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_scale_punches_and_settles() {
        assert!(pop_scale(0.0) < 0.7);
        assert!(pop_scale(POP_IN * 0.5) > 1.0);
        assert_eq!(pop_scale(POP_IN), 1.0);
        assert!(score_scale("115") > score_scale("110"));
        assert!(score_scale("110") > score_scale("100"));
        assert_eq!(score_scale("X"), 1.0);
    }
}
