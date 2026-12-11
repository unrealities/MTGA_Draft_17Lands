//! Typed card model.
//!
//! The Python app passes cards around as plain dicts (see
//! `docs/01-domain-models.md`). [`Card`] is the typed equivalent: it loads the
//! same JSON (the `card_ratings` entries of the dataset files, plus the fields
//! the app merges in at runtime such as `arena_ids`, `count` and `text`).
//!
//! Design rules, so a `Card` behaves like the dict it replaces:
//! - Every field is optional in the JSON. Where Python reads `card.get(key, d)`,
//!   the field defaults to `d` (`null` also becomes the default).
//! - Fields where "missing" differs from the default (`name`, `oracle_text`,
//!   `text`, `count`) are `Option`s.
//! - `colors`, `types` and the like stay `Vec<String>`, exactly as stored.
//!   Python code tests membership with `in "WUBRG"`, which is a substring test,
//!   so the ported helpers see the raw strings. Use [`Color`] for typed access.
//! - Unknown fields are kept in [`Card::extra`] and written back on serialize.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// A Magic color, in WUBRG order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Color {
    W,
    U,
    B,
    R,
    G,
}

impl Color {
    /// All five colors in WUBRG order (Python: `COLORS = "WUBRG"`).
    pub const ALL: [Color; 5] = [Color::W, Color::U, Color::B, Color::R, Color::G];

    /// The one-letter symbol used in the data (`"W"`, `"U"`, ...).
    pub fn symbol(self) -> char {
        match self {
            Color::W => 'W',
            Color::U => 'U',
            Color::B => 'B',
            Color::R => 'R',
            Color::G => 'G',
        }
    }

    /// Parse a one-letter symbol; anything else is `None`.
    pub fn from_symbol(symbol: char) -> Option<Color> {
        match symbol {
            'W' => Some(Color::W),
            'U' => Some(Color::U),
            'B' => Some(Color::B),
            'R' => Some(Color::R),
            'G' => Some(Color::G),
            _ => None,
        }
    }

    /// Position in WUBRG order (Python: `COLORS.index(c)`).
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Treat JSON `null` like a missing field.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// One entry of a card's `deck_colors` map: the 17Lands stats for one archetype
/// (`"All Decks"`, `"W"`, `"UB"`, ...). All numbers are `f64` because the data
/// mixes integer and float spellings; `None` means the key was absent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeckColorStats {
    pub gihwr: Option<f64>,
    pub ohwr: Option<f64>,
    pub gpwr: Option<f64>,
    pub gnswr: Option<f64>,
    pub gdwr: Option<f64>,
    pub alsa: Option<f64>,
    pub ata: Option<f64>,
    pub iwd: Option<f64>,
    pub samples: Option<f64>,
    pub seen_count: Option<f64>,
    pub pick_count: Option<f64>,
    pub game_count: Option<f64>,
    pub play_rate: Option<f64>,
    pub ngp: Option<f64>,
    pub ngoh: Option<f64>,
    pub gih: Option<f64>,
    pub ngnd: Option<f64>,
    pub ngd: Option<f64>,
    /// Fields we do not model.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A card as the app passes it around.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// Arena GrpIds (alt arts and printings).
    #[serde(default, deserialize_with = "null_as_default")]
    pub arena_ids: Vec<i64>,
    /// `None` when absent; Python reads it with the default `"Unknown"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Base mana value. Stored as `f64` because custom data may use floats;
    /// the data files use integers.
    #[serde(default, deserialize_with = "null_as_default")]
    pub cmc: f64,
    /// Raw cost such as `"{1}{W}{U}"`; `""` when absent.
    #[serde(default, deserialize_with = "null_as_default")]
    pub mana_cost: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isprimarycard: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkedfacetype: Option<i64>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub types: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub subtypes: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub rarity: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub image: Vec<String>,
    /// Card colors as stored (single letters, sorted WUBRG).
    #[serde(default, deserialize_with = "null_as_default")]
    pub colors: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub color_identity: Vec<String>,
    /// Set code, e.g. `"BLB"`. (JSON key `set`.)
    #[serde(default, rename = "set", deserialize_with = "null_as_default")]
    pub set: String,
    /// Stats by archetype, in file order.
    #[serde(default, deserialize_with = "null_as_default")]
    pub deck_colors: IndexMap<String, DeckColorStats>,
    /// Scryfall semantic roles (`"removal"`, `"fixing_ramp"`, ...).
    #[serde(default, deserialize_with = "null_as_default")]
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub keywords: Vec<String>,
    /// Rules text from the Scryfall tagger. Wins over `text` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oracle_text: Option<String>,
    /// Rules text from the Arena database, used when `oracle_text` is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Copy count in a pool or deck; Python reads it with the default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    /// Fields we do not model; kept so a card round-trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Card {
    /// A card with only a name set.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// Python: `card.get("name", "")`.
    pub fn name_or_empty(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    /// Python: `card.get("count", 1)`.
    pub fn count_or_one(&self) -> i64 {
        self.count.unwrap_or(1)
    }

    /// The rules text the helpers read: Python's
    /// `card.get("oracle_text", card.get("text", ""))`.
    pub fn rules_text(&self) -> &str {
        self.oracle_text
            .as_deref()
            .or(self.text.as_deref())
            .unwrap_or("")
    }

    /// Stats for one archetype key such as `"All Decks"`.
    pub fn stats(&self, deck_color: &str) -> Option<&DeckColorStats> {
        self.deck_colors.get(deck_color)
    }

    /// The card's colors as typed values; strings that are not a single WUBRG
    /// letter are skipped.
    pub fn color_set(&self) -> Vec<Color> {
        self.colors
            .iter()
            .filter_map(|c| {
                let mut chars = c.chars();
                let first = chars.next()?;
                chars
                    .next()
                    .is_none()
                    .then_some(first)
                    .and_then(Color::from_symbol)
            })
            .collect()
    }
}

/// A dataset file (`Sets/*_Data.json`). Only the shape the app needs: the
/// `card_ratings` map keyed by Arena id string, with `meta` and `color_ratings`
/// kept as raw JSON until their modules are ported.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetFile {
    #[serde(default)]
    pub meta: Map<String, Value>,
    #[serde(default)]
    pub color_ratings: Map<String, Value>,
    #[serde(default)]
    pub card_ratings: IndexMap<String, Card>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_object_is_a_default_card() {
        let card: Card = serde_json::from_str("{}").unwrap();
        assert_eq!(card, Card::default());
        assert_eq!(card.count_or_one(), 1);
        assert_eq!(card.rules_text(), "");
        assert_eq!(card.name_or_empty(), "");
    }

    #[test]
    fn nulls_become_defaults_and_unknown_fields_survive() {
        let card: Card = serde_json::from_value(json!({
            "name": "X", "cmc": null, "mana_cost": null, "colors": null,
            "oracle_text": null, "text": "hello", "brand_new": {"a": 1}
        }))
        .unwrap();
        assert_eq!(card.cmc, 0.0);
        assert_eq!(card.mana_cost, "");
        assert!(card.colors.is_empty());
        assert_eq!(card.rules_text(), "hello");
        assert_eq!(card.extra["brand_new"], json!({"a": 1}));
        let back = serde_json::to_value(&card).unwrap();
        assert_eq!(back["brand_new"], json!({"a": 1}));
    }

    #[test]
    fn oracle_text_wins_over_text_even_when_empty() {
        let card = Card {
            oracle_text: Some(String::new()),
            text: Some("landcycling".into()),
            ..Card::default()
        };
        assert_eq!(card.rules_text(), "");
    }

    #[test]
    fn loads_a_dataset_entry() {
        let set: SetFile =
            serde_json::from_str(include_str!("../tests/fixtures/sample_set.json")).unwrap();
        assert_eq!(set.card_ratings.len(), 2);
        let card = &set.card_ratings["91537"];
        assert_eq!(card.name_or_empty(), "Banishing Light");
        assert_eq!(card.cmc, 3.0);
        assert_eq!(card.mana_cost, "{2}{W}");
        assert_eq!(card.color_set(), vec![Color::W]);
        assert_eq!(card.set, "BLB");
        let all = card.stats("All Decks").unwrap();
        assert_eq!(all.gihwr, Some(55.76));
        assert_eq!(all.samples, Some(118487.0));
        assert_eq!(all.ngp, None);
        let keys: Vec<_> = card.deck_colors.keys().map(String::as_str).collect();
        assert_eq!(keys, ["All Decks", "W"]);
    }

    #[test]
    fn color_helpers() {
        assert_eq!(Color::ALL.map(Color::symbol), ['W', 'U', 'B', 'R', 'G']);
        assert_eq!(Color::from_symbol('x'), None);
        assert_eq!(Color::G.index(), 4);
        let card = Card {
            colors: vec!["U".into(), "WU".into(), "".into(), "G".into()],
            ..Card::default()
        };
        assert_eq!(card.color_set(), vec![Color::U, Color::G]);
    }
}
