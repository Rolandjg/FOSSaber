//! In-game HUD, all gathered round the energy bar under the track so nothing needs a glance
//! away from the notes: combo and multiplier on the bar's left, score, percentage and rank on
//! its right, the multiplier's progress as a sleek bar under the energy bar.
//!
//! Styled in the game's minimal glowing-border aesthetic: a clean translucent dark glass ribbon
//! framed by a crisp glowing white border (`hud_card.gdshader`), bold geometric Exo 2 typography,
//! glowing glass bars (`hud_bar.gdshader`), fluid per-frame score roll-up, rank color coding,
//! multiplier pop, and combo pop/shake.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Label3D, MeshInstance3D, Node3D, QuadMesh, ShaderMaterial};
use godot::global::{HorizontalAlignment, VerticalAlignment};
use godot::prelude::*;

use crate::fonts::{configure_label_3d, hud_font};
use crate::game::score::{Rank, ScoreKeeper};
use crate::mesh_build::shader_material;

const PX: f32 = 0.0015;
const ENERGY_W: f32 = 1.0;
const ENERGY_H: f32 = 0.042;
const MULT_H: f32 = 0.017;
/// Gap between the bars' ends and the text either side.
const SIDE_GAP: f32 = 0.08;
/// Seconds of the combo's pop (grow), multiplier pop, and break flash.
const POP_TIME: f32 = 0.18;
const MULT_POP_TIME: f32 = 0.28;
const BREAK_TIME: f32 = 0.5;

const TEXT: Color = Color::from_rgb(1.0, 1.0, 1.0);
const DIM: Color = Color::from_rgba(0.80, 0.86, 0.96, 0.84);
const BROKEN: Color = Color::from_rgb(1.0, 0.30, 0.34);
const WHITE_BORDER: Color = Color::from_rgb(0.95, 0.97, 1.0);

struct Bar {
    mat: Gd<ShaderMaterial>,
    shown: f32,
}

impl Bar {
    /// A bar quad under `panel` using the hud_bar shader, starting empty.
    fn new(panel: &mut Gd<Node3D>, center: Vector3, width: f32, height: f32, color: Color) -> Self {
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::new(width, height));
        let mut mat = shader_material("hud_bar.gdshader");
        mat.set_shader_parameter("aspect", &(width / height).to_variant());
        mat.set_shader_parameter("fill", &0.0f32.to_variant());
        mat.set_shader_parameter("fill_color", &color.to_variant());
        let mut mesh = MeshInstance3D::new_alloc();
        mesh.set_mesh(&quad);
        mesh.set_material_override(&mat);
        mesh.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        mesh.set_position(center);
        panel.add_child(&mesh);
        Self { mat, shown: 0.0 }
    }

    /// Jump straight to `fraction`.
    fn set_immediate(&mut self, fraction: f32, color: Color, danger: f32, shimmer: f32) {
        self.shown = fraction.clamp(0.0, 1.0);
        self.upload(color, danger, shimmer);
    }

    /// Ease toward `target` (rate 14/s), snapping when within 0.2%.
    fn step(&mut self, target: f32, color: Color, danger: f32, shimmer: f32, dt: f32) {
        let target = target.clamp(0.0, 1.0);
        self.shown += (target - self.shown) * (14.0 * dt).min(1.0);
        if (self.shown - target).abs() < 0.002 {
            self.shown = target;
        }
        self.upload(color, danger, shimmer);
    }

    /// Send fill, colour and effect levels to the shader.
    fn upload(&mut self, color: Color, danger: f32, shimmer: f32) {
        self.mat.set_shader_parameter("fill", &self.shown.to_variant());
        self.mat.set_shader_parameter("fill_color", &color.to_variant());
        self.mat.set_shader_parameter("danger", &danger.clamp(0.0, 1.0).to_variant());
        self.mat.set_shader_parameter("shimmer", &shimmer.clamp(0.0, 1.0).to_variant());
    }
}

pub struct ScoreHud {
    score: Gd<Label3D>,
    accuracy: Gd<Label3D>,
    combo: Gd<Label3D>,
    combo_caption: Gd<Label3D>,
    multiplier_text: Gd<Label3D>,
    status: Gd<Label3D>,
    multiplier: Bar,
    energy: Bar,
    plate_mat: Gd<ShaderMaterial>,
    shown_combo: u32,
    shown_multiplier: u32,
    displayed_score: f64,
    shown_score_int: u64,
    /// Seconds left of the combo's pop / multiplier pop / break flash.
    pop: f32,
    mult_pop: f32,
    broke: f32,
}

/// A 3D label under `parent` at `at`; `display` uses the HUD display font.
fn label(parent: &mut Gd<Node3D>, at: Vector3, font_size: i32, h: HorizontalAlignment, v: VerticalAlignment, display: bool) -> Gd<Label3D> {
    let mut l = Label3D::new_alloc();
    if display {
        if let Some(font) = hud_font() {
            l.set_font(&font);
        }
    }
    l.set_pixel_size(PX);
    l.set_font_size(font_size);
    // Clean, razor-minimal dark edge for crispness without a heavy cartoony stroke.
    l.set_outline_size((font_size / 22).clamp(2, 5));
    l.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.04, 0.62));
    l.set_horizontal_alignment(h);
    l.set_vertical_alignment(v);
    configure_label_3d(&mut l);
    l.set_position(at);
    parent.add_child(&l);
    l
}

/// Energy bar colour: green when healthy, through yellow to red when nearly empty.
pub fn energy_color(e: f32) -> Color {
    let red = Color::from_rgb(1.0, 0.24, 0.28);
    let yellow = Color::from_rgb(1.0, 0.85, 0.24);
    let green = Color::from_rgb(0.30, 0.96, 0.62);
    if e < 0.3 {
        red.lerp(yellow, (e / 0.3) as f64)
    } else {
        yellow.lerp(green, ((e - 0.3) / 0.4).min(1.0) as f64)
    }
}

/// Multiplier colour by its value: white, then cooler and brighter up to ×8.
fn multiplier_color(m: u32) -> Color {
    match m {
        8.. => Color::from_rgb(0.75, 0.94, 1.0),
        4.. => Color::from_rgb(0.45, 0.86, 1.0),
        2.. => Color::from_rgb(0.55, 0.98, 0.72),
        _ => TEXT,
    }
}

/// Rank colour coding for accuracy & results panels.
pub fn rank_color(rank: Rank) -> Color {
    match rank {
        Rank::SS => Color::from_rgb(1.0, 0.94, 0.56),
        Rank::S => Color::from_rgb(0.50, 0.92, 1.0),
        Rank::A => Color::from_rgb(0.48, 0.98, 0.64),
        Rank::B => Color::from_rgb(1.0, 0.80, 0.36),
        Rank::C => Color::from_rgb(1.0, 0.56, 0.36),
        Rank::D | Rank::E => Color::from_rgb(1.0, 0.36, 0.40),
    }
}

impl ScoreHud {
    /// Builds the HUD under `anchor`, whose origin is the energy bar's centre.
    pub fn new(anchor: &mut Gd<Node3D>) -> Self {
        use HorizontalAlignment as H;
        use VerticalAlignment as V;

        // Clean translucent glass backing ribbon with a minimal glowing white border.
        let (plate_w, plate_h) = (2.28_f32, 0.44_f32);
        let mut plate_mesh = QuadMesh::new_gd();
        plate_mesh.set_size(Vector2::new(plate_w, plate_h));
        let mut plate_mat = shader_material("hud_card.gdshader");
        plate_mat.set_shader_parameter("aspect", &(plate_w / plate_h).to_variant());
        plate_mat.set_shader_parameter("chamfer", &0.14f32.to_variant());
        plate_mat.set_shader_parameter("glow_pad", &0.10f32.to_variant());
        plate_mat.set_shader_parameter("bg_top", &Color::from_rgba(0.010, 0.014, 0.028, 0.40).to_variant());
        plate_mat.set_shader_parameter("bg_bottom", &Color::from_rgba(0.006, 0.009, 0.020, 0.48).to_variant());
        plate_mat.set_shader_parameter("accent", &WHITE_BORDER.to_variant());
        plate_mat.set_shader_parameter("accent2", &WHITE_BORDER.to_variant());
        plate_mat.set_shader_parameter("border_gain", &0.92f32.to_variant());
        let mut plate = MeshInstance3D::new_alloc();
        plate.set_mesh(&plate_mesh);
        plate.set_material_override(&plate_mat);
        plate.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        plate.set_position(Vector3::new(0.0, 0.005, -0.014));
        anchor.add_child(&plate);

        let left = -ENERGY_W * 0.5 - SIDE_GAP;
        let right = ENERGY_W * 0.5 + SIDE_GAP;
        let mut energy = Bar::new(anchor, Vector3::new(0.0, 0.004, 0.0), ENERGY_W, ENERGY_H, energy_color(0.5));
        energy.set_immediate(0.5, energy_color(0.5), 0.0, 0.0);
        let multiplier = Bar::new(anchor, Vector3::new(0.0, -0.046, 0.0), ENERGY_W, MULT_H, TEXT);

        let multiplier_text = label(anchor, Vector3::new(left, 0.070, 0.0), 62, H::RIGHT, V::BOTTOM, true);
        let combo = label(anchor, Vector3::new(left, 0.0, 0.0), 124, H::RIGHT, V::CENTER, true);
        let mut combo_caption = label(anchor, Vector3::new(left, -0.088, 0.0), 34, H::RIGHT, V::TOP, false);
        combo_caption.set_text("COMBO");
        combo_caption.set_modulate(DIM);

        let score = label(anchor, Vector3::new(right, 0.014, 0.0), 96, H::LEFT, V::CENTER, true);
        let mut accuracy = label(anchor, Vector3::new(right, -0.075, 0.0), 50, H::LEFT, V::TOP, false);
        accuracy.set_modulate(DIM);
        let status = label(anchor, Vector3::new(0.0, -0.076, 0.0), 38, H::CENTER, V::TOP, true);

        let mut hud = Self {
            score,
            accuracy,
            combo,
            combo_caption,
            multiplier_text,
            status,
            multiplier,
            energy,
            plate_mat,
            shown_combo: u32::MAX,
            shown_multiplier: u32::MAX,
            displayed_score: 0.0,
            shown_score_int: u64::MAX,
            pop: 0.0,
            mult_pop: 0.0,
            broke: 0.0,
        };
        hud.set_combo(0, 1);
        hud
    }

    /// The slower-changing parts (accuracy, rank colour, status), a few times a second.
    pub fn update(&mut self, s: &ScoreKeeper, judged: usize) {
        if judged == 0 {
            self.accuracy.set_text("");
            self.accuracy.set_modulate(DIM);
        } else {
            let rank = s.rank();
            let fc = if s.full_combo() && s.good > 0 { "  FC" } else { "" };
            self.accuracy.set_text(&format!("{:.1}%  {}{fc}", s.fraction() * 100.0, rank.label()));
            self.accuracy.set_modulate(rank_color(rank));
        }
        let (status, color) = if s.failed {
            ("FAILED", BROKEN)
        } else if s.no_fail {
            ("NO FAIL", DIM)
        } else {
            ("", TEXT)
        };
        self.status.set_text(status);
        self.status.set_modulate(color);
    }

    /// Every frame: combo, multiplier, fluid score roll-up, and smooth glowing bar transitions.
    pub fn step(&mut self, s: &ScoreKeeper, dt: f32) {
        // Smooth score roll-up (instant reset to 0 on restart).
        let target_score = s.score as f64;
        if target_score < self.displayed_score {
            self.displayed_score = target_score;
        } else {
            let diff = target_score - self.displayed_score;
            self.displayed_score += diff * (18.0 * dt as f64).min(1.0);
            if diff < 2.0 {
                self.displayed_score = target_score;
            }
        }
        let shown_int = self.displayed_score.round() as u64;
        if shown_int != self.shown_score_int {
            self.shown_score_int = shown_int;
            self.score.set_text(&group_thousands(shown_int));
        }

        let m = s.multiplier.value();
        if s.combo != self.shown_combo || m != self.shown_multiplier {
            if s.combo > self.shown_combo && self.shown_combo != u32::MAX {
                self.pop = POP_TIME;
            } else if s.combo < self.shown_combo && self.shown_combo > 0 && self.shown_combo != u32::MAX {
                self.broke = BREAK_TIME;
            }
            if m > self.shown_multiplier && self.shown_multiplier != u32::MAX {
                self.mult_pop = MULT_POP_TIME;
            }
            self.set_combo(s.combo, m);
        }

        let danger = if s.energy < 0.28 { (1.0 - s.energy / 0.28).clamp(0.0, 1.0) } else { 0.0 };
        let full_shimmer = if s.energy >= 0.99 { 1.0 } else { 0.0 };
        self.energy.step(s.energy, energy_color(s.energy), danger, full_shimmer, dt);
        let mult_shimmer = if m >= 8 { 1.0 } else { 0.0 };
        self.multiplier.step(s.multiplier.progress(), multiplier_color(m), 0.0, mult_shimmer, dt);

        self.pop = (self.pop - dt).max(0.0);
        self.mult_pop = (self.mult_pop - dt).max(0.0);
        self.broke = (self.broke - dt).max(0.0);
        let p = self.pop / POP_TIME;
        let grow = 1.0 + 0.24 * p * p;
        let mp = self.mult_pop / MULT_POP_TIME;
        let mgrow = 1.0 + 0.36 * mp * mp;
        let shake = if self.broke > 0.0 { (self.broke * 62.0).sin() * 0.012 * (self.broke / BREAK_TIME) } else { 0.0 };
        let left = -ENERGY_W * 0.5 - SIDE_GAP;
        self.combo.set_scale(Vector3::splat(grow));
        self.combo.set_position(Vector3::new(left + shake, 0.0, 0.0));
        self.multiplier_text.set_scale(Vector3::splat(mgrow));
        let red = self.broke / BREAK_TIME;
        self.combo.set_modulate(TEXT.lerp(BROKEN, red as f64));
        self.combo_caption.set_modulate(DIM.lerp(BROKEN, red as f64));
        // Clean white border gently warms to crimson only on low energy or combo break.
        let card_alert = (danger * 0.85).max(red * 0.9);
        let card_shimmer = if s.full_combo() && s.good >= 12 {
            0.65_f32
        } else if m >= 8 {
            0.30_f32
        } else {
            0.0_f32
        };
        self.plate_mat.set_shader_parameter("alert", &card_alert.to_variant());
        self.plate_mat.set_shader_parameter("shimmer", &card_shimmer.to_variant());
    }

    /// Show `combo` and its multiplier.
    fn set_combo(&mut self, combo: u32, multiplier: u32) {
        self.combo.set_text(&combo.to_string());
        self.multiplier_text.set_text(&format!("×{multiplier}"));
        self.multiplier_text.set_modulate(multiplier_color(multiplier));
        self.shown_combo = combo;
        self.shown_multiplier = multiplier;
    }
}

/// "   Bombs 2   Walls 1", or nothing when no bomb or wall was hit.
pub fn hazards(s: &ScoreKeeper) -> String {
    let mut out = String::new();
    if s.bombs_hit > 0 {
        out += &format!("   Bombs {}", s.bombs_hit);
    }
    if s.walls_hit > 0 {
        out += &format!("   Walls {}", s.walls_hit);
    }
    out
}

/// 1234567 → "1,234,567".
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1000), "1,000");
        assert_eq!(group_thousands(1234567), "1,234,567");
    }
}
