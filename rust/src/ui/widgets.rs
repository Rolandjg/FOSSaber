//! Building blocks for the VR menus: one cohesive minimal glowing-border + translucent glass
//! theme, big comfortable buttons, and "name ‹ value ›" rows.
//!
//! Everything is laid out in logical pixels (1280 px wide on a 1.5 m panel, 30 px text, buttons
//! at least 64 px tall so a wobbly laser can hit them) and rasterized at 1.5× with 4× 2D MSAA.

use godot::classes::canvas_item::TextureFilter;
use godot::classes::control::{LayoutPreset, MouseFilter, SizeFlags};
use godot::classes::image::Format;
use godot::classes::text_server::{AutowrapMode, OverrunBehavior};
use godot::classes::texture_rect::{ExpandMode, StretchMode};
use godot::classes::{
    BoxContainer, Button, Control, HBoxContainer, HSlider, Image, ImageTexture, Label, PanelContainer, StyleBoxFlat,
    Texture2D, TextureRect, Theme, VBoxContainer,
};
use godot::global::{HorizontalAlignment, VerticalAlignment};
use godot::prelude::*;

use crate::maps::model::Difficulty;

pub const TEXT: Color = Color::from_rgb(0.95, 0.97, 1.0);
pub const DIM: Color = Color::from_rgb(0.66, 0.72, 0.84);
/// Primary luminous highlight accent (clean cool ice-cyan).
pub const ACCENT: Color = Color::from_rgb(0.56, 0.88, 1.0);
/// Secondary luminous accent (crisp luminous white-blue for logo / highlights).
pub const ACCENT_2: Color = Color::from_rgb(0.92, 0.96, 1.0);

/// Translucent dark glass panel interior & button fills.
const BG: Color = Color::from_rgba(0.012, 0.016, 0.032, 0.70);
const PANEL_BORDER: Color = Color::from_rgba(0.84, 0.92, 1.0, 0.76);
const BUTTON: Color = Color::from_rgba(0.042, 0.056, 0.105, 0.54);
const BUTTON_BORDER: Color = Color::from_rgba(0.72, 0.84, 1.0, 0.36);
const BUTTON_HOVER: Color = Color::from_rgba(0.11, 0.17, 0.30, 0.78);
const BUTTON_HOVER_BORDER: Color = Color::from_rgba(0.92, 0.97, 1.0, 0.96);
const BUTTON_PRESSED: Color = Color::from_rgba(0.20, 0.36, 0.56, 0.88);
const BUTTON_DISABLED: Color = Color::from_rgba(0.03, 0.038, 0.070, 0.42);
const BUTTON_DISABLED_BORDER: Color = Color::from_rgba(0.45, 0.52, 0.66, 0.18);

/// Corner radius of buttons (px, logical) and outer panels (px, logical).
pub const CUT: i32 = 10;
pub const PANEL_RADIUS: i32 = 18;
pub const FONT: i32 = 30;
pub const ROW_H: f32 = 64.0;

/// A flat style box: background, corner radius, content margin, optional 2 px border.
fn flat(bg: Color, radius: i32, margin: f32, border: Option<Color>) -> Gd<StyleBoxFlat> {
    let mut s = StyleBoxFlat::new_gd();
    s.set_bg_color(bg);
    s.set_corner_radius_all(radius);
    s.set_corner_detail(12);
    s.set_content_margin_all(margin);
    s.set_anti_aliased(true);
    if let Some(b) = border {
        s.set_border_width_all(2);
        s.set_border_color(b);
    }
    s
}

/// Clean minimal translucent glass box with smooth rounded corners and a crisp uniform glowing
/// outline (`rim` px, defaulting to at least 2 px when a border colour is given).
pub fn blade(bg: Color, radius: i32, border: Option<Color>, rim: i32) -> Gd<StyleBoxFlat> {
    let mut s = flat(bg, radius, 16.0, border);
    s.set_corner_detail(10);
    if border.is_some() {
        s.set_border_width_all(rim.max(2));
    }
    s
}

/// The shared menu theme: glass buttons, sliders, scroll bars, fonts.
pub fn theme() -> Gd<Theme> {
    let mut t = Theme::new_gd();
    t.set_default_font_size(FONT);

    // Minimal translucent glass buttons with crisp glowing outlines: subtle at rest, luminous on hover.
    for (state, bg, border, width, glow) in [
        ("normal", BUTTON, Some(BUTTON_BORDER), 2, None),
        ("hover", BUTTON_HOVER, Some(BUTTON_HOVER_BORDER), 3, Some((Color::from_rgba(0.56, 0.88, 1.0, 0.34), 10))),
        ("pressed", BUTTON_PRESSED, Some(Color::WHITE), 3, Some((Color::from_rgba(0.75, 0.94, 1.0, 0.42), 10))),
        ("hover_pressed", BUTTON_PRESSED, Some(Color::WHITE), 3, Some((Color::from_rgba(0.75, 0.94, 1.0, 0.46), 12))),
        ("disabled", BUTTON_DISABLED, Some(BUTTON_DISABLED_BORDER), 1, None),
        ("focus", Color::from_rgba(0.0, 0.0, 0.0, 0.0), None, 0, None),
    ] {
        let mut sb = blade(bg, CUT, border, width);
        if let Some((col, sz)) = glow {
            sb.set_shadow_color(col);
            sb.set_shadow_size(sz);
            sb.set_shadow_offset(Vector2::ZERO);
        }
        // Thin vertical margins: the rows' fixed height decides how tall a button is.
        sb.set_content_margin(godot::builtin::Side::TOP, 4.0);
        sb.set_content_margin(godot::builtin::Side::BOTTOM, 4.0);
        t.set_stylebox(state, "Button", &sb);
    }

    for (name, c) in [
        ("font_color", TEXT),
        ("font_hover_color", Color::WHITE),
        ("font_pressed_color", Color::WHITE),
        ("font_hover_pressed_color", Color::WHITE),
        ("font_disabled_color", Color::from_rgba(0.50, 0.55, 0.66, 0.65)),
    ] {
        t.set_color(name, "Button", c);
    }
    t.set_color("font_color", "Label", TEXT);

    // Clean translucent glass panel with smooth rounded corners and a bright-but-restrained glowing outline.
    let mut panel = flat(BG, PANEL_RADIUS, 26.0, Some(PANEL_BORDER));
    panel.set_border_width_all(2);
    t.set_stylebox("panel", "PanelContainer", &panel);

    for (name, c) in [("font_color", TEXT), ("font_placeholder_color", DIM), ("caret_color", ACCENT)] {
        t.set_color(name, "LineEdit", c);
    }
    let mut field = blade(Color::from_rgba(0.03, 0.04, 0.08, 0.72), CUT, Some(BUTTON_BORDER), 2);
    field.set_content_margin(godot::builtin::Side::TOP, 4.0);
    field.set_content_margin(godot::builtin::Side::BOTTOM, 4.0);
    t.set_stylebox("normal", "LineEdit", &field);
    let mut field_focus = field.duplicate_resource();
    field_focus.set_border_color(BUTTON_HOVER_BORDER);
    t.set_stylebox("focus", "LineEdit", &field_focus);

    t.set_constant("separation", "VBoxContainer", 12);
    t.set_constant("separation", "HBoxContainer", 12);

    // Sliders: sleek rounded translucent track with crisp glowing border and smooth circular/diamond knob.
    let mut track = flat(BUTTON, 6, 0.0, Some(BUTTON_BORDER));
    track.set_border_width_all(1);
    track.set_content_margin(godot::builtin::Side::TOP, 6.0);
    track.set_content_margin(godot::builtin::Side::BOTTOM, 6.0);
    t.set_stylebox("slider", "HSlider", &track);
    let fill = flat(Color::from_rgba(0.32, 0.68, 0.92, 0.85), 6, 0.0, None);
    t.set_stylebox("grabber_area", "HSlider", &fill);
    let fill_hot = flat(Color::from_rgba(0.55, 0.88, 1.0, 0.95), 6, 0.0, None);
    t.set_stylebox("grabber_area_highlight", "HSlider", &fill_hot);
    if let Some(knob) = circle_knob_texture(42, Color::from_rgb(0.94, 0.97, 1.0), Some(ACCENT)) {
        t.set_icon("grabber", "HSlider", &knob);
    }
    if let Some(knob) = circle_knob_texture(48, Color::WHITE, Some(Color::WHITE)) {
        t.set_icon("grabber_highlight", "HSlider", &knob);
    }
    t.set_constant("center_grabber", "HSlider", 1);
    t
}

/// A smooth anti-aliased glowing disc knob `px` across, with a crisp luminous ring.
fn circle_knob_texture(px: i32, fill: Color, ring: Option<Color>) -> Option<Gd<Texture2D>> {
    let mut img = Image::create_empty(px, px, false, Format::RGBA8)?;
    let r = px as f32 * 0.5 - 2.0;
    let c = px as f32 * 0.5;
    for y in 0..px {
        for x in 0..px {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = (r - d + 0.75).clamp(0.0, 1.0);
            let col = match ring {
                Some(rc) if d > r - 3.5 => rc,
                _ => fill,
            };
            img.set_pixel(x, y, Color::from_rgba(col.r, col.g, col.b, a));
        }
    }
    ImageTexture::create_from_image(&img).map(|t| t.upcast())
}

/// A white trash can, `px` square, for the delete button.
pub fn trash_icon(px: i32) -> Option<Gd<Texture2D>> {
    let mut img = Image::create_empty(px, px, false, Format::RGBA8)?;
    let s = px as f32 / 40.0;
    let on = Color::WHITE;
    let rect = |img: &mut Gd<Image>, x0: f32, y0: f32, x1: f32, y1: f32| {
        let r = Rect2i::new(
            Vector2i::new((x0 * s).round() as i32, (y0 * s).round() as i32),
            Vector2i::new(((x1 - x0) * s).round().max(1.0) as i32, ((y1 - y0) * s).round().max(1.0) as i32),
        );
        img.fill_rect(r, on);
    };
    // Handle, lid, then the can: two sides, the bottom, and three slots between.
    rect(&mut img, 15.0, 4.0, 25.0, 7.0);
    rect(&mut img, 6.0, 7.0, 34.0, 11.0);
    rect(&mut img, 9.0, 13.0, 12.0, 36.0);
    rect(&mut img, 28.0, 13.0, 31.0, 36.0);
    rect(&mut img, 9.0, 33.0, 31.0, 36.0);
    for x in [15.0, 19.0, 23.0] {
        rect(&mut img, x, 16.0, x + 2.5, 30.0);
    }
    ImageTexture::create_from_image(&img).map(|t| t.upcast())
}

/// A button that's just a block of colour (a colour swatch or a palette tile), outlined on hover.
pub fn swatch(min: Vector2) -> Gd<Button> {
    let mut b = Button::new_alloc();
    b.set_custom_minimum_size(min);
    paint_swatch(&mut b, Color::BLACK);
    b
}

/// Repaint a [`swatch`].
pub fn paint_swatch(b: &mut Gd<Button>, c: Color) {
    for (state, border, width) in [
        ("normal", Color::from_rgba(1.0, 1.0, 1.0, 0.40), 2),
        ("hover", Color::WHITE, 3),
        ("pressed", Color::WHITE, 4),
        ("hover_pressed", Color::WHITE, 4),
    ] {
        let mut sb = blade(c, 8, Some(border), width);
        sb.set_border_width_all(width);
        sb.set_content_margin_all(0.0);
        b.add_theme_stylebox_override(state, &sb);
    }
}

/// Full-panel background with padding; children go in the returned box.
pub fn backdrop(root: &mut Gd<Control>) -> Gd<VBoxContainer> {
    let mut panel = PanelContainer::new_alloc();
    root.add_child(&panel);
    panel.set_anchors_and_offsets_preset(LayoutPreset::FULL_RECT);
    let v = VBoxContainer::new_alloc();
    panel.add_child(&v);
    v
}

/// New vertical box.
pub fn vbox() -> Gd<VBoxContainer> {
    VBoxContainer::new_alloc()
}

/// New horizontal box.
pub fn hbox() -> Gd<HBoxContainer> {
    HBoxContainer::new_alloc()
}

/// A label with font size and colour.
pub fn label(text: &str, size: i32, color: Color) -> Gd<Label> {
    let mut l = Label::new_alloc();
    l.set_text(text);
    l.add_theme_font_size_override("font_size", size);
    l.add_theme_color_override("font_color", color);
    l
}

/// A label that wraps inside its container's width.
pub fn wrapped(text: &str, size: i32, color: Color) -> Gd<Label> {
    let mut l = label(text, size, color);
    l.set_autowrap_mode(AutowrapMode::WORD_SMART);
    l.set_h_size_flags(SizeFlags::EXPAND_FILL);
    l.set_custom_minimum_size(Vector2::new(100.0, 0.0));
    l
}

/// A crisp heading with a gentle luminous glow around its letters.
pub fn title(text: &str, size: i32, color: Color) -> Gd<Label> {
    let mut l = label(text, size, color);
    l.add_theme_color_override("font_shadow_color", Color::from_rgba(color.r, color.g, color.b, 0.30));
    l.add_theme_constant_override("shadow_outline_size", (size / 7).max(4));
    l.add_theme_constant_override("shadow_offset_x", 0);
    l.add_theme_constant_override("shadow_offset_y", 0);
    l
}

/// Centre a label's text horizontally.
pub fn centered(mut l: Gd<Label>) -> Gd<Label> {
    l.set_horizontal_alignment(HorizontalAlignment::CENTER);
    l
}

/// A button of standard row height.
pub fn button(text: &str) -> Gd<Button> {
    let mut b = Button::new_alloc();
    b.set_text(text);
    b.set_custom_minimum_size(Vector2::new(0.0, ROW_H));
    b
}

/// Highlighted hero action button (Play, Browse BeatSaver, Retry) with a bright luminous cyan-white
/// border and translucent sapphire-glass interior.
pub fn primary_button(text: &str) -> Gd<Button> {
    let mut b = button(text);
    for (state, bg, border, width, shadow_a, shadow_sz) in [
        ("normal", Color::from_rgba(0.08, 0.22, 0.38, 0.72), Color::from_rgba(0.66, 0.92, 1.0, 0.90), 2, 0.26, 8),
        ("hover", Color::from_rgba(0.14, 0.34, 0.56, 0.88), Color::WHITE, 3, 0.42, 12),
        ("pressed", Color::from_rgba(0.24, 0.50, 0.78, 0.94), Color::WHITE, 3, 0.46, 12),
        ("hover_pressed", Color::from_rgba(0.24, 0.50, 0.78, 0.94), Color::WHITE, 3, 0.46, 12),
    ] {
        let mut sb = blade(bg, CUT, Some(border), width);
        sb.set_shadow_color(Color::from_rgba(ACCENT.r, ACCENT.g, ACCENT.b, shadow_a));
        sb.set_shadow_size(shadow_sz);
        sb.set_shadow_offset(Vector2::ZERO);
        sb.set_content_margin(godot::builtin::Side::TOP, 4.0);
        sb.set_content_margin(godot::builtin::Side::BOTTOM, 4.0);
        b.add_theme_stylebox_override(state, &sb);
    }
    b.add_theme_color_override("font_color", Color::WHITE);
    b
}

/// Vertical space that soaks up the rest of a column.
pub fn spacer() -> Gd<Control> {
    let mut c = Control::new_alloc();
    c.set_v_size_flags(SizeFlags::EXPAND_FILL);
    c.set_h_size_flags(SizeFlags::EXPAND_FILL);
    c
}

/// Make `c` fill the free horizontal space.
pub fn expand_h<T: Inherits<Control>>(mut c: Gd<T>) -> Gd<T> {
    c.upcast_mut::<Control>().set_h_size_flags(SizeFlags::EXPAND_FILL);
    c
}

/// Add `child` to a box container.
pub fn add<P: Inherits<BoxContainer>, C: Inherits<Node>>(parent: &mut Gd<P>, child: &Gd<C>) {
    parent.upcast_mut::<BoxContainer>().add_child(child);
}

/// "Name   ━━━━●━━━━   value": a slider. `value` is for the caller to fill in.
pub struct SliderRow {
    pub row: Gd<HBoxContainer>,
    pub slider: Gd<HSlider>,
    pub value: Gd<Label>,
}

/// Build a slider row; `(min, max, step)` is the range.
pub fn slider(name: &str, name_width: f32, (min, max, step): (f32, f32, f32)) -> SliderRow {
    let mut row = hbox();
    let mut n = label(name, FONT, TEXT);
    n.set_custom_minimum_size(Vector2::new(name_width, 0.0));
    row.add_child(&n);
    let mut slider = HSlider::new_alloc();
    slider.set_min(min as f64);
    slider.set_max(max as f64);
    slider.set_step(step as f64);
    slider.set_custom_minimum_size(Vector2::new(0.0, ROW_H));
    slider.set_h_size_flags(SizeFlags::EXPAND_FILL);
    slider.set_v_size_flags(SizeFlags::SHRINK_CENTER);
    row.add_child(&slider);
    let mut value = centered(label("", FONT, Color::WHITE));
    value.set_custom_minimum_size(Vector2::new(130.0, 0.0));
    row.add_child(&value);
    SliderRow { row, slider, value }
}

/// "‹  value  ›" without a name, narrower arrows and smaller text, for tight rows.
pub fn compact_stepper(value_width: f32) -> StepperRow {
    let mut row = hbox();
    let mut less = button("‹");
    less.add_theme_font_size_override("font_size", 40);
    less.set_custom_minimum_size(Vector2::new(64.0, ROW_H));
    row.add_child(&less);
    let mut value = centered(label("", 26, Color::WHITE));
    value.set_custom_minimum_size(Vector2::new(value_width, 0.0));
    value.set_clip_text(true);
    row.add_child(&value);
    let mut more = button("›");
    more.add_theme_font_size_override("font_size", 40);
    more.set_custom_minimum_size(Vector2::new(64.0, ROW_H));
    row.add_child(&more);
    StepperRow { row, less, more, value }
}

/// "Name   ‹  value  ›". The arrows are returned so the caller can wire them up.
pub struct StepperRow {
    pub row: Gd<HBoxContainer>,
    pub less: Gd<Button>,
    pub more: Gd<Button>,
    pub value: Gd<Label>,
}

/// Build a stepper row: name, ‹ value ›.
pub fn stepper(name: &str, name_width: f32, value_width: f32) -> StepperRow {
    let mut row = hbox();
    let mut n = label(name, FONT, TEXT);
    n.set_custom_minimum_size(Vector2::new(name_width, 0.0));
    row.add_child(&n);
    let mut less = button("‹");
    less.add_theme_font_size_override("font_size", 40);
    less.set_custom_minimum_size(Vector2::new(84.0, ROW_H));
    row.add_child(&less);
    let mut value = centered(label("", FONT, Color::WHITE));
    value.set_custom_minimum_size(Vector2::new(value_width, 0.0));
    value.set_clip_text(true);
    row.add_child(&value);
    let mut more = button("›");
    more.add_theme_font_size_override("font_size", 40);
    more.set_custom_minimum_size(Vector2::new(84.0, ROW_H));
    row.add_child(&more);
    StepperRow { row, less, more, value }
}

/// The player's face icon for a difficulty level (imported from `assets/ui/difficulty/`).
pub fn difficulty_icon(d: Difficulty) -> Option<Gd<Texture2D>> {
    let name = match d {
        Difficulty::Easy => "easy",
        Difficulty::Normal => "medium",
        Difficulty::Hard => "hard",
        Difficulty::Expert => "expert",
        Difficulty::ExpertPlus => "expert_plus",
    };
    let path = format!("res://assets/ui/difficulty/{name}.svg");
    // ResourceLoader caches it, so calling this every refresh is cheap.
    try_load::<Texture2D>(&path).map_err(|e| godot_warn!("{path}: {e}")).ok()
}

/// A text colour matching each face's fill, brightened to read on the dark glass.
pub fn difficulty_color(d: Difficulty) -> Color {
    match d {
        Difficulty::Easy => Color::from_rgb(0.40, 0.75, 1.0),
        Difficulty::Normal => Color::from_rgb(0.45, 0.92, 0.42),
        Difficulty::Hard => Color::from_rgb(1.0, 0.82, 0.25),
        Difficulty::Expert => Color::from_rgb(1.0, 0.42, 0.42),
        Difficulty::ExpertPlus => Color::from_rgb(0.95, 0.30, 0.55),
    }
}

/// One small face per level, filling the strip left to right; unused slots hide.
pub fn show_faces(faces: &mut [Gd<TextureRect>], levels: &[Difficulty]) {
    for (k, face) in faces.iter_mut().enumerate() {
        match levels.get(k).and_then(|&d| difficulty_icon(d)) {
            Some(tex) => {
                face.set_texture(&tex);
                face.set_visible(true);
            }
            None => face.set_visible(false),
        }
    }
}

/// The distinct levels in `levels`, easiest first.
pub fn distinct_levels(levels: impl Iterator<Item = Difficulty>) -> Vec<Difficulty> {
    let mut out: Vec<Difficulty> = levels.collect();
    out.sort();
    out.dedup();
    out
}

/// A list row: a button whose text sits in a label, with a strip of small difficulty faces on
/// its right edge.
pub struct CardRow {
    pub button: Gd<Button>,
    pub label: Gd<Label>,
    pub faces: Vec<Gd<TextureRect>>,
}

/// Build a [`CardRow`]: `font` px text, faces `face_px` square.
pub fn card_row(font: i32, face_px: f32) -> CardRow {
    let mut button = Button::new_alloc();
    let mut inner = hbox();
    inner.add_theme_constant_override("separation", 3);
    inner.set_mouse_filter(MouseFilter::IGNORE);
    let mut label = expand_h(label("", font, TEXT));
    label.set_clip_text(true);
    label.set_text_overrun_behavior(OverrunBehavior::TRIM_ELLIPSIS);
    label.set_vertical_alignment(VerticalAlignment::CENTER);
    label.set_mouse_filter(MouseFilter::IGNORE);
    add(&mut inner, &label);
    let mut faces = Vec::new();
    for _ in 0..5 {
        let mut face = TextureRect::new_alloc();
        face.set_expand_mode(ExpandMode::IGNORE_SIZE);
        face.set_stretch_mode(StretchMode::KEEP_ASPECT_CENTERED);
        face.set_custom_minimum_size(Vector2::new(face_px, face_px));
        face.set_v_size_flags(SizeFlags::SHRINK_CENTER);
        // The 200 px SVGs shrink a lot: mipmaps keep the small faces from shimmering.
        face.set_texture_filter(TextureFilter::LINEAR_WITH_MIPMAPS);
        face.set_mouse_filter(MouseFilter::IGNORE);
        face.set_visible(false);
        add(&mut inner, &face);
        faces.push(face);
    }
    button.add_child(&inner);
    inner.set_anchors_and_offsets_preset(LayoutPreset::FULL_RECT);
    // Inset like the button's own text (16 px), a little tighter on the face side.
    inner.set_offset(godot::builtin::Side::LEFT, 16.0);
    inner.set_offset(godot::builtin::Side::RIGHT, -8.0);
    CardRow { button, label, faces }
}

/// A square toggle button showing one difficulty face, `px` across: bare at rest, outlined on
/// hover, ringed in the accent colour when it's the picked one.
pub fn face_button(px: f32) -> Gd<Button> {
    let mut b = Button::new_alloc();
    b.set_toggle_mode(true);
    b.set_custom_minimum_size(Vector2::new(px, px));
    b.set_expand_icon(true);
    b.set_icon_alignment(HorizontalAlignment::CENTER);
    b.set_vertical_icon_alignment(VerticalAlignment::CENTER);
    b.add_theme_color_override("icon_normal_color", Color::from_rgba(1.0, 1.0, 1.0, 0.45));
    b.add_theme_color_override("icon_hover_color", Color::from_rgba(1.0, 1.0, 1.0, 0.85));
    b.add_theme_color_override("icon_pressed_color", Color::WHITE);
    b.add_theme_color_override("icon_hover_pressed_color", Color::WHITE);
    let clear = Color::from_rgba(0.0, 0.0, 0.0, 0.0);
    let glow = Color::from_rgba(0.56, 0.88, 1.0, 0.40);
    for (state, bg, border, width, shadow) in [
        ("normal", clear, None, 0, None),
        ("hover", BUTTON_HOVER, Some(BUTTON_HOVER_BORDER), 2, None),
        ("pressed", BUTTON, Some(ACCENT), 3, Some(glow)),
        ("hover_pressed", BUTTON_HOVER, Some(Color::WHITE), 3, Some(glow)),
        ("focus", clear, None, 0, None),
    ] {
        let mut sb = blade(bg, CUT, border, width);
        sb.set_content_margin_all(6.0);
        if let Some(c) = shadow {
            sb.set_shadow_color(c);
            sb.set_shadow_size(10);
            sb.set_shadow_offset(Vector2::ZERO);
        }
        b.add_theme_stylebox_override(state, &sb);
    }
    b
}
