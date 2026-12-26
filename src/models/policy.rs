use laravel::model::{BelongsTo, HasMany, model};
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{EntityKey, EntityType, Lifecycle};

#[model(hooks)]
#[derive(Deserialize)]
pub struct Policy {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub category: String,
    #[default]
    pub kind: String,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub attachments: HasMany<PolicyAttachment>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Policy: name);

#[model]
#[derive(Deserialize)]
pub struct PolicyAttachment {
    pub id: u64,
    pub policy_id: u64,
    pub target_type: EntityType,
    pub target_id: u64,

    #[belongs_to]
    pub policy: BelongsTo<Policy>,
}

impl PolicyAttachment {
    pub fn policy_key(&self) -> EntityKey {
        EntityType::Policy.key(self.policy_id)
    }

    pub fn target_key(&self) -> EntityKey {
        self.target_type.key(self.target_id)
    }
}
