//! Bottom tabs, as in the Python notebook.

use eframe::egui::{self, Label, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use super::MtgaApp;
use super::widgets::{card_preview, mana_cost, placeholder};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Datasets,
    CardPool,
    DeckBuilder,
    CustomDeck,
    Comparisons,
    TierLists,
}

impl Tab {
    const ALL: [Tab; 6] = [
        Tab::Datasets,
        Tab::CardPool,
        Tab::DeckBuilder,
        Tab::CustomDeck,
        Tab::Comparisons,
        Tab::TierLists,
    ];

    fn title(self) -> &'static str {
        match self {
            Tab::Datasets => "Datasets",
            Tab::CardPool => "Card Pool",
            Tab::DeckBuilder => "Deck Builder",
            Tab::CustomDeck => "Custom Deck",
            Tab::Comparisons => "Comparisons",
            Tab::TierLists => "Tier Lists",
        }
    }
}

impl MtgaApp {
    pub(super) fn tabs(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                if ui
                    .selectable_label(self.ui.tab == tab, tab.title())
                    .clicked()
                {
                    self.ui.tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.ui.sidebar_visible && ui.small_button("◀ Sidebar").clicked() {
                    self.ui.sidebar_visible = true;
                }
                if ui.small_button("▼ Hide Tabs").clicked() {
                    self.ui.tabs_visible = false;
                }
            });
        });
        ui.separator();
        match self.ui.tab {
            Tab::Datasets => self.datasets_tab(ui),
            Tab::CardPool => self.pool_tab(ui),
            Tab::DeckBuilder => self.deck_panel.show(
                ui,
                &self.analysis.pool,
                self.session.as_ref().map(crate::session::Session::metrics),
                &self.snapshot.event,
            ),
            Tab::CustomDeck => placeholder(ui, "Custom deck: not started."),
            Tab::Comparisons => placeholder(ui, "Comparisons: not started."),
            Tab::TierLists => placeholder(ui, "Tier lists are not yet wired into this window."),
        }
    }

    pub(super) fn tab_strip_collapsed(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.small_button("▲ Show Tabs").clicked() {
                self.ui.tabs_visible = true;
            }
            if !self.ui.sidebar_visible && ui.small_button("◀ Sidebar").clicked() {
                self.ui.sidebar_visible = true;
            }
        });
    }

    fn datasets_tab(&mut self, ui: &mut Ui) {
        if self.files.is_empty() {
            placeholder(
                ui,
                "No local dataset files found. The desktop downloader isn't wired up yet.",
            );
            return;
        }
        let ctx = ui.ctx().clone();
        let current = self.current.clone();
        let mut load = None;
        TableBuilder::new(ui)
            .id_salt("datasets_table")
            .striped(true)
            .sense(Sense::click())
            .column(Column::exact(80.0))
            .column(Column::exact(170.0))
            .column(Column::exact(90.0))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for t in ["Set", "Event", "Users", "File"] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).strong());
                    });
                }
            })
            .body(|body| {
                body.rows(22.0, self.files.len(), |mut row| {
                    let file = &self.files[row.index()];
                    row.set_selected(current.as_deref() == Some(file.path.as_path()));
                    row.col(|ui| {
                        ui.label(&file.set);
                    });
                    row.col(|ui| {
                        ui.label(&file.event);
                    });
                    row.col(|ui| {
                        ui.label(&file.users);
                    });
                    row.col(|ui| {
                        let name = file
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        ui.add(Label::new(RichText::new(name).color(theme::TEXT_MUTED)).truncate());
                    });
                    if self.live.is_none() && row.response().double_clicked() {
                        load = Some(file.path.clone());
                    }
                });
            });
        if let Some(path) = load {
            self.load_dataset(&ctx, &path);
        }
    }

    fn pool_tab(&mut self, ui: &mut Ui) {
        if self.analysis.pool.is_empty() {
            placeholder(ui, "No cards picked yet.");
            return;
        }
        let pool = &self.analysis.pool;
        let images = &mut self.images;
        TableBuilder::new(ui)
            .id_salt("pool_table")
            .striped(true)
            .sense(Sense::hover())
            .column(Column::exact(36.0))
            .column(Column::exact(200.0))
            .column(Column::exact(100.0))
            .column(Column::exact(40.0))
            .column(Column::exact(80.0))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for t in ["#", "Card", "Cost", "MV", "GIH WR", "Types"] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).strong());
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, pool.len(), |mut row| {
                    let entry = &pool[row.index()];
                    let card = &entry.card;
                    row.col(|ui| {
                        ui.label(entry.count.to_string());
                    });
                    row.col(|ui| {
                        ui.label(
                            RichText::new(card.name_or_empty())
                                .color(theme::rarity_color(&card.rarity)),
                        );
                    });
                    row.col(|ui| mana_cost(ui, &card.mana_cost));
                    row.col(|ui| {
                        ui.label(format!("{}", card.cmc));
                    });
                    row.col(|ui| {
                        let wr = card
                            .stats("All Decks")
                            .and_then(|s| s.gihwr)
                            .filter(|v| *v != 0.0);
                        ui.label(super::widgets::pct(wr));
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(card.types.join(" ")).color(theme::TEXT_MUTED));
                    });
                    row.response()
                        .on_hover_ui_at_pointer(|ui| card_preview(ui, images, card));
                });
            });
    }
}
