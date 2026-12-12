//! Pure notification policy from `src/notifications.py`.
//!
//! This module deliberately does not own dialogs, clocks/date formatting,
//! network access, thread spawning, logging, or persistence. Callers perform
//! those effects using the requests and decisions returned here. The current
//! date for a missing-dataset request is therefore supplied by the caller.

use std::path::Path;

use crate::{configuration::Configuration, constants};

/// The UI-independent values needed to open the dataset download window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingDatasetRequest {
    pub title: &'static str,
    pub message: String,
    pub draft_set: String,
    pub draft: String,
    /// ISO dates are supplied by the caller (today minus 90 days, today).
    pub start: String,
    pub end: String,
    pub user_group: &'static str,
    pub game_count: u32,
    pub color_ratings: Option<String>,
}

/// Creates the request shown when a draft has no local dataset. This only
/// describes the confirmation/download defaults; it never opens a dialog.
pub fn missing_dataset_request(
    set_code: &str,
    current_event_type: Option<&str>,
    full_set_name: Option<&str>,
    start: impl Into<String>,
    end: impl Into<String>,
) -> MissingDatasetRequest {
    let display_name = full_set_name
        .filter(|name| !name.is_empty())
        .unwrap_or(set_code);
    let event = current_event_type.unwrap_or("");
    let draft = current_event_type
        .filter(|event| !event.is_empty())
        .unwrap_or(constants::LIMITED_TYPE_STRING_DRAFT_PREMIER);
    MissingDatasetRequest {
        title: "Missing Dataset",
        message: format!(
            "No dataset found for {display_name} ({event}).\n\nWould you like to automatically download the 17Lands 'All Users' data for this event?"
        ),
        draft_set: set_code.to_owned(),
        draft: draft.to_owned(),
        start: start.into(),
        end: end.into(),
        user_group: "All",
        game_count: 0,
        color_ratings: None,
    }
}

/// Startup gating decisions from `check_for_updates`. `check_application`
/// currently always returns false; arena-log absence short-circuits dataset
/// checks while the method's result remains true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupDecision {
    pub should_check_arena_log: bool,
    pub should_check_datasets: bool,
    pub return_value: bool,
}

pub fn startup_decision(configuration: &Configuration) -> StartupDecision {
    let missing_log = configuration.settings.arena_log_location.is_empty();
    StartupDecision {
        should_check_arena_log: true,
        should_check_datasets: !missing_log,
        return_value: true,
    }
}

/// Python's `check_arena_log`: true when no log location is configured.
pub fn check_arena_log(configuration: &Configuration) -> bool {
    configuration.settings.arena_log_location.is_empty()
}

/// Whether startup should enqueue a silent dataset sync.
pub fn should_auto_sync(configuration: &Configuration) -> bool {
    let settings = &configuration.settings;
    settings.update_notifications_enabled
        && settings.auto_sync_datasets
        && !configuration.card_data.latest_dataset.is_empty()
}

/// Recheck immediately before doing the work, as `update_dataset` does after
/// its worker is queued.
pub fn should_run_auto_sync(configuration: &Configuration) -> bool {
    configuration.settings.auto_sync_datasets
}

/// Update typed config state with the basename of a dataset path. Returns true
/// only when the value changed; the caller decides whether/how to persist it.
pub fn update_latest_dataset(configuration: &mut Configuration, path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if configuration.card_data.latest_dataset == name {
        return false;
    }
    configuration.card_data.latest_dataset = name.to_owned();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_gating_short_circuits_when_log_missing() {
        let config = Configuration::default();
        assert_eq!(
            startup_decision(&config),
            StartupDecision {
                should_check_arena_log: true,
                should_check_datasets: false,
                return_value: true,
            }
        );
        assert!(check_arena_log(&config));
    }

    #[test]
    fn startup_gating_allows_dataset_check_with_log() {
        let mut config = Configuration::default();
        config.settings.arena_log_location = "/tmp/Player.log".into();
        assert!(startup_decision(&config).should_check_datasets);
        assert!(!check_arena_log(&config));
    }

    #[test]
    fn auto_sync_requires_notifications_sync_and_latest_dataset() {
        let mut config = Configuration::default();
        assert!(!should_auto_sync(&config));
        config.card_data.latest_dataset = "set.json".into();
        assert!(should_auto_sync(&config));
        config.settings.update_notifications_enabled = false;
        assert!(!should_auto_sync(&config));
        config.settings.update_notifications_enabled = true;
        config.settings.auto_sync_datasets = false;
        assert!(!should_auto_sync(&config));
        assert!(!should_run_auto_sync(&config));
    }

    #[test]
    fn missing_dataset_request_has_python_defaults() {
        let request =
            missing_dataset_request("OTJ", None, Some("Outlaws"), "2026-01-01", "2026-04-01");
        assert_eq!(request.title, "Missing Dataset");
        assert_eq!(request.draft_set, "OTJ");
        assert_eq!(request.draft, constants::LIMITED_TYPE_STRING_DRAFT_PREMIER);
        assert_eq!(request.start, "2026-01-01");
        assert_eq!(request.end, "2026-04-01");
        assert_eq!(request.user_group, "All");
        assert_eq!(request.game_count, 0);
        assert_eq!(request.color_ratings, None);
        assert!(request.message.contains("Outlaws ()"));
    }

    #[test]
    fn latest_dataset_uses_basename_and_reports_changes() {
        let mut config = Configuration::default();
        assert!(update_latest_dataset(
            &mut config,
            Path::new("/path/to/New_Dataset.json")
        ));
        assert_eq!(config.card_data.latest_dataset, "New_Dataset.json");
        assert!(!update_latest_dataset(
            &mut config,
            Path::new("/other/New_Dataset.json")
        ));
    }
}
