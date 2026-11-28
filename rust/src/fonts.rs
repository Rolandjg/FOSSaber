//! Font fallback and 3D text configuration (M6): the game font (Exo 2, `assets/fonts/ui_font.tres`
//! for menus and `assets/fonts/hud_font.tres` ExtraBold for in-game HUD/results/popups) covers
//! Latin and Cyrillic, so we chain system CJK fonts behind both. We also enable font mipmaps and
//! anisotropic filtering for `Label3D` so 3D text stays crisp without shimmering in VR.

use godot::classes::base_material_3d::TextureFilter;
use godot::classes::label_3d::AlphaCutMode;
use godot::classes::{Font, FontFile, Label3D, SystemFont, ThemeDb};
use godot::prelude::*;

const FALLBACK_FAMILIES: [&str; 10] = [
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "Noto Sans JP",
    "Source Han Sans",
    "Droid Sans Fallback",
    "WenQuanYi Micro Hei",
    "Yu Gothic UI",
    "Microsoft YaHei UI",
    "Malgun Gothic",
    "sans-serif",
];

const BASE_FONT_FILE: &str = "res://assets/fonts/Exo2-Variable.ttf";
const HUD_FONT: &str = "res://assets/fonts/hud_font.tres";

/// System font covering `FALLBACK_FAMILIES` (CJK etc.).
fn system_fallback() -> Gd<Font> {
    let mut system = SystemFont::new_gd();
    let names: Vec<GString> = FALLBACK_FAMILIES.iter().map(|n| GString::from(*n)).collect();
    system.set_font_names(&PackedStringArray::from(names.as_slice()));
    system.upcast()
}

/// Enable mipmaps on the bundled variable font and chain system CJK fallbacks onto both the
/// default UI font and the bold in-game display font.
pub fn install_fallbacks() {
    // Enable mipmap generation at runtime so 3D Label3Ds don't shimmer in VR even before reimport.
    if let Ok(mut base_file) = try_load::<FontFile>(BASE_FONT_FILE) {
        base_file.set_generate_mipmaps(true);
    }

    let fallback = system_fallback();
    let mut fallbacks: Array<Gd<Font>> = Array::new();
    fallbacks.push(&fallback);

    let mut theme_db = ThemeDb::singleton();
    if let Some(mut font) = theme_db.get_fallback_font() {
        if font.get_fallbacks().is_empty() {
            font.set_fallbacks(&fallbacks);
            theme_db.set_fallback_font(&font);
        }
    }

    if let Some(mut hud) = hud_font() {
        if hud.get_fallbacks().is_empty() {
            hud.set_fallbacks(&fallbacks);
        }
    }
}

/// Clean bold geometric display font (Exo 2 ExtraBold) for in-game scores, results and popups.
/// Returns `None` if missing, in which case labels keep the default UI font.
pub fn hud_font() -> Option<Gd<Font>> {
    // ResourceLoader caches it, so this is cheap after the first call.
    try_load::<Font>(HUD_FONT).map_err(|e| godot_warn!("{HUD_FONT}: {e}")).ok()
}

/// Apply VR-friendly anti-aliased mipmapped anisotropic filtering to a `Label3D`.
pub fn configure_label_3d(label: &mut Gd<Label3D>) {
    label.set_alpha_cut_mode(AlphaCutMode::DISABLED);
    label.set_texture_filter(TextureFilter::LINEAR_WITH_MIPMAPS_ANISOTROPIC);
}
