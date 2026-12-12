//! Machine-readable incremental replay driver for scanner parity checks.
//!
//! `python rust/tools/compare_log_replay.py` starts this program and sends
//! newline-delimited JSON chunks. It deliberately exposes only raw scanner
//! state, so unknown card ids never trigger network/database resolution.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use mtga_core::limited_sets::SetDictionary;
use mtga_core::log_scanner::{ArenaScanner, ScannerOptions};
use mtga_core::paths::Paths;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Chunk {
    append: String,
}

fn usage() -> ! {
    eprintln!(
        "usage: cargo run -p mtga_core --example log_replay -- <log> <state-dir> <sets.json> [sets-dir]"
    );
    std::process::exit(2);
}

fn snapshot(scanner: &ArenaScanner, started: bool, changed: bool) -> Value {
    let slot = if scanner.current_pick == 0 {
        None
    } else {
        Some((scanner.current_pick - 1).rem_euclid(scanner.number_of_players as i64) as usize)
    };
    let pack = slot
        .and_then(|index| scanner.pack_cards.get(index))
        .cloned()
        .unwrap_or_default();
    let (set, event) = scanner.retrieve_current_limited_event();
    json!({
        "start_changed": started,
        "data_changed": changed,
        "event": {"set": set, "label": event},
        "draft_type": scanner.draft_type,
        "players": scanner.number_of_players,
        "cards_per_pick": scanner.cards_per_pick(),
        "position": {"pack": scanner.current_pack, "pick": scanner.current_pick},
        "draft_id": scanner.current_draft_id,
        "pack": pack,
        "pool": scanner.taken_cards,
        "picked": scanner.picked_cards,
        "history": scanner.retrieve_draft_history(),
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let log = PathBuf::from(args.next().unwrap_or_else(|| usage()));
    let state_dir = PathBuf::from(args.next().unwrap_or_else(|| usage()));
    let sets_file = PathBuf::from(args.next().unwrap_or_else(|| usage()));
    let sets_location = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| state_dir.join("Sets"));
    if args.next().is_some() {
        usage();
    }

    fs::create_dir_all(&state_dir)?;
    fs::create_dir_all(&sets_location)?;
    // The driver owns only scratch logs. Never truncate a file supplied by
    // mistake (in particular, somebody's live Arena log).
    OpenOptions::new().write(true).create_new(true).open(&log)?;
    let sets: SetDictionary = serde_json::from_slice(&fs::read(sets_file)?)?;
    let paths = Paths::new(&state_dir, &state_dir);
    let mut scanner = ArenaScanner::new(
        &log,
        sets,
        &paths,
        ScannerOptions {
            sets_location: Some(sets_location),
            ..ScannerOptions::default()
        },
    );
    scanner.log_enable(false);

    for line in io::stdin().lock().lines() {
        let request: Chunk = serde_json::from_str(&line?)?;
        OpenOptions::new()
            .append(true)
            .open(&log)?
            .write_all(request.append.as_bytes())?;
        let started = scanner.draft_start_search();
        let changed = scanner.draft_data_search();
        println!(
            "{}",
            serde_json::to_string(&snapshot(&scanner, started, changed))?
        );
        io::stdout().flush()?;
    }
    Ok(())
}
