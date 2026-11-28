//! End-of-song results: clean minimal translucent glass card with a crisp glowing outline,
//! bold geometric Exo 2 typography, structured stat columns, and dynamic card sizing so both
//! cleared and failed screens feel sharp, uncluttered and intentional.

use godot::classes::base_material_3d::{ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Label3D, MeshInstance3D, Node3D, QuadMesh, ShaderMaterial, StandardMaterial3D};
use godot::global::{HorizontalAlignment, VerticalAlignment};
use godot::prelude::*;

use crate::fonts::{configure_label_3d, hud_font};
use crate::game::high_scores::{Recorded, ScoreEntry};
use crate::game::modifiers::Modifiers;
use crate::game::score::ScoreKeeper;
use crate::mesh_build::shader_material;
use crate::score_hud::{group_thousands, hazards, rank_color};

/// Top scores listed on the panel.
const LIST: usize = 5;

const TEXT_WHITE: Color = Color::from_rgb(0.96, 0.98, 1.0);
const TEXT_MUTED: Color = Color::from_rgba(0.68, 0.76, 0.88, 0.88);
const TEXT_CAPTION: Color = Color::from_rgba(0.58, 0.67, 0.82, 0.82);

pub struct RunSummary<'a> {
    pub title: &'a str,
    pub difficulty: &'a str,
    pub score: &'a ScoreKeeper,
    pub modifiers: &'a Modifiers,
    pub practice: bool,
    /// Result of saving the run (`None` when it wasn't saved: failed or practice).
    pub recorded: Option<Recorded>,
    /// The level's table after saving.
    pub top: &'a [ScoreEntry],
}

/// (headline, rank line, body) — kept for textual formatting & tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn format_results(r: &RunSummary) -> (String, String, String) {
    let s = r.score;
    let headline = if s.failed {
        "LEVEL FAILED"
    } else if r.practice {
        "PRACTICE RUN"
    } else {
        "LEVEL CLEARED"
    }
    .to_string();
    let rank = format!("{}   {:.2}%", s.rank().label(), s.fraction() * 100.0);

    let mut lines = vec![format!("{}\n{}", r.title, r.difficulty), String::new()];
    let mut score_line = format!("Score {}", group_thousands(r.modifiers.apply(s.score)));
    match r.recorded {
        Some(rec) if rec.new_best => {
            score_line += "     NEW BEST!";
            if let Some(prev) = rec.previous_best {
                score_line += &format!(" (was {})", group_thousands(prev));
            }
        }
        Some(Recorded { place: Some(p), .. }) => score_line += &format!("     #{} on this difficulty", p + 1),
        _ => {}
    }
    lines.push(score_line);
    if !r.modifiers.is_default() {
        lines.push(r.modifiers.summary());
    }
    let fc = if s.full_combo() && !s.failed && s.good > 0 { "     FULL COMBO" } else { "" };
    lines.push(format!("Max combo {}{fc}", s.max_combo));
    lines.push(format!("Good cuts {}    Bad cuts {}    Misses {}{}", s.good, s.bad, s.missed, hazards(s).replace("   ", "    ")));
    if s.scored_cuts > 0 {
        let a = s.average();
        lines.push(format!("Average cut {}  =  swing {} + follow-through {} + accuracy {}", a.total(), a.pre, a.post, a.acc));
    }
    if r.practice {
        lines.push("(seeked during the song: not saved)".into());
    } else if s.energy_ran_out {
        lines.push("(No Fail kept you going: not saved)".into());
    }
    if !r.top.is_empty() {
        lines.push(String::new());
        lines.push("Best on this difficulty".into());
        for (i, e) in r.top.iter().take(LIST).enumerate() {
            let fc = if e.full_combo { "  FC" } else { "" };
            let tags = if e.modifiers.is_empty() { String::new() } else { format!("  [{}]", e.modifiers) };
            lines.push(format!("{}.  {}   {}  {:.1}%{fc}{tags}", i + 1, group_thousands(e.score), e.rank.label(), e.fraction * 100.0));
        }
    }
    (headline, rank, lines.join("\n"))
}

struct StatColumn {
    caption: Gd<Label3D>,
    value: Gd<Label3D>,
}

pub struct ResultsPanel {
    root: Gd<Node3D>,
    base_transform: Transform3D,
    card_mesh: Gd<QuadMesh>,
    card_mat: Gd<ShaderMaterial>,
    divider_top: Gd<MeshInstance3D>,
    divider_scores: Gd<MeshInstance3D>,
    divider_mat: Gd<StandardMaterial3D>,
    headline: Gd<Label3D>,
    subtitle: Gd<Label3D>,
    badge: Gd<Label3D>,
    cols: [StatColumn; 3],
    details: Gd<Label3D>,
    scores_heading: Gd<Label3D>,
    scores_list: Gd<Label3D>,
    hint: Gd<Label3D>,
    anim: f32,
}

/// A 3D label under `root` at `at`; `display` uses the HUD display font.
fn label(root: &mut Gd<Node3D>, at: Vector3, font_size: i32, valign: VerticalAlignment, display: bool) -> Gd<Label3D> {
    let mut l = Label3D::new_alloc();
    if display {
        if let Some(font) = hud_font() {
            l.set_font(&font);
        }
    }
    l.set_pixel_size(0.00145);
    l.set_font_size(font_size);
    // Clean, razor-minimal dark outline for readability without a cartoony stroke.
    l.set_outline_size((font_size / 24).clamp(2, 4));
    l.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.05, 0.62));
    l.set_horizontal_alignment(HorizontalAlignment::CENTER);
    l.set_vertical_alignment(valign);
    configure_label_3d(&mut l);
    l.set_position(at);
    root.add_child(&l);
    l
}

/// A thin horizontal divider line `width` m wide.
fn make_divider(root: &mut Gd<Node3D>, width: f32, mat: &Gd<StandardMaterial3D>) -> Gd<MeshInstance3D> {
    let mut q = QuadMesh::new_gd();
    q.set_size(Vector2::new(width, 0.0032));
    let mut m = MeshInstance3D::new_alloc();
    m.set_mesh(&q);
    m.set_material_override(mat);
    m.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    root.add_child(&m);
    m
}

impl ResultsPanel {
    /// Builds a hidden panel under `parent` at `transform` (visual centre of the card).
    pub fn new(parent: &mut Gd<Node3D>, transform: Transform3D) -> Self {
        let mut root = Node3D::new_alloc();
        root.set_name("Results");
        root.set_transform(transform);
        root.set_visible(false);
        parent.add_child(&root);

        // Minimal translucent glass card with a crisp glowing outline (`hud_card.gdshader`).
        let card_w = 2.10_f32;
        let card_h = 1.12_f32;
        let mut card_mesh = QuadMesh::new_gd();
        card_mesh.set_size(Vector2::new(card_w, card_h));
        let mut card_mat = shader_material("hud_card.gdshader");
        card_mat.set_shader_parameter("aspect", &(card_w / card_h).to_variant());
        card_mat.set_shader_parameter("chamfer", &0.075f32.to_variant());
        card_mat.set_shader_parameter("glow_pad", &0.075f32.to_variant());
        card_mat.set_shader_parameter("bg_top", &Color::from_rgba(0.010, 0.014, 0.028, 0.48).to_variant());
        card_mat.set_shader_parameter("bg_bottom", &Color::from_rgba(0.006, 0.009, 0.020, 0.58).to_variant());
        card_mat.set_shader_parameter("border_gain", &0.98f32.to_variant());
        let mut card = MeshInstance3D::new_alloc();
        card.set_mesh(&card_mesh);
        card.set_material_override(&card_mat);
        card.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        card.set_position(Vector3::new(0.0, 0.0, -0.02));
        root.add_child(&card);

        let mut divider_mat = StandardMaterial3D::new_gd();
        divider_mat.set_shading_mode(ShadingMode::UNSHADED);
        divider_mat.set_transparency(Transparency::ALPHA);
        divider_mat.set_albedo(Color::from_rgba(0.88, 0.94, 1.0, 0.24));

        let divider_top = make_divider(&mut root, 1.62, &divider_mat);
        let divider_scores = make_divider(&mut root, 1.62, &divider_mat);

        let headline = label(&mut root, Vector3::ZERO, 102, VerticalAlignment::CENTER, true);
        let mut subtitle = label(&mut root, Vector3::ZERO, 36, VerticalAlignment::CENTER, false);
        subtitle.set_modulate(TEXT_MUTED);
        let badge = label(&mut root, Vector3::ZERO, 30, VerticalAlignment::CENTER, true);

        let cols = [-0.54_f32, 0.0, 0.54].map(|x| {
            let mut caption = label(&mut root, Vector3::new(x, 0.0, 0.0), 26, VerticalAlignment::CENTER, false);
            caption.set_modulate(TEXT_CAPTION);
            let value = label(&mut root, Vector3::new(x, 0.0, 0.0), 76, VerticalAlignment::CENTER, true);
            StatColumn { caption, value }
        });

        let mut details = label(&mut root, Vector3::ZERO, 33, VerticalAlignment::TOP, false);
        details.set_modulate(TEXT_MUTED);

        let mut scores_heading = label(&mut root, Vector3::ZERO, 26, VerticalAlignment::CENTER, false);
        scores_heading.set_text("TOP SCORES");
        scores_heading.set_modulate(TEXT_CAPTION);

        let mut scores_list = label(&mut root, Vector3::ZERO, 32, VerticalAlignment::TOP, false);
        scores_list.set_modulate(Color::from_rgba(0.86, 0.91, 0.98, 0.92));

        let mut hint = label(&mut root, Vector3::ZERO, 30, VerticalAlignment::BOTTOM, false);
        hint.set_modulate(TEXT_MUTED);

        Self {
            root,
            base_transform: transform,
            card_mesh,
            card_mat,
            divider_top,
            divider_scores,
            divider_mat,
            headline,
            subtitle,
            badge,
            cols,
            details,
            scores_heading,
            scores_list,
            hint,
            anim: 1.0,
        }
    }

    /// Fill in and show the results of run `r`, starting the open animation.
    pub fn show(&mut self, r: &RunSummary) {
        let s = r.score;
        let new_best = r.recorded.is_some_and(|rec| rec.new_best);
        let fc = s.full_combo() && !s.failed && s.good > 0;
        let final_score = r.modifiers.apply(s.score);
        let acc_pct = s.fraction() * 100.0;

        let headline_text = if s.failed {
            "LEVEL FAILED"
        } else if r.practice {
            "PRACTICE RUN"
        } else {
            "LEVEL CLEARED"
        };

        // Restrained glowing outline colour matching the outcome (no harsh strobing).
        let (border_col, head_col, shimmer, alert) = if s.failed {
            (
                Color::from_rgb(1.0, 0.36, 0.42),
                Color::from_rgb(1.0, 0.88, 0.90),
                0.0_f32,
                0.28_f32,
            )
        } else if fc || new_best {
            (
                Color::from_rgb(1.0, 0.92, 0.58),
                Color::from_rgb(1.0, 0.97, 0.86),
                0.65_f32,
                0.0_f32,
            )
        } else {
            (
                Color::from_rgb(0.88, 0.96, 1.0),
                TEXT_WHITE,
                0.30_f32,
                0.0_f32,
            )
        };

        self.headline.set_text(headline_text);
        self.headline.set_modulate(head_col);
        self.subtitle.set_text(&format!("{}   ·   {}", r.title, r.difficulty));
        self.divider_mat.set_albedo(Color::from_rgba(border_col.r, border_col.g, border_col.b, 0.28));

        // Optional clean badge (NEW BEST / FULL COMBO / rank place).
        let mut badge_parts = Vec::new();
        if new_best {
            badge_parts.push("NEW BEST".to_string());
        } else if let Some(Recorded { place: Some(p), .. }) = r.recorded {
            badge_parts.push(format!("#{} ON THIS DIFFICULTY", p + 1));
        }
        if fc {
            badge_parts.push("FULL COMBO".to_string());
        }
        let badge_text = badge_parts.join("   ·   ");
        self.badge.set_text(&badge_text);
        self.badge.set_modulate(border_col);
        self.badge.set_visible(!badge_text.is_empty());

        // Structured 3-column stat bar.
        if s.failed {
            self.cols[0].caption.set_text("SCORE");
            self.cols[0].value.set_text(&group_thousands(final_score));
            self.cols[0].value.set_modulate(TEXT_WHITE);
            self.cols[0].value.set_font_size(68);

            self.cols[1].caption.set_text("ACCURACY");
            self.cols[1].value.set_text(&format!("{acc_pct:.1}%"));
            self.cols[1].value.set_modulate(Color::from_rgb(1.0, 0.62, 0.66));
            self.cols[1].value.set_font_size(68);

            self.cols[2].caption.set_text("MAX COMBO");
            self.cols[2].value.set_text(&s.max_combo.to_string());
            self.cols[2].value.set_modulate(TEXT_WHITE);
            self.cols[2].value.set_font_size(68);
        } else {
            self.cols[0].caption.set_text("RANK");
            self.cols[0].value.set_text(s.rank().label());
            self.cols[0].value.set_modulate(rank_color(s.rank()));
            self.cols[0].value.set_font_size(92);

            self.cols[1].caption.set_text("SCORE");
            self.cols[1].value.set_text(&group_thousands(final_score));
            self.cols[1].value.set_modulate(TEXT_WHITE);
            self.cols[1].value.set_font_size(72);

            self.cols[2].caption.set_text("ACCURACY");
            self.cols[2].value.set_text(&format!("{acc_pct:.2}%"));
            self.cols[2].value.set_modulate(TEXT_WHITE);
            self.cols[2].value.set_font_size(72);
        }

        // Compact, legible breakdown lines below the columns.
        let mut detail_lines = Vec::new();
        let hz = hazards(s).replace("   ", "   ·   ");
        let hits = format!("Good {}   ·   Bad {}   ·   Miss {}{hz}", s.good, s.bad, s.missed);
        if !s.failed {
            detail_lines.push(format!("Max Combo {}     |     {hits}", s.max_combo));
        } else {
            detail_lines.push(hits);
        }
        if !s.failed && s.scored_cuts > 0 {
            let a = s.average();
            detail_lines.push(format!("Average Cut {}   ({} swing  ·  {} follow  ·  {} accuracy)", a.total(), a.pre, a.post, a.acc));
        }
        if !r.modifiers.is_default() {
            detail_lines.push(r.modifiers.summary());
        }
        if r.practice {
            detail_lines.push("Practice run — not saved to high scores".into());
        } else if s.energy_ran_out && !s.failed {
            detail_lines.push("No Fail active — not saved to high scores".into());
        }
        self.details.set_text(&detail_lines.join("\n"));

        // Show top scores on cleared runs when available; keep failed screen crisp and uncluttered.
        let show_scores = !s.failed && !r.top.is_empty();
        let score_rows = if show_scores { r.top.len().min(LIST) } else { 0 };
        if show_scores {
            let mut rows = Vec::with_capacity(score_rows);
            for (i, e) in r.top.iter().take(LIST).enumerate() {
                let fc_tag = if e.full_combo { "  FC" } else { "" };
                let mod_tag = if e.modifiers.is_empty() { String::new() } else { format!("  [{}]", e.modifiers) };
                rows.push(format!("{}.   {}    {}   {:.1}%{fc_tag}{mod_tag}", i + 1, group_thousands(e.score), e.rank.label(), e.fraction * 100.0));
            }
            self.scores_list.set_text(&rows.join("\n"));
        } else {
            self.scores_list.set_text("");
        }
        self.divider_scores.set_visible(show_scores);
        self.scores_heading.set_visible(show_scores);
        self.scores_list.set_visible(show_scores);

        // Compute tight, balanced vertical layout so there's zero dead empty box space.
        let has_badge = !badge_text.is_empty();
        let details_h = detail_lines.len() as f32 * 0.068;
        let scores_h = if show_scores { 0.12 + score_rows as f32 * 0.064 } else { 0.0 };
        let badge_h = if has_badge { 0.068 } else { 0.0 };
        let card_w = if s.failed { 1.96_f32 } else { 2.12_f32 };
        let content_h = 0.56 + badge_h + details_h + scores_h;
        let card_h = (content_h + 0.30).max(0.92);

        self.card_mesh.set_size(Vector2::new(card_w, card_h));
        self.card_mat.set_shader_parameter("aspect", &(card_w / card_h).to_variant());
        self.card_mat.set_shader_parameter("accent", &border_col.to_variant());
        self.card_mat.set_shader_parameter("accent2", &border_col.to_variant());
        self.card_mat.set_shader_parameter("shimmer", &shimmer.to_variant());
        self.card_mat.set_shader_parameter("alert", &alert.to_variant());

        // Lay out top-to-bottom symmetrically around y = 0.
        let mut y = card_h * 0.5 - 0.165;
        self.headline.set_position(Vector3::new(0.0, y, 0.0));
        y -= 0.105;
        self.subtitle.set_position(Vector3::new(0.0, y, 0.0));
        if has_badge {
            y -= 0.062;
            self.badge.set_position(Vector3::new(0.0, y, 0.0));
        }
        y -= 0.062;
        self.divider_top.set_position(Vector3::new(0.0, y, -0.004));
        y -= 0.064;
        let col_x = if s.failed { [-0.52_f32, 0.0, 0.52] } else { [-0.58_f32, 0.0, 0.58] };
        for (i, col) in self.cols.iter_mut().enumerate() {
            col.caption.set_position(Vector3::new(col_x[i], y, 0.0));
            col.value.set_position(Vector3::new(col_x[i], y - 0.088, 0.0));
        }
        y -= 0.185;
        self.details.set_position(Vector3::new(0.0, y, 0.0));
        if show_scores {
            y -= details_h + 0.045;
            self.divider_scores.set_position(Vector3::new(0.0, y, -0.004));
            y -= 0.055;
            self.scores_heading.set_position(Vector3::new(0.0, y, 0.0));
            y -= 0.042;
            self.scores_list.set_position(Vector3::new(0.0, y, 0.0));
        }
        self.hint.set_position(Vector3::new(0.0, card_h * 0.5 + 0.03, 0.0));

        self.anim = 0.0;
        self.apply_anim();
        self.root.set_visible(true);
    }

    /// Smooth subtle settle when the results card reveals.
    pub fn step(&mut self, dt: f32) {
        if self.anim < 1.0 {
            self.anim = (self.anim + dt / 0.28).min(1.0);
            self.apply_anim();
        }
    }

    /// Scale the panel in with an ease-out cubic on `anim` (0..1).
    fn apply_anim(&mut self) {
        let t = self.anim;
        let ease = 1.0 - (1.0 - t).powi(3);
        let s = (0.92 + 0.08 * ease).max(0.01);
        let xf = Transform3D::new(self.base_transform.basis.scaled(Vector3::splat(s)), self.base_transform.origin);
        self.root.set_transform(xf);
    }

    /// Set the bottom hint line.
    pub fn set_hint(&mut self, text: &str) {
        self.hint.set_text(text);
    }

    /// Hide and reset the open animation.
    pub fn hide(&mut self) {
        self.root.set_visible(false);
        self.anim = 1.0;
        self.root.set_transform(self.base_transform);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::score::Rank;
    use crate::game::swing::CutScore;

    /// A 10-cut run, optionally ending in a miss.
    fn run(miss: bool) -> ScoreKeeper {
        let mut s = ScoreKeeper::default();
        for _ in 0..10 {
            let m = s.good_cut();
            s.finish_cut(CutScore { pre: 70, post: 25, acc: 12 }, m, 115);
        }
        if miss {
            s.miss(115);
        }
        s
    }

    #[test]
    fn cleared_with_new_best() {
        let s = run(false);
        let top = [ScoreEntry::from_run(&s, s.max_so_far, 0, &Modifiers::default())];
        let rec = Recorded { place: Some(0), new_best: true, previous_best: Some(1000) };
        let r = RunSummary { title: "Song", difficulty: "Standard Expert", score: &s, modifiers: &Modifiers::default(), practice: false, recorded: Some(rec), top: &top };
        let (head, rank, body) = format_results(&r);
        assert_eq!(head, "LEVEL CLEARED");
        assert!(rank.starts_with("SS   93.04%"), "{rank}");
        assert!(body.contains("NEW BEST! (was 1,000)"), "{body}");
        assert!(body.contains("FULL COMBO"));
        assert!(body.contains("Average cut 107  =  swing 70 + follow-through 25 + accuracy 12"));
        assert!(body.contains("1.  "));
        assert_eq!(top[0].rank, Rank::SS);
    }

    #[test]
    fn failed_and_practice() {
        let mut s = run(true);
        s.failed = true;
        let r = RunSummary { title: "Song", difficulty: "Hard", score: &s, modifiers: &Modifiers::default(), practice: false, recorded: None, top: &[] };
        let (head, _, body) = format_results(&r);
        assert_eq!(head, "LEVEL FAILED");
        assert!(!body.contains("FULL COMBO") && !body.contains("NEW BEST"));
        let s = run(true);
        let r = RunSummary { title: "Song", difficulty: "Hard", score: &s, modifiers: &Modifiers::default(), practice: true, recorded: None, top: &[] };
        let (head, _, body) = format_results(&r);
        assert_eq!(head, "PRACTICE RUN");
        assert!(body.contains("not saved"));
        assert!(!body.contains("Bombs") && !body.contains("Walls"));
    }

    #[test]
    fn modifiers_are_shown() {
        let s = run(false);
        let m = Modifiers { no_bombs: true, ..Default::default() };
        let top = [ScoreEntry::from_run(&s, s.max_so_far, 0, &m)];
        let r = RunSummary { title: "Song", difficulty: "Hard", score: &s, modifiers: &m, practice: false, recorded: None, top: &top };
        let (_, _, body) = format_results(&r);
        let expect = format!("Score {}\nNo Bombs  ×0.90", group_thousands((s.score as f64 * 0.9).round() as u64));
        assert!(body.contains(&expect), "{body}");
        assert!(body.contains("[NB]"), "{body}");
    }

    #[test]
    fn bombs_and_walls_are_listed() {
        let mut s = run(false);
        s.bomb();
        s.wall_hit();
        let r = RunSummary { title: "Song", difficulty: "Hard", score: &s, modifiers: &Modifiers::default(), practice: false, recorded: None, top: &[] };
        let (_, _, body) = format_results(&r);
        assert!(body.contains("Misses 0    Bombs 1    Walls 1"), "{body}");
        assert!(!body.contains("FULL COMBO"));
    }
}
