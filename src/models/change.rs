use laravel::context;
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{EntityKey, EntityType};

#[model(table = "change_history")]
pub struct Change {
    pub id: u64,
    pub entity_type: EntityType,
    pub entity_id: Option<u64>,
    pub action: ChangeAction,
    pub summary: String,
    #[default]
    pub changed_by: String,
    #[default]
    pub changed_at: Timestamp,
    #[serde(skip_serializing)]
    pub snapshot: Option<Value>,
    pub restored_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ChangeAction {
    Create,
    Update,
    Delete,
    Restore,
    AssignProject,
    ApplyTemplate,
}

impl Change {
    pub fn is_restorable(&self) -> bool {
        self.snapshot.is_some() && self.restored_at.is_none()
    }

    pub async fn record(
        entity: impl Into<EntityKey>,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        let EntityKey { entity_type, id } = entity.into();

        create!(Self {
            entity_type,
            entity_id: id,
            action,
            summary: summary.into(),
            changed_by: context::get_hidden::<String>("author").unwrap_or_default(),
        })
        .await
    }
}
