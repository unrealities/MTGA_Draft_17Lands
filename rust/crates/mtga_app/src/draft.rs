//! Where the draft comes from.
//!
//! The UI only sees a [`DraftSnapshot`] (arena or dataset ids, no card data), so
//! the log scanner can implement [`DraftSource`] later without touching the UI
//! or the data layer. [`DemoDraft`] is the stand-in: it deals random packs from
//! a dataset and lets the user take picks.

/// Where the draft stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DraftStatus {
    /// No draft seen yet (Python: "Waiting for draft...").
    #[default]
    Waiting,
    Drafting,
    Complete,
}

/// Everything the UI needs to show the current pick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftSnapshot {
    pub status: DraftStatus,
    /// Event name as the log gives it, e.g. `PremierDraft`.
    pub event: String,
    /// 1-based; 0 while waiting (Python's `pk`).
    pub pack_number: i64,
    /// 1-based pick inside the pack (Python's `pi`).
    pub pick_number: i64,
    /// Ids of the cards in the current pack, as the dataset keys them.
    pub pack: Vec<String>,
    /// Ids of the cards picked so far, one entry per copy.
    pub pool: Vec<String>,
}

/// A producer of draft snapshots. The UI polls it once per frame.
pub trait DraftSource {
    /// A new snapshot when something changed since the last call.
    fn poll(&mut self) -> Option<DraftSnapshot>;

    /// Short description for the status bar, e.g. `Demo draft` or the log path.
    fn describe(&self) -> String;

    /// Take `card_id` from the current pack. Only the demo can do this; a log
    /// source reports picks, it does not make them.
    fn pick(&mut self, _card_id: &str) -> bool {
        false
    }

    /// Whether [`DraftSource::pick`] and [`DraftSource::restart`] do anything.
    fn interactive(&self) -> bool {
        false
    }

    /// Start a new draft (demo only).
    fn restart(&mut self) {}
}

/// The source used when no log scanner is plugged in and no demo was asked for.
#[derive(Debug, Default)]
pub struct WaitingSource {
    sent: bool,
}

impl DraftSource for WaitingSource {
    fn poll(&mut self) -> Option<DraftSnapshot> {
        if self.sent {
            return None;
        }
        self.sent = true;
        Some(DraftSnapshot::default())
    }

    fn describe(&self) -> String {
        "No draft source".to_string()
    }
}

/// SplitMix64: enough randomness for dealing demo packs, no dependency.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`n > 0`); the modulo bias is irrelevant here.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// Cards in a pack at its first pick.
pub const PACK_SIZE: usize = 14;
/// Packs in a draft.
pub const PACKS: i64 = 3;

/// A random draft over a list of candidate ids.
#[derive(Debug)]
pub struct DemoDraft {
    candidates: Vec<String>,
    rng: Rng,
    event: String,
    start_pool: usize,
    snapshot: DraftSnapshot,
    dirty: bool,
}

impl DemoDraft {
    /// Deal a draft that starts with `start_pool` cards already picked
    /// (clamped to a full draft). `candidates` are the ids to draw from.
    pub fn new(candidates: Vec<String>, event: &str, start_pool: usize, seed: u64) -> Self {
        let mut demo = Self {
            candidates,
            rng: Rng::new(seed),
            event: event.to_string(),
            start_pool,
            snapshot: DraftSnapshot::default(),
            dirty: true,
        };
        demo.restart();
        demo
    }

    fn deal(&mut self, count: usize, avoid: &[String]) -> Vec<String> {
        let mut chosen: Vec<String> = Vec::with_capacity(count);
        let wanted = count.min(self.candidates.len().saturating_sub(avoid.len()));
        while chosen.len() < wanted {
            let id = &self.candidates[self.rng.below(self.candidates.len())];
            if !chosen.contains(id) && !avoid.contains(id) {
                chosen.push(id.clone());
            }
        }
        chosen
    }

    fn set_position(&mut self, picks_made: usize, pool: Vec<String>) {
        let per_pack = PACK_SIZE;
        let total = per_pack * PACKS as usize;
        if picks_made >= total {
            self.snapshot = DraftSnapshot {
                status: DraftStatus::Complete,
                event: self.event.clone(),
                pack_number: PACKS,
                pick_number: per_pack as i64,
                pack: Vec::new(),
                pool,
            };
        } else {
            let pick_index = picks_made % per_pack;
            let pack = self.deal(per_pack - pick_index, &pool);
            self.snapshot = DraftSnapshot {
                status: DraftStatus::Drafting,
                event: self.event.clone(),
                pack_number: (picks_made / per_pack) as i64 + 1,
                pick_number: pick_index as i64 + 1,
                pack,
                pool,
            };
        }
        self.dirty = true;
    }
}

impl DraftSource for DemoDraft {
    fn poll(&mut self) -> Option<DraftSnapshot> {
        if std::mem::take(&mut self.dirty) {
            Some(self.snapshot.clone())
        } else {
            None
        }
    }

    fn describe(&self) -> String {
        "Demo draft (random packs)".to_string()
    }

    fn pick(&mut self, card_id: &str) -> bool {
        if self.snapshot.status != DraftStatus::Drafting
            || !self.snapshot.pack.iter().any(|id| id == card_id)
        {
            return false;
        }
        let mut pool = self.snapshot.pool.clone();
        pool.push(card_id.to_string());
        let picks_made = pool.len();
        self.set_position(picks_made, pool);
        true
    }

    fn interactive(&self) -> bool {
        true
    }

    fn restart(&mut self) {
        let start = self.start_pool.min(PACK_SIZE * PACKS as usize);
        let pool = self.deal(start, &[]);
        self.set_position(start, pool);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| i.to_string()).collect()
    }

    fn unique(ids: &[String]) -> bool {
        let mut sorted = ids.to_vec();
        sorted.sort();
        sorted.dedup();
        sorted.len() == ids.len()
    }

    #[test]
    fn rng_is_deterministic_per_seed() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        assert_eq!(a.next_u64(), b.next_u64());
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }

    #[test]
    fn demo_starts_with_pool_and_matching_pack() {
        let mut demo = DemoDraft::new(ids(300), "PremierDraft", 6, 42);
        let snap = demo.poll().unwrap();
        assert_eq!(snap.status, DraftStatus::Drafting);
        assert_eq!((snap.pack_number, snap.pick_number), (1, 7));
        assert_eq!(snap.pool.len(), 6);
        assert_eq!(snap.pack.len(), PACK_SIZE - 6);
        assert!(unique(&snap.pack));
        assert!(snap.pack.iter().all(|id| !snap.pool.contains(id)));
        assert!(demo.poll().is_none(), "no change, no snapshot");
    }

    #[test]
    fn picking_moves_the_card_and_advances() {
        let mut demo = DemoDraft::new(ids(300), "PremierDraft", 0, 1);
        let snap = demo.poll().unwrap();
        assert_eq!(snap.pack.len(), PACK_SIZE);
        let taken = snap.pack[3].clone();
        assert!(demo.pick(&taken));
        let next = demo.poll().unwrap();
        assert_eq!(next.pool, vec![taken.clone()]);
        assert_eq!(next.pick_number, 2);
        assert_eq!(next.pack.len(), PACK_SIZE - 1);
        assert!(!next.pack.contains(&taken));
        assert!(!demo.pick("not in the pack"));
    }

    #[test]
    fn a_full_draft_ends_complete() {
        let mut demo = DemoDraft::new(ids(300), "PremierDraft", 0, 3);
        let mut seen_pack_two = false;
        while let Some(snap) = demo.poll() {
            seen_pack_two |= snap.pack_number == 2;
            match snap.status {
                DraftStatus::Drafting => assert!(demo.pick(&snap.pack[0])),
                _ => {
                    assert_eq!(snap.pool.len(), PACK_SIZE * PACKS as usize);
                    assert!(unique(&snap.pool));
                    break;
                }
            }
        }
        assert!(seen_pack_two);
        assert!(!demo.pick("0"));
    }

    #[test]
    fn small_candidate_lists_do_not_hang() {
        let mut demo = DemoDraft::new(ids(5), "PremierDraft", 2, 9);
        let snap = demo.poll().unwrap();
        assert_eq!(snap.pool.len(), 2);
        assert_eq!(snap.pack.len(), 3);
    }

    #[test]
    fn restart_deals_a_new_draft() {
        let mut demo = DemoDraft::new(ids(300), "PremierDraft", 4, 5);
        demo.poll();
        demo.restart();
        let snap = demo.poll().unwrap();
        assert_eq!(snap.pool.len(), 4);
    }

    #[test]
    fn waiting_source_reports_once() {
        let mut source = WaitingSource::default();
        assert_eq!(source.poll().unwrap().status, DraftStatus::Waiting);
        assert!(source.poll().is_none());
        assert!(!source.interactive());
    }
}
