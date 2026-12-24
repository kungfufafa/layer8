use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use crate::models::{EntityKey, EntityType};

#[model(table = "field_meta")]
#[derive(Deserialize)]
pub struct FieldMeta {
    pub id: u64,
    pub entity_type: EntityType,
    pub entity_id: u64,
    pub field_group: String,
    pub field_name: String,
    pub state: FieldState,
    #[default]
    pub source: String,
    pub last_verified: Option<Date>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum FieldState {
    Filled,
    NotApplicable,
    Unknown,
}

impl FieldMeta {
    pub async fn mark(
        entity: impl Into<EntityKey>,
        field_group: &str,
        field_name: &str,
        state: FieldState,
    ) -> laravel::Result<Self> {
        let EntityKey { entity_type, id } = entity.into();

        Self::update_or_create(
            Self::entity_type.eq(entity_type)
                & Self::entity_id.eq(id)
                & Self::field_group.eq(field_group)
                & Self::field_name.eq(field_name),
            create!(Self { state, .. }),
        )
        .await
    }
}

impl FieldState {
    /// A recorded state wins, otherwise a blank value is unknown rather than not applicable.
    pub fn of(recorded: Option<Self>, value: Option<&str>) -> Self {
        recorded.unwrap_or(match value {
            Some(value) if !value.trim().is_empty() => Self::Filled,
            _ => Self::Unknown,
        })
    }
}
