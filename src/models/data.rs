use laravel::model::{BelongsTo, HasMany, model};
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::Deserialize;
use serde_json::Value;

use crate::models::Lifecycle;
use crate::models::entity::slug_from;

#[model(hooks)]
#[derive(Deserialize)]
pub struct DataStore {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    #[default]
    pub category: String,
    #[default]
    pub kind: String,
    pub backup_schedule: Option<String>,
    pub backup_target: Option<String>,
    pub last_restore_test: Option<Date>,
    pub runbook_url: Option<String>,
    pub incident_url: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many(foreign_key = "store_id")]
    pub resources: HasMany<DataResource>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(DataStore: name);

impl DataStore {
    /// Whether a provider looks after it, without any way to back it up from here.
    pub fn is_kept_by_provider(&self) -> bool {
        matches!(self.kind.as_str(), "r2" | "d1" | "workers_kv" | "queues")
    }
}

#[model(hooks)]
#[derive(Deserialize)]
pub struct DataResource {
    pub id: u64,
    #[default]
    pub slug: String,
    pub store_id: u64,
    pub name: String,
    pub kind: String,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub store: BelongsTo<DataStore>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(DataResource: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct ExternalService {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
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
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(ExternalService: name);
