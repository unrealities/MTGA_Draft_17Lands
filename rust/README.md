# Rust port of the MTGA Draft Tool

Work in progress. The Python app in `src/` stays the working app until the port
replaces it; don't change `src/` or `tests/` from here. Targets: Linux/Sway
first, macOS second, no Windows.

```sh
cd rust
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all --check
```

## Layout

- `crates/mtga_core`: library with the ported logic (no UI, no I/O beyond what a
  module's Python original does).
- `crates/mtga_app`: native `egui`/`eframe` desktop program. It reads logs and
  loads datasets off the UI thread.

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
- Keep dependencies minimal. Keep desktop dependencies out of `mtga_core`.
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

The core includes Arena log parsing and state recovery, Proton path and Arena
database discovery, dataset loading/selection/sync, the 17Lands client, pick
recommendations, and deck-scoring, construction and simulation primitives.
The desktop app can demonstrate a draft or show a live pack and picked pool with
a matching local dataset, and generate read-only deck suggestions. It is not a
drop-in replacement for the Python app:
the desktop does not yet wire in missing-card resolution from Arena's database,
dataset downloads, or deck and Sealed editing.

## Desktop demo

Without arguments the app starts offline, in a waiting state, and does not
read or write the Python app's data directory. Start the interactive demo with
an explicit local 17Lands dataset:

```sh
cargo run -p mtga_app -- --demo /path/to/BLB_PremierDraft_All_Data.json --seed 7
```

The demo deals deterministic random packs, rates them through the Rust advisor,
and supports selecting or double-clicking a card to take it. Card preview images
may be fetched on demand; their disposable cache is in the system temp directory.

### Read an Arena log

```sh
state=$(mktemp -d)
cargo run -p mtga_app -- --log /path/to/Player.log \
    --sets-dir /path/to/copied/Sets --state-dir "$state"
```

The app reads but never edits the Arena log. It chooses a local dataset by set
and format and does not substitute stats from a different format. Always use a
separate Rust state directory, not the Python app data directory. The window
reports picks; only Arena can make them.

### Compact overlay on Sway

Add `--overlay` to the live-log command for a read-only view of the current
pack and pool count. The window does not request global always-on-top behavior.
To make it float on Sway, add this rule to your Sway config if desired:

```sway
for_window [app_id="^mtga-draft-tool-overlay$"] floating enable, sticky enable
```

The rule only targets the compact Wayland window, not the main dashboard.
Floating and workspace behavior still need verification in a live Sway session.

### Check scanner replay parity

From the repository root, with the Python app's virtual environment:

```sh
.venv/bin/python rust/tools/compare_log_replay.py
```

This compares event, pack and pick, card IDs, pool, and recorded history after
every append. All public draft fixtures run by default, with split lines,
one-line and five-line batches, and the whole file. Pass specific fixture names
or use `--log /path/to/copied/Player.log --chunks 5` for a read-only input copy.
Each scanner writes to its own scratch folder. Do not commit personal logs.
