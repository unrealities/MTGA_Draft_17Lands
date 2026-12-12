//! Right sidebar: advisor verdict, pool summary, signals.

use eframe::egui::{self, Align2, FontId, RichText, Sense, Ui, vec2};
use mtga_core::constants::CARD_COLORS;

use super::MtgaApp;
use super::widgets::{card_preview, mana_cost, placeholder, section_title};
use crate::session::CURVE_MAX;
use crate::theme;

impl MtgaApp {
    pub(super) fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            section_title(ui, "ADVISOR");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("▶").on_hover_text("Hide sidebar").clicked() {
                    self.ui.sidebar_visible = false;
                }
            });
        });
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.advisor_card(ui);
                ui.add_space(10.0);
                self.pool_summary(ui);
                ui.add_space(10.0);
                section_title(ui, "SIGNALS");
                placeholder(
                    ui,
                    "Needs the signals port and the log scanner's pack history.",
                );
            });
    }

    fn advisor_card(&mut self, ui: &mut Ui) {
        let Some(id) = self.selected_id() else {
            placeholder(ui, "Recommendations appear once a pack is on screen.");
            return;
        };
        let Some(row) = self.analysis.rows.iter().find(|r| r.id == id) else {
            return;
        };
        let is_top = self.analysis.rows.first().is_some_and(|r| r.id == row.id);
        ui.label(
            RichText::new(if is_top { "Top pick" } else { "Selected" })
                .small()
                .color(theme::TEXT_MUTED),
        );
        let name = ui.label(
            RichText::new(row.card.name_or_empty())
                .size(17.0)
                .strong()
                .color(theme::rarity_color(&row.card.rarity)),
        );
        name.on_hover_ui_at_pointer(|ui| card_preview(ui, &mut self.images, &row.card));
        ui.horizontal(|ui| {
            mana_cost(ui, &row.card.mana_cost);
            ui.label(RichText::new(row.card.types.join(" ")).color(theme::TEXT_MUTED));
        });
        ui.horizontal(|ui| {
            let score = row.rec.contextual_score;
            ui.label(
                RichText::new(format!("{score:.1}"))
                    .size(24.0)
                    .strong()
                    .color(theme::score_color(score)),
            );
            ui.label(RichText::new("score").color(theme::TEXT_MUTED));
            if row.rec.is_elite {
                ui.label(RichText::new("★ elite").color(theme::GOLD));
            }
        });
        if row.rec.reasoning.is_empty() {
            ui.label(RichText::new("No adjustments from the advisor.").color(theme::TEXT_MUTED));
        }
        for reason in &row.rec.reasoning {
            ui.label(format!("• {reason}"));
        }
        if !row.rec.tags.is_empty() {
            ui.label(
                RichText::new(row.rec.tags.join(", "))
                    .small()
                    .color(theme::TEXT_MUTED),
            );
        }
    }

    fn pool_summary(&self, ui: &mut Ui) {
        let a = &self.analysis;
        section_title(ui, &format!("POOL ({} cards)", a.pool_size));
        if a.pool_size == 0 {
            placeholder(ui, "Nothing picked yet.");
            return;
        }
        let lane = if a.main_colors.is_empty() {
            "undecided".to_string()
        } else {
            a.main_colors.join("")
        };
        ui.label(format!("Lane: {lane}  ({})", a.main_archetype));

        let max = a.color_counts.values().copied().max().unwrap_or(0).max(1) as f32;
        for color in CARD_COLORS {
            let weight = a.color_counts.get(*color).copied().unwrap_or(0);
            ui.horizontal(|ui| {
                let (bg, fg) = theme::mana_colors(color);
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 14.0), Sense::hover());
                ui.painter().rect_filled(rect, 3.0, bg);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    color,
                    FontId::monospace(10.0),
                    fg,
                );
                let width = (ui.available_width() - 34.0).max(20.0);
                let (bar, _) = ui.allocate_exact_size(vec2(width, 10.0), Sense::hover());
                ui.painter().rect_filled(bar, 2.0, theme::BG_INPUT);
                let filled = egui::Rect::from_min_size(
                    bar.min,
                    vec2(bar.width() * weight as f32 / max, bar.height()),
                );
                ui.painter().rect_filled(filled, 2.0, bg);
                ui.label(
                    RichText::new(weight.to_string())
                        .small()
                        .color(theme::TEXT_MUTED),
                );
            });
        }

        ui.add_space(6.0);
        let m = &a.pool_metrics;
        ui.label(format!(
            "Early plays {}/7   Removal {}/3   Fixing {}   Creatures {}",
            m.early_plays, m.hard_removal_count, m.fixing_count, m.creature_count
        ));

        ui.add_space(6.0);
        ui.label(RichText::new("Curve").small().color(theme::TEXT_MUTED));
        let tallest = a.curve.iter().copied().max().unwrap_or(0).max(1) as f32;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (cmc, count) in a.curve.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 46.0), Sense::hover());
                    let height = 40.0 * *count as f32 / tallest;
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(rect.left(), rect.bottom() - height),
                        rect.right_bottom(),
                    );
                    ui.painter().rect_filled(bar, 2.0, theme::ACCENT_BRIGHT);
                    if *count > 0 {
                        ui.painter().text(
                            egui::pos2(rect.center().x, bar.top() - 1.0),
                            Align2::CENTER_BOTTOM,
                            count.to_string(),
                            FontId::monospace(9.0),
                            theme::TEXT_MUTED,
                        );
                    }
                    let label = if cmc == CURVE_MAX {
                        format!("{cmc}+")
                    } else {
                        cmc.to_string()
                    };
                    ui.label(RichText::new(label).small().color(theme::TEXT_MUTED));
                });
            }
        });
    }
}
