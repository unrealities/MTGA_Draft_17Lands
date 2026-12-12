//! Small shared widgets: mana cost, card preview, placeholders.

use eframe::egui::{self, Align, Color32, FontId, RichText, TextFormat, Ui, text::LayoutJob};
use mtga_core::card::Card;

use crate::images::{ImageCache, ImageState};
use crate::theme;

/// Width of the card image in the hover preview.
const PREVIEW_WIDTH: f32 = 260.0;

/// A cost like `{2}{W}{U/B}` as colored chips.
pub fn mana_cost_job(cost: &str, size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = FontId::monospace(size);
    let mut rest = cost;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        let symbol = &rest[start + 1..start + len];
        let first = symbol.split('/').next().unwrap_or("");
        let (background, color) = theme::mana_colors(first);
        job.append(
            &format!(" {symbol} "),
            0.0,
            TextFormat {
                font_id: font.clone(),
                color,
                background,
                valign: Align::Center,
                ..Default::default()
            },
        );
        job.append(
            " ",
            0.0,
            TextFormat {
                font_id: font.clone(),
                ..Default::default()
            },
        );
        rest = &rest[start + len + 1..];
    }
    job
}

pub fn mana_cost(ui: &mut Ui, cost: &str) {
    if cost.is_empty() {
        ui.label(RichText::new("—").color(theme::TEXT_MUTED));
    } else {
        ui.label(mana_cost_job(cost, 11.0));
    }
}

/// A muted one-line note, for areas whose data source is not built yet.
pub fn placeholder(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).italics().color(theme::TEXT_MUTED));
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .strong()
            .size(12.0)
            .color(theme::TEXT_MUTED),
    );
}

/// `value` as a percentage with one decimal, or an em dash.
pub fn pct(value: Option<f64>) -> String {
    value.map_or_else(|| "—".to_string(), |v| format!("{v:.1}%"))
}

pub fn number(value: Option<f64>, decimals: usize) -> String {
    value.map_or_else(|| "—".to_string(), |v| format!("{v:.decimals$}"))
}

/// Card hover preview: the image, or its text while the image loads or when it
/// cannot be fetched. Put it in `on_hover_ui_at_pointer`; egui drops the
/// tooltip as soon as the pointer leaves the widget.
pub fn card_preview(ui: &mut Ui, images: &mut ImageCache, card: &Card) {
    let ctx = ui.ctx().clone();
    ui.set_max_width(PREVIEW_WIDTH);
    let url = card.image.first().filter(|u| !u.is_empty());
    let state = url.map_or(ImageState::Failed, |url| images.get(&ctx, url));
    match state {
        ImageState::Ready(texture) => {
            let size = texture.resolution_vec2();
            let scale = PREVIEW_WIDTH / size.x;
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(size * scale)
                    .corner_radius(10),
            );
        }
        ImageState::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(card.name_or_empty()).strong());
            });
            ui.label(RichText::new("Loading image…").color(theme::TEXT_MUTED));
        }
        ImageState::Failed => {
            ui.label(RichText::new(card.name_or_empty()).strong());
            ui.label(mana_cost_job(&card.mana_cost, 12.0));
            ui.label(RichText::new(card.types.join(" ")).color(theme::TEXT_MUTED));
            let text = card.rules_text();
            if !text.is_empty() {
                ui.label(text);
            }
            if url.is_some() {
                ui.label(RichText::new("Image unavailable").color(theme::WARNING));
            }
        }
    }
}

/// A colored dot for the status line.
pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}
