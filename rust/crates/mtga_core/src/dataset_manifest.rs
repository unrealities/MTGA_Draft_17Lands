//! Port of `src/dataset_manifest.py`.
//!
//! Checks the dataset manifest the publisher serves before the client trusts
//! it: every key must be a plain basename, its filename must be
//! `<key>_Data.json.gz`, and its hash must be a SHA-256 hex digest. Nothing
//! here touches the network; the downloader in `dataset_updater` parses the
//! response and calls [`validate_manifest`].
//!
//! Deviations from Python: none in behaviour. Python raises `ValueError`; here
//! the same checks return [`ManifestError`] with the same message text. The
//! manifest is taken by value and handed back on success, as Python returns it.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use thiserror::Error;

/// Why a manifest was rejected. Messages match the Python `ValueError` texts.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ManifestError {
    #[error("Manifest must contain a datasets object")]
    MissingDatasets,
    #[error("Invalid dataset key")]
    InvalidKey,
    #[error("Invalid dataset filename for {0}")]
    InvalidFilename(String),
    #[error("Invalid SHA-256 checksum for {0}")]
    InvalidChecksum(String),
}

/// A single basename only: no separators, drive letters, URL escapes or dots.
static KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9 _-]{0,180}$").unwrap());

static SHA256_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{64}$").unwrap());

/// Python: `validate_manifest(manifest)`. Returns the manifest unchanged when
/// it passes. Keys are checked in file order and the first failure wins.
pub fn validate_manifest(manifest: Value) -> Result<Value, ManifestError> {
    let datasets = manifest
        .as_object()
        .and_then(|root| root.get("datasets"))
        .and_then(Value::as_object)
        .ok_or(ManifestError::MissingDatasets)?;

    for (key, info) in datasets {
        if !KEY_RE.is_match(key) {
            return Err(ManifestError::InvalidKey);
        }

        let expected_filename = format!("{key}_Data.json.gz");
        let filename_ok = info
            .get("filename")
            .and_then(Value::as_str)
            .is_some_and(|filename| filename == expected_filename);
        if !filename_ok {
            return Err(ManifestError::InvalidFilename(key.clone()));
        }

        let hash_ok = info
            .get("hash")
            .and_then(Value::as_str)
            .is_some_and(|hash| SHA256_RE.is_match(hash));
        if !hash_ok {
            return Err(ManifestError::InvalidChecksum(key.clone()));
        }
    }

    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789ABCDEF";

    fn entry(key: &str) -> Value {
        json!({ "filename": format!("{key}_Data.json.gz"), "hash": HASH })
    }

    fn manifest(keys: &[&str]) -> Value {
        let datasets: serde_json::Map<String, Value> =
            keys.iter().map(|k| (k.to_string(), entry(k))).collect();
        json!({ "datasets": datasets })
    }

    #[test]
    fn accepts_a_valid_manifest_and_returns_it_unchanged() {
        let input = manifest(&["MH3 PremierDraft", "OTJ_Top-2"]);
        assert_eq!(validate_manifest(input.clone()), Ok(input));
    }

    #[test]
    fn accepts_an_empty_datasets_object() {
        let input = json!({ "datasets": {} });
        assert_eq!(validate_manifest(input.clone()), Ok(input));
    }

    #[test]
    fn rejects_a_root_without_a_datasets_object() {
        for bad in [
            json!([]),
            json!("datasets"),
            json!({}),
            json!({ "datasets": [] }),
            json!({ "datasets": null }),
            json!({ "datasets": "x" }),
        ] {
            assert_eq!(
                validate_manifest(bad.clone()),
                Err(ManifestError::MissingDatasets),
                "{bad}"
            );
        }
    }

    #[test]
    fn rejects_keys_that_are_not_plain_basenames() {
        for key in [
            "../evil", "a/b", "a\\b", "C:x", "a.b", "%2e%2e", "", " lead", "tab\tkey", "naïve",
        ] {
            let input = json!({ "datasets": { key: entry("x") } });
            assert_eq!(
                validate_manifest(input),
                Err(ManifestError::InvalidKey),
                "key {key:?}"
            );
        }
    }

    #[test]
    fn key_length_limit_is_181_characters() {
        let longest = "a".repeat(181);
        assert!(validate_manifest(manifest(&[&longest])).is_ok());
        let too_long = "a".repeat(182);
        assert_eq!(
            validate_manifest(json!({ "datasets": { too_long.clone(): entry(&too_long) } })),
            Err(ManifestError::InvalidKey)
        );
    }

    #[test]
    fn rejects_a_filename_that_does_not_match_the_key() {
        let cases = [
            json!({ "filename": "other_Data.json.gz", "hash": HASH }),
            json!({ "filename": "MH3_Data.json", "hash": HASH }),
            json!({ "filename": "mh3_Data.json.gz", "hash": HASH }),
            json!({ "hash": HASH }),
            json!({ "filename": 7, "hash": HASH }),
            json!("MH3_Data.json.gz"),
        ];
        for info in cases {
            let input = json!({ "datasets": { "MH3": info } });
            assert_eq!(
                validate_manifest(input),
                Err(ManifestError::InvalidFilename("MH3".into()))
            );
        }
    }

    #[test]
    fn rejects_a_checksum_that_is_not_sha256_hex() {
        let bad_hashes = [
            json!("abc"),
            json!("g".repeat(64)),
            json!("0".repeat(63)),
            json!("0".repeat(65)),
            json!(format!("{}\n", "0".repeat(64))),
            json!(null),
            json!(42),
        ];
        for hash in bad_hashes {
            let info = json!({ "filename": "MH3_Data.json.gz", "hash": hash });
            assert_eq!(
                validate_manifest(json!({ "datasets": { "MH3": info } })),
                Err(ManifestError::InvalidChecksum("MH3".into()))
            );
        }
        let missing = json!({ "filename": "MH3_Data.json.gz" });
        assert_eq!(
            validate_manifest(json!({ "datasets": { "MH3": missing } })),
            Err(ManifestError::InvalidChecksum("MH3".into()))
        );
    }

    #[test]
    fn non_object_entry_fails_on_filename_like_python() {
        let input = json!({ "datasets": { "MH3": "MH3_Data.json.gz" } });
        assert_eq!(
            validate_manifest(input).unwrap_err().to_string(),
            "Invalid dataset filename for MH3"
        );
    }

    #[test]
    fn reports_the_first_bad_entry_in_file_order() {
        let input = json!({ "datasets": {
            "ZZZ": entry("ZZZ"),
            "AAA": { "filename": "AAA_Data.json.gz", "hash": "nope" },
            "BBB": { "filename": "wrong", "hash": HASH },
        }});
        assert_eq!(
            validate_manifest(input),
            Err(ManifestError::InvalidChecksum("AAA".into()))
        );
    }

    #[test]
    fn messages_match_the_python_value_errors() {
        assert_eq!(
            ManifestError::MissingDatasets.to_string(),
            "Manifest must contain a datasets object"
        );
        assert_eq!(ManifestError::InvalidKey.to_string(), "Invalid dataset key");
        assert_eq!(
            ManifestError::InvalidChecksum("OTJ".into()).to_string(),
            "Invalid SHA-256 checksum for OTJ"
        );
    }
}
