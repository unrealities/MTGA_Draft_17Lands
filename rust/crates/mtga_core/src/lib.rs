//! Core logic of the MTGA Draft Tool, ported module by module from the Python app.
//!
//! See `rust/README.md` for the porting conventions.

pub mod card;
pub mod card_logic;
pub mod card_utils;
pub mod constants;
pub mod dataset;
pub mod error;
pub mod mana_cost;

pub mod advisor {
    //! Port of the `src/advisor` package.
    pub mod deck_builder;
    pub mod deck_scorer;
    pub mod deck_value;
    pub mod engine;
    pub mod mana_base;
    pub mod schema;
    pub mod simulator;
}

// Stubs for the next batch of ports; each file only holds a TODO doc comment.
pub mod app_update;
pub mod configuration;
pub mod dataset_manifest;
pub mod dataset_selection;
pub mod dataset_updater;
pub mod file_extractor;
pub mod limited_sets;
pub mod log_scanner;
pub mod logger;
pub mod notifications;
pub mod paths;
pub mod scryfall_tagger;
pub mod sealed_logic;
pub mod set_metrics;
pub mod seventeenlands;
pub mod signals;
pub mod tier_list;
pub mod ui_progress;
pub mod utils;
