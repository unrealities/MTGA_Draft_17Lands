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
advisor engine/deck builder/simulator, UI.
