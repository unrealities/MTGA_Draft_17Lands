//! Dark theme close to the Python app's default (ttkbootstrap "darkly").

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
pub const BORDER: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
pub const TEXT: Color32 = Color32::from_rgb(0xf0, 0xf0, 0xf0);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0xad, 0xb5, 0xbd);
pub const ACCENT: Color32 = Color32::from_rgb(0x37, 0x5a, 0x7f);
pub const ACCENT_BRIGHT: Color32 = Color32::from_rgb(0x4a, 0x8a, 0xc4);
pub const SUCCESS: Color32 = Color32::from_rgb(0x00, 0xbc, 0x8c);
pub const WARNING: Color32 = Color32::from_rgb(0xf3, 0x9c, 0x12);
pub const ERROR: Color32 = Color32::from_rgb(0xe7, 0x4c, 0x3c);
pub const GOLD: Color32 = Color32::from_rgb(0xd4, 0xaf, 0x37);

/// Install the theme on the context.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = Color32::from_rgb(0x28, 0x28, 0x28);
    visuals.override_text_color = Some(TEXT);
    visuals.hyperlink_color = ACCENT_BRIGHT;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    let radius = CornerRadius::same(3);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = BG_PANEL;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    widgets.inactive.bg_fill = BG_INPUT;
    widgets.inactive.weak_bg_fill = BG_INPUT;
    widgets.hovered.bg_fill = BG_HOVER;
    widgets.hovered.weak_bg_fill = BG_HOVER;
    widgets.active.bg_fill = ACCENT;
    widgets.active.weak_bg_fill = ACCENT;
    widgets.open.bg_fill = BG_HOVER;
    for w in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        w.corner_radius = radius;
    }
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.12;
        style.spacing.item_spacing = egui::vec2(8.0, 5.0);
    });
}

/// Pip colors for the five Magic colors, as `(background, text)`.
pub fn mana_colors(symbol: &str) -> (Color32, Color32) {
    let dark = Color32::from_rgb(0x15, 0x15, 0x15);
    match symbol {
        "W" => (Color32::from_rgb(0xf8, 0xe7, 0xb9), dark),
        "U" => (Color32::from_rgb(0x7a, 0xc0, 0xe8), dark),
        "B" => (Color32::from_rgb(0x9a, 0x8f, 0x8a), dark),
        "R" => (Color32::from_rgb(0xf0, 0x8c, 0x6e), dark),
        "G" => (Color32::from_rgb(0x7f, 0xc4, 0x93), dark),
        _ => (Color32::from_rgb(0x5a, 0x5a, 0x5a), TEXT),
    }
}

/// Score color from red through amber to green, for 0..=100.
pub fn score_color(score: f64) -> Color32 {
    let t = (score / 100.0).clamp(0.0, 1.0) as f32;
    let (from, to, local) = if t < 0.5 {
        (ERROR, WARNING, t * 2.0)
    } else {
        (WARNING, SUCCESS, (t - 0.5) * 2.0)
    };
    from.lerp_to_gamma(to, local)
}

/// Name color by rarity.
pub fn rarity_color(rarity: &str) -> Color32 {
    match rarity {
        "mythic" => Color32::from_rgb(0xf3, 0x7b, 0x2c),
        "rare" => GOLD,
        "uncommon" => Color32::from_rgb(0xb8, 0xc6, 0xd2),
        _ => TEXT,
    }
}
