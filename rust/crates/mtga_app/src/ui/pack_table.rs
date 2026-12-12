//! "Live pack: tactical evaluation": the table of the current pack.

use std::cmp::Ordering;

use eframe::egui::{self, Align, Label, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use super::MtgaApp;
use super::widgets::{card_preview, mana_cost, number, pct};
use crate::session::PackRow;
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Score,
    Card,
    Cost,
    Z,
    Wheel,
    Gihwr,
    Lane,
    Ohwr,
    Iwd,
    Alsa,
    Ata,
    Why,
}

impl Col {
    fn title(self) -> &'static str {
        match self {
            Col::Score => "Score",
            Col::Card => "Card",
            Col::Cost => "Cost",
            Col::Z => "Z",
            Col::Wheel => "Wheel",
            Col::Gihwr => "GIH WR",
            Col::Lane => "Lane WR",
            Col::Ohwr => "OH WR",
            Col::Iwd => "IWD",
            Col::Alsa => "ALSA",
            Col::Ata => "ATA",
            Col::Why => "Advisor notes",
        }
    }

    /// Sorting a column first goes best-first: numbers high to low, names A-Z.
    fn default_ascending(self) -> bool {
        matches!(self, Col::Card | Col::Cost | Col::Alsa | Col::Ata)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub col: Col,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            col: Col::Score,
            ascending: false,
        }
    }
}

impl Sort {
    /// Click on a header: a new column starts in its natural direction, the
    /// same column flips it.
    pub fn toggled(self, col: Col) -> Self {
        if self.col == col {
            Self {
                col,
                ascending: !self.ascending,
            }
        } else {
            Self {
                col,
                ascending: col.default_ascending(),
            }
        }
    }
}

fn opt_cmp(a: Option<f64>, b: Option<f64>) -> Ordering {
    // Missing values sort last in either direction; the caller reverses only
    // present values.
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

fn compare(a: &PackRow, b: &PackRow, col: Col) -> Ordering {
    match col {
        Col::Score | Col::Why => a.rec.contextual_score.total_cmp(&b.rec.contextual_score),
        Col::Card => a.card.name_or_empty().cmp(b.card.name_or_empty()),
        Col::Cost => a.card.cmc.total_cmp(&b.card.cmc),
        Col::Z => a.rec.z_score.total_cmp(&b.rec.z_score),
        Col::Wheel => a.rec.wheel_chance.total_cmp(&b.rec.wheel_chance),
        Col::Gihwr => opt_cmp(a.all.gihwr, b.all.gihwr),
        Col::Lane => opt_cmp(a.lane.and_then(|s| s.gihwr), b.lane.and_then(|s| s.gihwr)),
        Col::Ohwr => opt_cmp(a.all.ohwr, b.all.ohwr),
        Col::Iwd => opt_cmp(a.all.iwd, b.all.iwd),
        Col::Alsa => opt_cmp(a.all.alsa, b.all.alsa),
        Col::Ata => opt_cmp(a.all.ata, b.all.ata),
    }
}

/// Row indices in display order. Ties keep the advisor's order.
pub fn sorted_order(rows: &[PackRow], sort: Sort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let ord = compare(&rows[a], &rows[b], sort.col);
        if sort.ascending { ord } else { ord.reverse() }
    });
    order
}

impl MtgaApp {
    pub(super) fn pack_table(&mut self, ui: &mut Ui) {
        if self.analysis.rows.is_empty() {
            self.pack_placeholder(ui);
            return;
        }
        if self.analysis.unknown_ids > 0 {
            ui.label(
                RichText::new(format!(
                    "{} card{} in this pack are not present in the loaded dataset.",
                    self.analysis.unknown_ids,
                    if self.analysis.unknown_ids == 1 {
                        ""
                    } else {
                        "s"
                    }
                ))
                .color(theme::WARNING),
            );
        }
        let order = sorted_order(&self.analysis.rows, self.ui.sort);
        let selected = self.selected_id();
        let mut clicked: Option<String> = None;
        let mut picked: Option<String> = None;
        let mut new_sort = self.ui.sort;
        let interactive = self.source.interactive();
        let lane_title = if self.analysis.main_archetype.is_empty()
            || self.analysis.main_archetype == "All Decks"
        {
            "Lane WR".to_string()
        } else {
            format!("{} WR", self.analysis.main_archetype)
        };

        let rows = &self.analysis.rows;
        let images = &mut self.images;
        let sort = self.ui.sort;
        let cols = [
            Col::Score,
            Col::Card,
            Col::Cost,
            Col::Z,
            Col::Wheel,
            Col::Gihwr,
            Col::Lane,
            Col::Ohwr,
            Col::Iwd,
            Col::Alsa,
            Col::Ata,
            Col::Why,
        ];
        TableBuilder::new(ui)
            .id_salt("pack_table")
            .striped(true)
            .sense(Sense::click())
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(58.0))
            .column(Column::initial(190.0).at_least(110.0).clip(true))
            .column(Column::initial(86.0).at_least(50.0).clip(true))
            .column(Column::exact(46.0))
            .column(Column::exact(56.0))
            .column(Column::exact(66.0))
            .column(Column::initial(76.0).at_least(60.0).clip(true))
            .column(Column::exact(60.0))
            .column(Column::exact(52.0))
            .column(Column::exact(52.0))
            .column(Column::exact(52.0))
            .column(Column::remainder().at_least(120.0).clip(true))
            .header(24.0, |mut header| {
                for col in cols {
                    header.col(|ui| {
                        let mut text = if col == Col::Lane {
                            lane_title.clone()
                        } else {
                            col.title().to_string()
                        };
                        if sort.col == col {
                            text.push_str(if sort.ascending { " ▲" } else { " ▼" });
                        }
                        let label = Label::new(RichText::new(text).strong().color(theme::TEXT))
                            .sense(Sense::click());
                        if ui
                            .add(label)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            new_sort = sort.toggled(col);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, order.len(), |mut row| {
                    let data = &rows[order[row.index()]];
                    row.set_selected(selected.as_deref() == Some(data.id.as_str()));
                    row.col(|ui| {
                        let score = data.rec.contextual_score;
                        ui.label(
                            RichText::new(format!("{score:.1}"))
                                .strong()
                                .color(theme::score_color(score)),
                        );
                        if data.rec.is_elite {
                            ui.label(RichText::new("★").color(theme::GOLD));
                        }
                    });
                    row.col(|ui| {
                        let color = theme::rarity_color(&data.card.rarity);
                        ui.add(
                            Label::new(
                                RichText::new(data.card.name_or_empty())
                                    .color(color)
                                    .strong(),
                            )
                            .truncate(),
                        );
                    });
                    row.col(|ui| mana_cost(ui, &data.card.mana_cost));
                    row.col(|ui| {
                        let z = data.rec.z_score;
                        let color = if z >= 1.0 {
                            theme::SUCCESS
                        } else if z <= -1.0 {
                            theme::ERROR
                        } else {
                            theme::TEXT
                        };
                        ui.label(RichText::new(format!("{z:+.2}")).color(color));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}%", data.rec.wheel_chance));
                    });
                    row.col(|ui| {
                        ui.label(pct(data.all.gihwr));
                    });
                    row.col(|ui| {
                        ui.label(pct(data.lane.and_then(|s| s.gihwr)));
                    });
                    row.col(|ui| {
                        ui.label(pct(data.all.ohwr));
                    });
                    row.col(|ui| {
                        ui.label(number(data.all.iwd, 2));
                    });
                    row.col(|ui| {
                        ui.label(number(data.all.alsa, 2));
                    });
                    row.col(|ui| {
                        ui.label(number(data.all.ata, 2));
                    });
                    row.col(|ui| {
                        ui.add(
                            Label::new(
                                RichText::new(data.rec.reasoning.join(" · "))
                                    .color(theme::TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                    let response = row.response();
                    if response.clicked() {
                        clicked = Some(data.id.clone());
                    }
                    if interactive && response.double_clicked() {
                        picked = Some(data.id.clone());
                    }
                    response.on_hover_ui_at_pointer(|ui| card_preview(ui, images, &data.card));
                });
            });

        self.ui.sort = new_sort;
        if let Some(id) = clicked {
            self.ui.selected = Some(id);
        }
        if let Some(id) = picked {
            self.pick(&id);
        }
    }

    fn pack_placeholder(&self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            let (title, hint) = if self.loading.is_some() {
                ("Loading dataset…", "Reading the 17Lands file.")
            } else if self.session.is_none() {
                ("No dataset loaded", "Pick a set, event and user group in the top bar.")
            } else if self.snapshot.status == crate::draft::DraftStatus::Complete {
                ("Draft complete", "Start a new demo draft from the top bar.")
            } else {
                (
                    "Waiting for draft to begin...",
                    "Ensure 'Detailed Logs (Plugin Support)' is checked in your MTGA Account Settings.",
                )
            };
            ui.label(RichText::new(title).size(18.0).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(hint).color(theme::TEXT_MUTED));
            if self.loading.is_some() {
                ui.add_space(8.0);
                ui.spinner();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::CardStats;
    use mtga_core::advisor::schema::Recommendation;
    use mtga_core::card::Card;
    use std::sync::Arc;

    fn row(name: &str, score: f64, gihwr: Option<f64>) -> PackRow {
        PackRow {
            id: name.to_string(),
            card: Arc::new(Card::named(name)),
            rec: Recommendation::new(name, score, 0.0, 0.0, vec![]),
            all: CardStats {
                gihwr,
                ..CardStats::default()
            },
            lane: None,
        }
    }

    #[test]
    fn default_sort_is_score_descending() {
        let rows = [
            row("b", 40.0, None),
            row("a", 70.0, None),
            row("c", 55.0, None),
        ];
        assert_eq!(sorted_order(&rows, Sort::default()), [1, 2, 0]);
    }

    #[test]
    fn header_click_switches_column_then_flips() {
        let sort = Sort::default().toggled(Col::Card);
        assert_eq!(
            sort,
            Sort {
                col: Col::Card,
                ascending: true
            }
        );
        assert!(!sort.toggled(Col::Card).ascending);
        assert!(!Sort::default().toggled(Col::Gihwr).ascending);
    }

    #[test]
    fn name_sort_and_stable_ties() {
        let rows = [
            row("b", 1.0, None),
            row("a", 1.0, None),
            row("c", 1.0, None),
        ];
        let by_name = Sort {
            col: Col::Card,
            ascending: true,
        };
        assert_eq!(sorted_order(&rows, by_name), [1, 0, 2]);
        assert_eq!(sorted_order(&rows, Sort::default()), [0, 1, 2]);
    }

    #[test]
    fn missing_stats_sort_below_present_ones_when_descending() {
        let rows = [
            row("a", 0.0, None),
            row("b", 0.0, Some(51.0)),
            row("c", 0.0, Some(58.0)),
        ];
        let sort = Sort {
            col: Col::Gihwr,
            ascending: false,
        };
        assert_eq!(sorted_order(&rows, sort), [2, 1, 0]);
    }
}
