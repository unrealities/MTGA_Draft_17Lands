//! Read-only deck suggestions. Each worker is bound to the pool and the
//! dataset generation that launched it; stale results never reach the tab.

use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};

use eframe::egui::{self, RichText, Ui};
use mtga_core::advisor::deck_builder::{DeckSuggestion, suggest_deck};
use mtga_core::card::Card;
use mtga_core::set_metrics::SetMetrics;

use crate::session::PoolEntry;
use crate::theme;

#[derive(PartialEq)]
struct Input {
    pool: Vec<(Arc<Card>, usize)>,
    event: String,
    dataset: u64,
}

impl Input {
    fn expanded_pool(&self) -> Vec<Card> {
        self.pool
            .iter()
            .flat_map(|(card, count)| {
                let mut copy = Card::clone(card);
                copy.count = Some(1);
                std::iter::repeat_n(copy, *count)
            })
            .collect()
    }
}

struct Pending {
    input: Input,
    result: Receiver<Vec<DeckSuggestion>>,
}

#[derive(Default)]
pub(super) struct DeckPanel {
    input: Option<Input>,
    suggestions: Option<Vec<DeckSuggestion>>,
    pending: Option<Pending>,
    selected: usize,
    dataset: u64,
}

impl DeckPanel {
    pub(super) fn invalidate_dataset(&mut self) {
        self.dataset = self.dataset.wrapping_add(1);
        self.suggestions = None;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        pool: &[PoolEntry],
        metrics: Option<&SetMetrics>,
        event: &str,
    ) {
        let input = Input {
            pool: pool
                .iter()
                .map(|entry| (Arc::clone(&entry.card), entry.count))
                .collect(),
            event: event.to_owned(),
            dataset: self.dataset,
        };
        self.poll(&input);

        let playable: usize = pool
            .iter()
            .filter(|entry| !entry.card.types.iter().any(|t| t == "Land"))
            .map(|entry| entry.count)
            .sum();
        let Some(metrics) = metrics.filter(|_| playable >= 15) else {
            ui.label("Deck suggestions need a loaded dataset and at least 15 nonland cards.");
            return;
        };

        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.pending.is_none(), egui::Button::new("Suggest decks"))
                .clicked()
            {
                let cards = input.expanded_pool();
                let event = input.event.clone();
                let metrics = metrics.clone();
                let ctx = ui.ctx().clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(suggest_deck(&cards, &metrics, &event, None));
                    ctx.request_repaint();
                });
                self.pending = Some(Pending { input, result: rx });
            }
            if self.pending.is_some() {
                ui.spinner();
                ui.label("Calculating deck options…");
            }
        });
        let Some(suggestions) = &self.suggestions else {
            return;
        };
        if suggestions.is_empty() {
            ui.label("No deck could be built from the current pool.");
            return;
        }

        self.selected = self.selected.min(suggestions.len() - 1);
        egui::ComboBox::from_id_salt("deck_suggestion")
            .selected_text(suggestion_label(&suggestions[self.selected]))
            .show_ui(ui, |ui| {
                for (index, suggestion) in suggestions.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, index, suggestion_label(suggestion));
                }
            });
        let suggestion = &suggestions[self.selected];
        egui::ScrollArea::vertical()
            .id_salt("deck_suggestion_cards")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new(&suggestion.breakdown).color(theme::TEXT_MUTED));
                for card in &suggestion.deck_cards {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{:>2}", card.count_or_one()));
                        ui.label(card.name_or_empty());
                        ui.label(RichText::new(&card.mana_cost).color(theme::TEXT_MUTED));
                    });
                }
            });
    }

    fn poll(&mut self, input: &Input) {
        if self.input.as_ref() != Some(input) {
            self.input = Some(Input {
                pool: input.pool.clone(),
                event: input.event.clone(),
                dataset: input.dataset,
            });
            self.suggestions = None;
            self.selected = 0;
        }
        if let Some(pending) = &self.pending {
            match pending.result.try_recv() {
                Ok(result) => {
                    if &pending.input == input {
                        self.suggestions = Some(result);
                        self.selected = 0;
                    }
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}

fn suggestion_label(deck: &DeckSuggestion) -> String {
    format!(
        "{} {} — {:.1} ({})",
        deck.archetype_key, deck.label_prefix, deck.rating, deck.record
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(dataset: u64) -> Input {
        Input {
            pool: vec![(Arc::new(Card::named("Sample")), 3)],
            event: "TradDraft".into(),
            dataset,
        }
    }

    #[test]
    fn expands_stacked_pool_before_running_the_builder() {
        let cards = input(1).expanded_pool();
        assert_eq!(cards.len(), 3);
        assert!(cards.iter().all(|card| card.count == Some(1)));
    }

    #[test]
    fn stale_worker_result_is_dropped_after_dataset_changes() {
        let (tx, result) = mpsc::channel();
        let mut panel = DeckPanel {
            pending: Some(Pending {
                input: input(1),
                result,
            }),
            ..DeckPanel::default()
        };
        tx.send(Vec::new()).unwrap();
        panel.poll(&input(2));
        assert!(panel.suggestions.is_none());
        assert!(panel.pending.is_none());
    }
}
