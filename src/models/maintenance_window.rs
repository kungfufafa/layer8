use laravel::model::model;
use laravel::time::Timestamp;

use crate::models::{EntityKey, EntityType};

/// The longest a window lasts, so that none is forgotten for good.
pub const LONGEST_WINDOW_DAYS: i64 = 30;

/// A time in which nothing that a window covers is alerted: a client, a project, a server with what runs on it,
/// or everything. It's open from its start until just before its end.
#[model]
pub struct MaintenanceWindow {
    pub id: u64,
    pub client_id: Option<u64>,
    pub project_id: Option<u64>,
    pub compute_node_id: Option<u64>,
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
    #[serde(skip)]
    pub reason: String,
    pub user_id: Option<u64>,
    pub created_at: Timestamp,
}

impl MaintenanceWindow {
    /// What it's for, or nothing when it's for everything.
    pub fn target(&self) -> Option<EntityKey> {
        [
            (EntityType::Client, self.client_id),
            (EntityType::Project, self.project_id),
            (EntityType::ComputeNode, self.compute_node_id),
        ]
        .into_iter()
        .find_map(|(entity_type, id)| Some(entity_type.key(id?)))
    }

    pub fn is_open_at(&self, at: Timestamp) -> bool {
        self.starts_at <= at && at < self.ends_at
    }

    /// The windows that are open at a moment.
    pub async fn open_at(at: Timestamp) -> laravel::Result<Vec<Self>> {
        Self::query()
            .filter(Self::starts_at.le(at) & Self::ends_at.gt(at))
            .get()
            .await
    }
}
