use laravel::ai::Schema;
use laravel::db;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::graph::Severity;
use crate::models::{EntityKey, RelationType};

/// One time that an AI looked at the whole inventory.
#[model]
pub struct Evaluation {
    pub id: u64,
    pub ai_connection_id: Option<u64>,
    pub model: String,
    pub status: EvaluationStatus,
    pub summary: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub failure: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationStatus {
    Running,
    Succeeded,
    Failed,
}

/// Something that the AI noticed, with the changes that would solve it.
#[model]
pub struct Finding {
    pub id: u64,
    pub evaluation_id: u64,
    pub category: FindingCategory,
    pub severity: Severity,
    pub title: String,
    pub explanation: String,
    #[default]
    pub entities: EntityKeys,
    #[default]
    pub suggestions: Suggestions,
    pub dismissed_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum, Schema)]
#[serde(rename_all = "snake_case")]
pub enum FindingCategory {
    /// Something recorded contradicts the rest or can't be right.
    WrongData,
    /// Something that matters isn't recorded, or is out of date.
    MissingData,
    /// It's recorded in a way that doesn't match how things really fit together.
    Structure,
    /// The records are fine, but the infrastructure itself could be better.
    Advice,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(transparent)]
pub struct EntityKeys(pub Vec<EntityKey>);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(transparent)]
pub struct Suggestions(pub Vec<Suggestion>);

/// A change to one field or relation, which is only made once someone agrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub entity: EntityKey,
    pub field: String,
    pub action: SuggestedAction,
    /// What it becomes, or the entity that it's linked to or no longer linked to.
    pub value: Value,
}

impl Suggestion {
    /// Whether this can't go together with another suggestion, because both are about the only value of
    /// a field.
    pub fn replaces(&self, other: &Self) -> bool {
        let is_only_value = RelationType::named(&self.field).is_none_or(RelationType::is_exclusive);

        is_only_value && self.entity == other.entity && self.field == other.field && self != other
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum, Schema)]
#[serde(rename_all = "snake_case")]
pub enum SuggestedAction {
    /// Give a field this value, or link to this item.
    Set,
    /// Clear a field, or remove the link to this item.
    Remove,
    /// Say that nothing belongs in this field or link, such as the price of something that is free.
    NotApplicable,
}
