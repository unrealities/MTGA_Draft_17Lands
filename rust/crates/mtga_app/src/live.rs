//! Read-only Arena log input. The worker owns the scanner and coalesces updates,
//! so a large initial log scan or a slow frame cannot block the other side.
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use indexmap::IndexMap;
use mtga_core::constants::LIMITED_TYPE_UNKNOWN;
use mtga_core::dataset_selection::{EventSource, select_event_dataset};
use mtga_core::limited_sets::{SetDictionary, SetInfo};
use mtga_core::log_scanner::{ArenaScanner, ScannerOptions};
use mtga_core::paths::Paths;

use crate::catalog::DatasetFile;
use crate::draft::{DraftSnapshot, DraftStatus};

#[derive(Debug, Clone)]
pub struct Config {
    pub log: PathBuf,
    /// Must be separate from the Python app's state directory.
    pub state_paths: Paths,
    pub files: Vec<DatasetFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    pub snapshot: DraftSnapshot,
    pub dataset: Option<PathBuf>,
    pub players: i64,
    pub cards_per_pick: i64,
    pub note: Option<String>,
}

type Slot = Arc<Mutex<Option<Update>>>;

pub struct LiveDraft {
    updates: Slot,
    // On drop the disconnect wakes the worker, without joining it on the UI thread.
    _shutdown: mpsc::Sender<()>,
    pub log: PathBuf,
}

impl LiveDraft {
    pub fn spawn(config: Config, repaint: impl Fn() + Send + 'static) -> Self {
        let log = config.log.clone();
        let (shutdown, stop) = mpsc::channel();
        let updates: Slot = Arc::default();
        let worker_slot = Arc::clone(&updates);
        std::thread::spawn(move || {
            let mut source = LogReader::new(config);
            loop {
                if let Some(update) = source.poll() {
                    if let Ok(mut slot) = worker_slot.lock() {
                        *slot = Some(update);
                    }
                    repaint();
                }
                if !matches!(
                    stop.recv_timeout(Duration::from_millis(500)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        Self {
            updates,
            _shutdown: shutdown,
            log,
        }
    }

    pub fn poll(&self) -> Option<Update> {
        self.updates.lock().ok()?.take()
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    identity: (u64, u64),
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn read(path: &Path) -> std::io::Result<Self> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the log path is not a regular file",
            ));
        }
        Ok(Self {
            identity: (meta.dev(), meta.ino()),
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

struct LogReader {
    scanner: ArenaScanner,
    files: Vec<DatasetFile>,
    stamp: Option<Stamp>,
    last_error: Option<String>,
    last_update: Option<Update>,
}

impl LogReader {
    fn new(config: Config) -> Self {
        let mut sets = SetDictionary::default();
        for file in &config.files {
            sets.data
                .entry(file.set.clone())
                .or_insert_with(|| SetInfo {
                    set_code: file.set.clone(),
                    ..SetInfo::default()
                });
        }
        let scanner = ArenaScanner::new(
            config.log,
            sets,
            &config.state_paths,
            ScannerOptions::default(),
        );
        Self {
            scanner,
            files: config.files,
            stamp: None,
            last_error: None,
            last_update: None,
        }
    }

    fn poll(&mut self) -> Option<Update> {
        let stamp = match Stamp::read(&self.scanner.arena_file) {
            Ok(stamp) => stamp,
            Err(error) => {
                let note = format!("Waiting for Arena log: {error}");
                if self.last_error.as_ref() == Some(&note) {
                    return None;
                }
                self.last_error = Some(note.clone());
                return self.emit(Update {
                    note: Some(note),
                    ..Update::default()
                });
            }
        };
        let recovered = self.last_error.take().is_some();
        if !recovered && self.stamp.as_ref() == Some(&stamp) {
            return None;
        }
        if self
            .stamp
            .as_ref()
            .is_some_and(|previous| previous.identity != stamp.identity || stamp.len < previous.len)
        {
            self.scanner.clear_draft(true);
        }
        self.stamp = Some(stamp);
        self.scanner.draft_start_search();
        self.scanner.draft_data_search();
        self.emit(self.update())
    }

    fn emit(&mut self, update: Update) -> Option<Update> {
        if self.last_update.as_ref() == Some(&update) {
            return None;
        }
        self.last_update = Some(update.clone());
        Some(update)
    }

    fn update(&self) -> Update {
        let scanner = &self.scanner;
        let (pack_number, pick_number) = scanner.retrieve_current_pack_and_pick();
        let (set, event) = scanner.retrieve_current_limited_event();
        // Use exact pack/pick history, not the reused wheel slot. The slot can
        // contain an earlier pack if Arena confirms a pick before sending a pack.
        let pack = if (pack_number, pick_number)
            > (scanner.previous_picked_pack, scanner.current_picked_pick)
        {
            scanner
                .draft_history
                .iter()
                .rev()
                .find(|entry| entry.pack == pack_number && entry.pick == pick_number)
                .map_or_else(Vec::new, |entry| entry.cards.clone())
        } else {
            Vec::new()
        };
        let dataset = select_event_dataset(
            &AvailableDatasets(scanner, &self.files),
            None,
            None,
            None,
            "",
        )
        .map(PathBuf::from);
        let note = if !set.is_empty() && !event.is_empty() && dataset.is_none() {
            Some(format!("No matching local dataset for {set} ({event})"))
        } else {
            None
        };
        Update {
            snapshot: DraftSnapshot {
                status: if scanner.draft_type == LIMITED_TYPE_UNKNOWN {
                    DraftStatus::Waiting
                } else {
                    DraftStatus::Drafting
                },
                event: if set.is_empty() {
                    event
                } else {
                    format!("{set} · {event}")
                },
                pack_number,
                pick_number,
                pack,
                pool: scanner.taken_cards.clone(),
            },
            dataset,
            players: scanner.number_of_players as i64,
            cards_per_pick: scanner.cards_per_pick() as i64,
            note,
        }
    }
}

/// Use the shared format alias/selection rules, but read only the app's explicit
/// dataset catalog rather than storing a dataset index beside the Python app.
struct AvailableDatasets<'a>(&'a ArenaScanner, &'a [DatasetFile]);

impl EventSource for AvailableDatasets<'_> {
    fn current_limited_event(&self) -> (String, String) {
        self.0.retrieve_current_limited_event()
    }

    fn data_sources(&self) -> IndexMap<String, String> {
        self.1
            .iter()
            .map(|file| {
                let users = if file.users.is_empty() {
                    "All"
                } else {
                    &file.users
                };
                (
                    format!("[{}] {} ({users})", file.set, file.event),
                    file.path.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    fn draft_type(&self) -> i32 {
        self.0.draft_type
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;

    use super::*;

    #[test]
    fn tails_a_log_and_selects_only_the_matching_format() {
        let temp = tempfile::tempdir().unwrap();
        let log = temp.path().join("Player.log");
        let state = temp.path().join("rust-live");
        let files = ["QuickDraft", "PremierDraft"]
            .into_iter()
            .map(|event| DatasetFile {
                path: temp.path().join(format!("{event}.json")),
                set: "OTJ".into(),
                event: event.into(),
                users: "All".into(),
            })
            .collect();
        let mut reader = LogReader::new(Config {
            log: log.clone(),
            state_paths: Paths::new(&state, temp.path()),
            files,
        });
        assert!(reader.poll().unwrap().note.is_some());
        assert!(reader.poll().is_none());

        fs::write(
            &log,
            concat!(
                "[UnityCrossThreadLogger]==> Event_Join {\"id\":\"t1\",\"EventName\":\"PremierDraft_OTJ_20240416\"}\n",
                "[UnityCrossThreadLogger]Draft.Notify {\"draftId\":\"d1\",\"SelfPack\":1,\"SelfPick\":1,\"PackCards\":\"123,456\"}\n"
            ),
        )
        .unwrap();
        let update = reader.poll().unwrap();
        assert_eq!(update.dataset, Some(temp.path().join("PremierDraft.json")));
        assert_eq!(update.snapshot.status, DraftStatus::Drafting);
        assert_eq!(update.snapshot.pack, ["123", "456"]);
        assert!(reader.poll().is_none());

        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(
            file,
            r#"[UnityCrossThreadLogger]==> Event_PlayerDraftMakePick {{"DraftId":"d1","Pack":1,"Pick":1,"GrpId":123}}"#
        )
        .unwrap();
        let picked = reader.poll().unwrap().snapshot;
        assert_eq!(picked.pool, ["123"]);
        assert!(picked.pack.is_empty());
        writeln!(file, "other Arena output").unwrap();
        assert!(reader.poll().is_none());
        assert!(state.join("Temp/active_draft_state.json").is_file());

        // Same directory entry, new inode and a larger file: this is still
        // rotation, even though the scanner's size-only guard would miss it.
        let replacement = temp.path().join("replacement");
        fs::write(&replacement, "irrelevant\n".repeat(100)).unwrap();
        fs::rename(replacement, &log).unwrap();
        let update = reader.poll().unwrap();
        assert_eq!(update.snapshot.status, DraftStatus::Waiting);
        assert_eq!(update.dataset, None);
        assert!(update.snapshot.pool.is_empty());
    }
}
