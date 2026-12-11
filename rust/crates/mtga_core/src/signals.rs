//! Port of `src/signals.py`: pack and wheel signals per color.
//!
//! `SignalCalculator` only uses its `SetMetrics` in the constructor, to read the
//! baseline win rate, so it keeps just that number. The metrics and the dataset
//! come in through the [`SetMetricsSource`] and [`CardLookup`] traits of
//! `card_logic` (the real types are not ported yet).
//!
//! Deviations from Python: results are `IndexMap<String, f64>` in WUBRG order,
//! and a card whose stat is JSON `null` counts as missing instead of raising
//! (Python swallows that error and skips the card in `calculate_pack_signals`).

use indexmap::IndexMap;

use crate::card::Card;
use crate::card_logic::{CardLookup, SetMetricsSource, get_card_colors};
use crate::constants;

pub struct SignalCalculator {
    pub baseline_wr: f64,
}

fn zeroed() -> IndexMap<String, f64> {
    constants::CARD_COLORS
        .iter()
        .map(|c| ((*c).to_string(), 0.0))
        .collect()
}

impl SignalCalculator {
    pub fn new(set_metrics: &dyn SetMetricsSource) -> Self {
        // The global average win rate for "All Decks" is the baseline.
        let (mut baseline_wr, _) = set_metrics.get_metrics(
            constants::FILTER_OPTION_ALL_DECKS,
            constants::DATA_FIELD_GIHWR,
        );
        if baseline_wr == 0.0 {
            baseline_wr = 54.0;
        }
        Self { baseline_wr }
    }

    /// Standard lateness signal (seeing good cards late).
    pub fn calculate_pack_signals(
        &self,
        pack_cards: &[Card],
        current_pick: f64,
    ) -> IndexMap<String, f64> {
        let mut color_signals = zeroed();
        for card in pack_cards {
            let stats = card.deck_colors.get(constants::FILTER_OPTION_ALL_DECKS);
            let gihwr = stats.and_then(|s| s.gihwr).unwrap_or(0.0);
            let ata = stats.and_then(|s| s.ata).unwrap_or(0.0);
            if gihwr <= self.baseline_wr || ata == 0.0 {
                continue;
            }
            let lateness = current_pick - ata;
            if lateness <= 0.0 {
                continue;
            }
            let quality_diff = gihwr - self.baseline_wr;
            let card_score = lateness * quality_diff;
            self._distribute_score(card, card_score, &mut color_signals);
        }
        color_signals
    }

    /// v4 logic: compares P1P9 content to P1P1 content. Calculates the
    /// "retention rate" of quality for each color. If high quality cards
    /// returned the lane is open; if only trash returned it is closed.
    pub fn calculate_wheel_signals(
        &self,
        current_pack_cards: &[Card],
        original_pack_ids: &[String],
        dataset: &dyn CardLookup,
    ) -> IndexMap<String, f64> {
        let original_cards = dataset.get_data_by_id(original_pack_ids);

        // 1. Sum "quality" (WR > baseline) for P1P1 by color.
        let mut p1_quality = zeroed();
        for card in &original_cards {
            self._add_card_quality(card, &mut p1_quality);
        }
        // 2. Sum quality for P1P9 (current pack) by color.
        let mut p9_quality = zeroed();
        for card in current_pack_cards {
            self._add_card_quality(card, &mut p9_quality);
        }
        // 3. Retention.
        let mut signals = zeroed();
        for c in constants::CARD_COLORS {
            if p1_quality[*c] > 0.0 {
                let retention = p9_quality[*c] / p1_quality[*c];
                // If > 30% of the quality wheeled, that's a strong signal.
                if retention > 0.3 {
                    signals[*c] = retention * 20.0; // scale to match normal signal scores
                }
            }
        }
        signals
    }

    fn _add_card_quality(&self, card: &Card, bucket: &mut IndexMap<String, f64>) {
        let wr = card
            .deck_colors
            .get(constants::FILTER_OPTION_ALL_DECKS)
            .and_then(|s| s.gihwr)
            .unwrap_or(0.0);
        if wr > self.baseline_wr {
            self._distribute_score(card, wr - self.baseline_wr, bucket);
        }
    }

    fn _distribute_score(&self, card: &Card, score: f64, bucket: &mut IndexMap<String, f64>) {
        let mut card_colors: Vec<String> = card.colors.clone();
        // Python checks that the key exists; an empty cost yields no colors.
        if card_colors.is_empty() {
            card_colors = get_card_colors(&card.mana_cost).into_keys().collect();
        }
        for color in &card_colors {
            if let Some(v) = bucket.get_mut(color) {
                *v += score;
            }
        }
    }
}
