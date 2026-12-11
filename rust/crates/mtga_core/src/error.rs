//! Error type shared by the ported modules.

use thiserror::Error;

/// Errors from loading or parsing the app's data files.
#[derive(Debug, Error)]
pub enum CoreError {
    /// A JSON document could not be parsed into the expected shape.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}
