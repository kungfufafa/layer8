use std::collections::HashMap;

use laravel::context;
use laravel::db::{self, col};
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

#[derive(db::FromRow)]
struct LastChange {
    entity_type: EntityType,
    entity_id: u64,
    changed_at: Timestamp,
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

        Self::add(entity_type, Some(id), action, summary.into()).await
    }

    /// When every entity was changed for the last time.
    pub async fn latest() -> laravel::Result<HashMap<EntityKey, Timestamp>> {
        let changes: Vec<LastChange> = db::table("change_history")
            .filter(col("entity_id").is_not_null())
            .select(("entity_type", "entity_id", col("changed_at").max().alias("changed_at")))
            .group_by(["entity_type", "entity_id"])
            .get()
            .await?;

        Ok(changes
            .into_iter()
            .map(|change| (change.entity_type.key(change.entity_id), change.changed_at))
            .collect())
    }

    /// Records what happened to several entities of one kind at once.
    pub async fn record_many(
        entity_type: EntityType,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        Self::add(entity_type, None, action, summary.into()).await
    }

    async fn add(
        entity_type: EntityType,
        entity_id: Option<u64>,
        action: ChangeAction,
        summary: String,
    ) -> laravel::Result<Self> {
        create!(Self {
            entity_type,
            entity_id,
            action,
            summary,
            changed_by: context::get_hidden::<String>("author").unwrap_or_default(),
        })
        .await
    }
}
