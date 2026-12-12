//! The data layer: a loaded dataset, its set metrics, and the advisor run on a
//! [`DraftSnapshot`]. No UI types in here, so it is testable without a window.

use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use mtga_core::advisor::engine::{DraftAdvisor, PoolMetrics};
use mtga_core::advisor::schema::Recommendation;
use mtga_core::card::Card;
use mtga_core::constants;
use mtga_core::dataset::Dataset;
use mtga_core::set_metrics::SetMetrics;
use mtga_core::utils::FileIntegrity;

use crate::draft::DraftSnapshot;

/// Archetype key of the all-players stats.
pub const ALL_DECKS: &str = "All Decks";
/// Highest mana value that gets its own bar in the curve; more is lumped in.
pub const CURVE_MAX: usize = 7;

/// The 17Lands numbers of one card in one archetype.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CardStats {
    pub gihwr: Option<f64>,
    pub ohwr: Option<f64>,
    pub iwd: Option<f64>,
    pub alsa: Option<f64>,
    pub ata: Option<f64>,
    pub samples: Option<f64>,
}

impl CardStats {
    /// Stats for `archetype`; a zero win rate counts as "no data", as the
    /// Python tables show it.
    pub fn of(card: &Card, archetype: &str) -> Option<Self> {
        let s = card.stats(archetype)?;
        let positive = |v: Option<f64>| v.filter(|v| *v != 0.0);
        Some(Self {
            gihwr: positive(s.gihwr),
            ohwr: positive(s.ohwr),
            iwd: s.iwd,
            alsa: s.alsa,
            ata: s.ata,
            samples: s.samples,
        })
    }
}

/// One line of the pack table.
#[derive(Debug, Clone)]
pub struct PackRow {
    pub id: String,
    pub card: Arc<Card>,
    pub rec: Recommendation,
    /// All players.
    pub all: CardStats,
    /// In the pool's main archetype, when the card has data there.
    pub lane: Option<CardStats>,
}

/// A distinct card in the pool and how many copies.
#[derive(Debug, Clone)]
pub struct PoolEntry {
    pub card: Arc<Card>,
    pub count: usize,
}

/// Everything the UI shows for one snapshot.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    /// Best recommendation first.
    pub rows: Vec<PackRow>,
    /// By mana value, then name.
    pub pool: Vec<PoolEntry>,
    pub pool_size: usize,
    pub main_colors: Vec<String>,
    pub main_archetype: String,
    pub color_counts: IndexMap<String, i64>,
    pub pool_metrics: PoolMetrics,
    /// Non-land cards by mana value; the last bucket is `CURVE_MAX` and up.
    pub curve: [usize; CURVE_MAX + 1],
    /// Pack ids the dataset did not know (dropped from `rows`).
    pub unknown_ids: usize,
}

/// A dataset plus the metrics derived from it.
pub struct Session {
    dataset: Dataset,
    metrics: SetMetrics,
}

impl Session {
    pub fn metrics(&self) -> &SetMetrics {
        &self.metrics
    }

    /// Load a dataset file and compute its set metrics.
    pub fn load(path: &Path) -> Result<Self, String> {
        let mut dataset = Dataset::detached(false, None);
        match dataset.open_file(path) {
            Ok(FileIntegrity::Valid) => {}
            Ok(other) => return Err(format!("{}: {other:?}", path.display())),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        }
        let metrics = SetMetrics::new(Some(&dataset), 2);
        Ok(Self { dataset, metrics })
    }

    /// Ids a demo draft may deal: named, primary-face, non-basic cards.
    pub fn draftable_ids(&self) -> Vec<String> {
        self.dataset
            .get_card_ratings()
            .iter()
            .filter(|(_, card)| {
                let name = card.name_or_empty();
                !name.is_empty()
                    && card.isprimarycard != Some(0)
                    && !constants::BASIC_LANDS.contains(&name)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Resolve the snapshot's ids and run the advisor over the pack.
    pub fn analyze(
        &mut self,
        snapshot: &DraftSnapshot,
        cards_per_pick: i64,
        players: i64,
    ) -> Analysis {
        let pool_cards: Vec<Card> = self
            .dataset
            .get_data_by_id(&snapshot.pool)
            .iter()
            .map(|c| Card::clone(c))
            .collect();
        let advisor = DraftAdvisor::new(&self.metrics, pool_cards);

        let mut pack_ids = Vec::with_capacity(snapshot.pack.len());
        let mut pack_cards: Vec<Card> = Vec::with_capacity(snapshot.pack.len());
        let mut by_name: IndexMap<String, (String, Arc<Card>)> = IndexMap::new();
        for id in &snapshot.pack {
            if let Some(card) = self.dataset.get_data_by_id(std::slice::from_ref(id)).pop() {
                pack_ids.push(id.clone());
                pack_cards.push(Card::clone(&card));
                by_name.insert(card.name_or_empty().to_string(), (id.clone(), card));
            }
        }
        let unknown_ids = snapshot.pack.len() - pack_ids.len();

        let recs = advisor.evaluate_pack(
            &pack_cards,
            snapshot.pick_number,
            snapshot.pack_number,
            cards_per_pick,
            players,
        );
        let archetype = advisor.main_archetype.as_str();
        let rows = recs
            .into_iter()
            .filter_map(|rec| {
                let (id, card) = by_name.get(&rec.card_name)?.clone();
                let all = CardStats::of(&card, ALL_DECKS).unwrap_or_default();
                let lane = (archetype != ALL_DECKS)
                    .then(|| CardStats::of(&card, archetype))
                    .flatten()
                    .filter(|s| s.gihwr.is_some());
                Some(PackRow {
                    id,
                    card,
                    rec,
                    all,
                    lane,
                })
            })
            .collect();

        let (pool, curve) = summarize_pool(&advisor.pool);
        Analysis {
            rows,
            pool,
            pool_size: advisor.pool.len(),
            main_colors: advisor.main_colors.clone(),
            main_archetype: advisor.main_archetype.clone(),
            color_counts: advisor.color_counts.clone(),
            pool_metrics: advisor.pool_metrics,
            curve,
            unknown_ids,
        }
    }
}

fn summarize_pool(cards: &[Card]) -> (Vec<PoolEntry>, [usize; CURVE_MAX + 1]) {
    let mut by_name: IndexMap<String, PoolEntry> = IndexMap::new();
    let mut curve = [0; CURVE_MAX + 1];
    for card in cards {
        by_name
            .entry(card.name_or_empty().to_string())
            .and_modify(|e| e.count += 1)
            .or_insert_with(|| PoolEntry {
                card: Arc::new(card.clone()),
                count: 1,
            });
        if !card.types.iter().any(|t| t == "Land") {
            curve[(card.cmc.max(0.0) as usize).min(CURVE_MAX)] += 1;
        }
    }
    let mut pool: Vec<PoolEntry> = by_name.into_values().collect();
    pool.sort_by(|a, b| {
        a.card
            .cmc
            .total_cmp(&b.card.cmc)
            .then_with(|| a.card.name_or_empty().cmp(b.card.name_or_empty()))
    });
    (pool, curve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::{DemoDraft, DraftSource, DraftStatus};
    use std::fs;
    use std::path::PathBuf;

    /// A tiny dataset in the shape of the 17Lands files.
    fn write_dataset(dir: &Path) -> PathBuf {
        let mut cards = serde_json::Map::new();
        for i in 0..20 {
            let color = ["W", "U", "B", "R", "G"][i % 5];
            let wr = 50.0 + i as f64;
            cards.insert(
                (1000 + i).to_string(),
                serde_json::json!({
                    "name": format!("Card {i}"),
                    "cmc": (i % 6) + 1,
                    "mana_cost": format!("{{1}}{{{color}}}"),
                    "types": ["Creature"],
                    "rarity": "common",
                    "image": [],
                    "colors": [color],
                    "set": "TST",
                    "deck_colors": {
                        "All Decks": {"gihwr": wr, "ohwr": wr - 1.0, "iwd": 2.0, "alsa": 4.0,
                                       "ata": 5.0, "samples": 1000},
                    },
                }),
            );
        }
        cards.insert(
            "9".into(),
            serde_json::json!({"name": "Plains", "types": ["Land", "Basic"], "colors": [],
                "deck_colors": {"All Decks": {"gihwr": 0.0}}}),
        );
        let doc =
            serde_json::json!({"meta": {"version": 3}, "color_ratings": {}, "card_ratings": cards});
        let path = dir.join("TST_PremierDraft_All_Data.json");
        fs::write(&path, doc.to_string()).unwrap();
        path
    }

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::load(&write_dataset(dir.path())).unwrap();
        (dir, session)
    }

    #[test]
    fn load_reports_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Session::load(&dir.path().join("nope_Data.json")).is_err());
    }

    #[test]
    fn draftable_ids_skip_basic_lands() {
        let (_dir, session) = session();
        let ids = session.draftable_ids();
        assert_eq!(ids.len(), 20);
        assert!(!ids.contains(&"9".to_string()));
    }

    #[test]
    fn analyze_scores_the_pack_best_first() {
        let (_dir, mut session) = session();
        let snapshot = DraftSnapshot {
            status: DraftStatus::Drafting,
            pack_number: 1,
            pick_number: 1,
            pack: ["1000", "1010", "1019", "1005"].map(String::from).to_vec(),
            ..DraftSnapshot::default()
        };
        let analysis = session.analyze(&snapshot, 1, 8);
        assert_eq!(analysis.rows.len(), 4);
        assert_eq!(analysis.rows[0].id, "1019", "highest win rate first");
        assert!(
            analysis
                .rows
                .windows(2)
                .all(|w| w[0].rec.contextual_score >= w[1].rec.contextual_score)
        );
        assert_eq!(analysis.rows[0].all.gihwr, Some(69.0));
        assert_eq!(analysis.rows[0].all.samples, Some(1000.0));
        assert!(analysis.rows[0].lane.is_none());
        assert_eq!(analysis.pool_size, 0);
    }

    #[test]
    fn unknown_ids_are_counted_not_shown() {
        let (_dir, mut session) = session();
        let snapshot = DraftSnapshot {
            status: DraftStatus::Drafting,
            pack_number: 1,
            pick_number: 1,
            pack: ["1000", "424242"].map(String::from).to_vec(),
            ..DraftSnapshot::default()
        };
        let analysis = session.analyze(&snapshot, 1, 8);
        assert_eq!(analysis.rows.len(), 1);
        assert_eq!(analysis.unknown_ids, 1);
    }

    #[test]
    fn pool_is_grouped_and_feeds_the_advisor() {
        let (_dir, mut session) = session();
        let snapshot = DraftSnapshot {
            status: DraftStatus::Drafting,
            pack_number: 1,
            pick_number: 5,
            pack: vec!["1001".into()],
            pool: ["1000", "1000", "1005", "1010", "1015", "1002"]
                .map(String::from)
                .to_vec(),
            ..DraftSnapshot::default()
        };
        let analysis = session.analyze(&snapshot, 1, 8);
        assert_eq!(analysis.pool_size, 6);
        assert_eq!(analysis.pool.len(), 5);
        let doubled = analysis.pool.iter().find(|e| e.count == 2).unwrap();
        assert_eq!(doubled.card.name_or_empty(), "Card 0");
        assert_eq!(analysis.curve.iter().sum::<usize>(), 6);
        assert!(
            analysis
                .pool
                .windows(2)
                .all(|w| w[0].card.cmc <= w[1].card.cmc)
        );
        assert!(analysis.color_counts.values().any(|n| *n > 0));
    }

    #[test]
    fn demo_snapshots_analyze_end_to_end() {
        let (_dir, mut session) = session();
        let mut demo = DemoDraft::new(session.draftable_ids(), "PremierDraft", 3, 11);
        let snap = demo.poll().unwrap();
        let analysis = session.analyze(&snap, 1, 8);
        assert_eq!(analysis.rows.len(), snap.pack.len());
        assert_eq!(analysis.pool_size, 3);
    }
}
