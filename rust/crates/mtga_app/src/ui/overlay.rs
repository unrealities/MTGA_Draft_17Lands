//! Compact, read-only draft overlay.
//!
//! This is deliberately only a root-window layout. The caller opts into it
//! when constructing the app; Sway or macOS then owns normal window placement,
//! decoration, moving, closing, and any sticky/floating policy. In particular,
//! it does not create a second viewport or request compositor-specific state.

use eframe::egui::{self, Align, Grid, Layout, RichText, ScrollArea, Ui};

use super::MtgaApp;
use crate::draft::DraftStatus;
use crate::theme;

impl MtgaApp {
    /// Draw the small, passive overlay view.
    ///
    /// It deliberately exposes no draft controls: a live source reports Arena
    /// picks, and demo picks remain available only in the full dashboard.
    pub(super) fn overlay(&mut self, ui: &mut Ui) {
        let (status_color, status) = match self.snapshot.status {
            DraftStatus::Drafting if self.snapshot.pack_number == 0 => {
                (theme::SUCCESS, self.snapshot.event.clone())
            }
            DraftStatus::Drafting => (
                theme::SUCCESS,
                format!(
                    "Pack {} · Pick {}",
                    self.snapshot.pack_number, self.snapshot.pick_number
                ),
            ),
            DraftStatus::Complete => (theme::ACCENT_BRIGHT, "Draft complete".to_owned()),
            DraftStatus::Waiting => (theme::TEXT_MUTED, "Waiting for draft…".to_owned()),
        };

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("MTGA Draft Tool").strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(status).strong().color(status_color));
                });
            });
            let source = if self.live.is_some() {
                "Arena live log".to_owned()
            } else {
                self.source.describe()
            };
            ui.label(RichText::new(source).small().color(theme::TEXT_MUTED));
            if let Some(note) = &self.live_note {
                ui.label(RichText::new(note).small().color(theme::WARNING));
            }
            if let Some(error) = &self.error {
                ui.label(
                    RichText::new(format!("⚠ {error}"))
                        .small()
                        .color(theme::ERROR),
                );
            }
            if self.loading.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Loading dataset…").color(theme::TEXT_MUTED));
                });
            }

            ui.add_space(4.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("CURRENT PACK").small().strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Pool: {} card{} · {} distinct",
                            self.analysis.pool_size,
                            if self.analysis.pool_size == 1 {
                                ""
                            } else {
                                "s"
                            },
                            self.analysis.pool.len(),
                        ))
                        .small()
                        .color(theme::TEXT_MUTED),
                    );
                });
            });

            if self.analysis.rows.is_empty() {
                let message = if self.loading.is_some() {
                    "Scores will appear after the dataset loads."
                } else if self.snapshot.status == DraftStatus::Complete {
                    "No cards remain in this draft."
                } else {
                    "Waiting for a scored pack."
                };
                ui.label(RichText::new(message).color(theme::TEXT_MUTED));
            } else {
                ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        Grid::new("overlay_pack_rows")
                            .num_columns(2)
                            .spacing(egui::vec2(10.0, 3.0))
                            .striped(true)
                            .show(ui, |ui| {
                                for row in &self.analysis.rows {
                                    ui.label(
                                        RichText::new(row.card.name_or_empty())
                                            .color(theme::rarity_color(&row.card.rarity)),
                                    );
                                    let score = row.rec.contextual_score;
                                    ui.label(
                                        RichText::new(format!("{score:.1}"))
                                            .strong()
                                            .color(theme::score_color(score)),
                                    );
                                    ui.end_row();
                                }
                            });
                    });
            }

            ui.add_space(3.0);
            let message = if self.live.is_some() {
                "Read-only overlay — make picks in Arena."
            } else {
                "Read-only preview — omit --overlay to play the demo."
            };
            ui.label(RichText::new(message).small().color(theme::TEXT_MUTED));
        });
    }
}
