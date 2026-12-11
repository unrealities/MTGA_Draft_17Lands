//! Port of `src/advisor/schema.py`: data models for the Draft Advisor's recommendations.

use serde::{Deserialize, Serialize};

/// One advisor recommendation (Python: pydantic `Recommendation`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub card_name: String,
    pub contextual_score: f64,
    pub z_score: f64,
    /// 0.0 to 100.0 (polynomial probability).
    pub wheel_chance: f64,
    /// e.g. `["Uncastable (Double Pip)", "Wheels 80%"]`.
    pub reasoning: Vec<String>,
    #[serde(default)]
    pub is_elite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Recommendation {
    /// Build a recommendation with the Python defaults (`is_elite=False`, `tags=[]`).
    pub fn new(
        card_name: impl Into<String>,
        contextual_score: f64,
        z_score: f64,
        wheel_chance: f64,
        reasoning: Vec<String>,
    ) -> Self {
        Self {
            card_name: card_name.into(),
            contextual_score,
            z_score,
            wheel_chance,
            reasoning,
            is_elite: false,
            tags: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_advisor_schema.py::test_recommendation_schema
    #[test]
    fn recommendation_schema() {
        let rec = Recommendation::new("Test Card", 80.0, 1.5, 0.0, vec!["Good card".into()]);
        assert_eq!(rec.card_name, "Test Card");
        assert!(!rec.is_elite);
        assert!(rec.tags.is_empty());
    }

    #[test]
    fn deserialize_applies_defaults_and_ignores_unknown() {
        let rec: Recommendation = serde_json::from_str(
            r#"{"card_name":"A","contextual_score":1,"z_score":2,"wheel_chance":3,
                "reasoning":[],"extra":true}"#,
        )
        .unwrap();
        assert_eq!(rec.contextual_score, 1.0);
        assert!(!rec.is_elite && rec.tags.is_empty());
    }

    #[test]
    fn missing_required_field_is_an_error() {
        assert!(serde_json::from_str::<Recommendation>(r#"{"card_name":"A"}"#).is_err());
    }
}
