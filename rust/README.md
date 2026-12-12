# Rust port of the MTGA Draft Tool

Work in progress. The Python app in `src/` stays the working app until the port
replaces it; don't change `src/` or `tests/` from here. Targets: Linux/Sway
first, macOS second, no Windows.

```sh
cd rust
cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

## Layout

- `crates/mtga_core`: library with the ported logic (no UI, no I/O beyond what a
  module's Python original does).
- `crates/mtga_core/src/lib.rs` declares every module, including empty stubs
  (`//! Port of src/<name>.py — TODO`) for modules not ported yet. Fill in the
  stub; you shouldn't need to edit `lib.rs`.

## Conventions

- **One Rust module per Python module**: `src/mana_cost.py` becomes
  `mtga_core::mana_cost`; `src/advisor/schema.py` becomes
  `mtga_core::advisor::schema`.
- **Keep Python names**, in snake_case (functions, constants keep their
  `SCREAMING_CASE`). Same argument order. Only rename when Rust forces it.
- **Port behaviour exactly**, edge cases included (missing keys, empty strings,
  `None`, tie-breaking order, rounding). When you must deviate, say so in the
  module's `//!` doc comment.
- **Port the tests.** For each module, grep `tests/` for its name and port the
  relevant cases into a `#[cfg(test)] mod tests` in the same file or into
  `crates/mtga_core/tests/`. Name each test after the Python one or cite it in a
  comment. Add edge-case tests where the Python has no coverage.
- **Done** means `cargo test`, `cargo clippy --all-targets -- -D warnings` and
  `cargo fmt --check` all pass.
- Keep dependencies minimal. Current ones: `serde`, `serde_json`
  (`preserve_order`), `indexmap`, `regex`, `thiserror`. Add one only when it is
  clearly needed.
- Commits follow the repo `AGENTS.md` (Blaise's identity, signed, no AI
  attribution).

## Cards

Python passes cards around as dicts. Rust uses `mtga_core::card::Card`, a typed
struct that deserializes the same JSON (`card_ratings` entries of
`Sets/*_Data.json`, plus runtime fields like `count` and `text`).

- Fields that Python reads with `card.get(key, default)` are plain fields with
  that default (`null` counts as missing). Fields where "missing" differs from
  the default are `Option`s: `name`, `oracle_text`, `text`, `count`. Use the
  helpers `name_or_empty()`, `count_or_one()` and `rules_text()` instead of
  re-implementing the `get` calls.
- `colors`, `types`, `tags`... stay `Vec<String>`, as stored. `card::Color` is a
  typed WUBRG enum for new code (`Card::color_set()`).
- `deck_colors` is an `IndexMap<String, DeckColorStats>` (file order kept); the
  stats are `Option<f64>`.
- Unknown JSON fields land in `Card::extra` and are written back on serialize,
  so new data fields never break loading.
- `card::SetFile` loads a whole dataset file. To check the loader against real
  data: `MTGA_SETS_DIR=<copy of Sets> cargo test --test real_data -- --ignored`.

## Status

Ported: `constants`, `mana_cost`, `card_utils`, `advisor::schema` (plus the
`card` model), `file_extractor` (with the Arena database `CardSource`),
`scryfall_tagger` and `ui_progress`. Stubs: `signals`, `set_metrics`, `tier_list`, `dataset_manifest`,
`dataset_selection`, `limited_sets`, `configuration`, `notifications`, `utils`,
`logger`. Not started: log scanner, `file_extractor`, dataset, 17Lands client,
advisor engine/deck builder/simulator. A minimal UI demo scaffold is available; see below.

## UI demo

`crates/mtga_app` is a native `egui`/`eframe` desktop scaffold for Linux
Wayland (with X11 fallback) and macOS. It stays offline and does not read or
write the Python app's data directory unless a later live-source integration
explicitly opts in. Start the interactive demo only with an explicit local
17Lands dataset:

```sh
cargo run -p mtga_app -- --demo /path/to/SETS/BLB_PremierDraft_All_Data.json --seed 7
```

The demo deals deterministic random packs, evaluates them through `mtga_core`,
and supports selecting or double-clicking a card to take it. Without `--demo`
or `--sets-dir`, it starts in a waiting state for the future log scanner.
Card-image fetching is likewise deferred until an explicitly loaded dataset
shows a card preview; its disposable cache is under the system temporary
folder.

## Python/Rust log-replay parity

`tools/compare_log_replay.py` incrementally appends public
`tests/test_log_scanner_data.py` fixture entries to independent scratch logs,
then compares the Python and Rust scanner after every poll.  It isolates both
state folders and `HOME`; it never opens a user's Arena log or app state.

```sh
cd rust
../.venv/bin/python tools/compare_log_replay.py \
  OTJ_PREMIER_DRAFT_ENTRIES_2024_5_7 \
  OTJ_QUICK_DRAFT_ENTRIES
```

The Python process talks to `crates/mtga_core/examples/log_replay.rs` over
newline-delimited JSON.  Add any fixture constant from
`tests/test_log_scanner_data.py` as an argument.  The comparison covers event
and position, current pack IDs, picked-card slots, pool, draft ID, and the
history snapshot after each chunk.  The Rust-only smoke fixture is
`cargo test -p mtga_core --test log_scanner_replay`.
