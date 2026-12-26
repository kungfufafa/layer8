use std::collections::{BTreeMap, HashMap};

use laravel::context;
use laravel::db::{self, Json, col};
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{BackupDestination, EntityKey, EntityType, Relation, User};
use crate::support::secrets;

/// What happened to an entity of the inventory, or to something outside it, such as a storage.
#[model(table = "change_history")]
pub struct Change {
    pub id: u64,
    pub entity_type: Option<EntityType>,
    pub entity_id: Option<u64>,
    pub subject_type: Option<SubjectType>,
    pub subject_id: Option<u64>,
    /// The name of the thing outside the inventory, which stays readable after it's gone.
    #[default]
    pub subject_name: String,
    pub action: ChangeAction,
    pub summary: String,
    #[default]
    pub changed_by: String,
    #[default]
    pub changed_at: Timestamp,
    #[serde(skip_serializing)]
    pub snapshot: Option<Value>,
    /// What each field was before and became. Only rows from before the upgrade have none.
    pub diff: Option<Json<Vec<FieldChange>>>,
    /// The account or server that the change took its values from, or published them to.
    pub source: Option<String>,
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
    Revert,
    Verify,
    Grant,
    Revoke,
    Upload,
    Copy,
}

/// The kinds of things outside the inventory that a change can be about.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SubjectType {
    Storage,
    User,
    /// A link that starts at the entity of the change.
    Relation,
}

/// Something outside the inventory, under the name that it has now.
pub struct Subject {
    pub subject_type: SubjectType,
    pub id: u64,
    pub name: String,
}

/// What one field was before a change, and what it became.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    /// What looked like a secret isn't kept, so it can't be put back either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default)]
    pub before: Value,
    #[serde(default)]
    pub after: Value,
}

/// Who made sure last that an entity is still recorded right, and when.
#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub by: String,
    pub at: Timestamp,
}

#[derive(db::FromRow)]
struct LastChange {
    entity_type: EntityType,
    entity_id: u64,
    changed_at: Timestamp,
}

impl Change {
    pub fn entity(&self) -> Option<EntityKey> {
        Some(self.entity_type?.key(self.entity_id?))
    }

    pub fn fields(&self) -> &[FieldChange] {
        self.diff.as_ref().map_or(&[], |diff| diff.0.as_slice())
    }

    /// Whether a deletion can be restored, or an edit be taken back.
    pub fn is_restorable(&self) -> bool {
        let is_edit = matches!(
            self.action,
            ChangeAction::Update | ChangeAction::AssignProject | ChangeAction::Revert
        );
        let is_undoable = self.snapshot.is_some() || (is_edit && self.fields().iter().any(|field| !field.hidden));

        is_undoable && self.restored_at.is_none()
    }

    pub async fn record(
        entity: impl Into<EntityKey>,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        Self::record_diff(entity, action, summary, Vec::new()).await
    }

    pub async fn record_diff(
        entity: impl Into<EntityKey>,
        action: ChangeAction,
        summary: impl Into<String>,
        diff: Vec<FieldChange>,
    ) -> laravel::Result<Self> {
        Self::add(entity.into(), action, summary.into(), diff, None).await
    }

    /// Records what an account or a server reported, or what was published to it.
    pub async fn record_from(
        source: &str,
        entity: impl Into<EntityKey>,
        action: ChangeAction,
        summary: impl Into<String>,
        diff: Vec<FieldChange>,
    ) -> laravel::Result<Self> {
        Self::add(entity.into(), action, summary.into(), diff, Some(source.to_owned())).await
    }

    async fn add(
        entity: EntityKey,
        action: ChangeAction,
        summary: String,
        diff: Vec<FieldChange>,
        source: Option<String>,
    ) -> laravel::Result<Self> {
        create!(Self {
            entity_type: entity.entity_type,
            entity_id: entity.id,
            action,
            summary,
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
            diff: Some(Json(diff)),
            source,
        })
        .await
    }

    /// Records what happened to several entities of one kind at once.
    pub async fn record_many(
        entity_type: EntityType,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        create!(Self {
            entity_type,
            action,
            summary: summary.into(),
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
        })
        .await
    }

    /// Records what happened to something outside the inventory, such as granting access to a storage.
    pub async fn record_about(
        subject: impl Into<Subject>,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        let Subject { subject_type, id, name } = subject.into();

        create!(Self {
            subject_type,
            subject_id: id,
            subject_name: name,
            action,
            summary: summary.into(),
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
        })
        .await
    }

    /// Records what happened to a link, on the entity that it starts at.
    pub async fn record_link(
        relation: &Relation,
        name: String,
        action: ChangeAction,
        summary: impl Into<String>,
    ) -> laravel::Result<Self> {
        create!(Self {
            entity_type: relation.from_type,
            entity_id: relation.from_id,
            subject_type: SubjectType::Relation,
            subject_id: relation.id,
            subject_name: name,
            action,
            summary: summary.into(),
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
        })
        .await
    }

    /// When every entity was changed for the last time. Making sure that it's right isn't a change.
    pub async fn latest() -> laravel::Result<HashMap<EntityKey, Timestamp>> {
        let changes: Vec<LastChange> = db::table("change_history")
            .filter(col("entity_id").is_not_null())
            .filter(col("action").ne("verify"))
            .select(("entity_type", "entity_id", col("changed_at").max().alias("changed_at")))
            .group_by(["entity_type", "entity_id"])
            .get()
            .await?;

        Ok(changes
            .into_iter()
            .map(|change| (change.entity_type.key(change.entity_id), change.changed_at))
            .collect())
    }

    /// When each of these entities was changed for the last time.
    pub async fn latest_of(entities: &[EntityKey]) -> laravel::Result<HashMap<EntityKey, Timestamp>> {
        let mut ids: BTreeMap<EntityType, Vec<u64>> = BTreeMap::new();
        for entity in entities {
            ids.entry(entity.entity_type).or_default().push(entity.id);
        }

        let mut latest = HashMap::new();
        for (entity_type, ids) in ids {
            for ids in ids.chunks(500) {
                let changes: Vec<LastChange> = db::table("change_history")
                    .filter(Self::entity_type.eq(entity_type) & Self::entity_id.is_in(ids.to_vec()))
                    .filter(col("action").ne("verify"))
                    .select(("entity_type", "entity_id", col("changed_at").max().alias("changed_at")))
                    .group_by(["entity_type", "entity_id"])
                    .get()
                    .await?;
                latest.extend(
                    changes
                        .into_iter()
                        .map(|change| (change.entity_type.key(change.entity_id), change.changed_at)),
                );
            }
        }

        Ok(latest)
    }

    /// Who made sure last that each entity is still right, and when.
    pub async fn latest_checks() -> laravel::Result<HashMap<EntityKey, Check>> {
        let latest = db::table("change_history")
            .select([col("id").max()])
            .filter(col("action").eq("verify") & col("entity_id").is_not_null() & col("subject_type").is_null())
            .group_by(["entity_type", "entity_id"]);
        let checks = Self::query().filter(Self::id.is_in(latest)).get().await?;

        Ok(checks
            .into_iter()
            .filter_map(|check| {
                let entity = check.entity()?;
                Some((
                    entity,
                    Check {
                        by: check.changed_by,
                        at: check.changed_at,
                    },
                ))
            })
            .collect())
    }
}

impl FieldChange {
    /// Keeps the values unless they look like a secret.
    pub fn new(field: String, before: Value, after: Value) -> Self {
        if secrets::is_secret_name(&field) || secrets::may_hold(&before) || secrets::may_hold(&after) {
            return Self {
                field,
                hidden: true,
                before: Value::Null,
                after: Value::Null,
            };
        }

        Self {
            field,
            hidden: false,
            before,
            after,
        }
    }
}

impl From<&BackupDestination> for Subject {
    fn from(destination: &BackupDestination) -> Self {
        Self {
            subject_type: SubjectType::Storage,
            id: destination.id,
            name: destination.name.clone(),
        }
    }
}

impl From<&User> for Subject {
    fn from(user: &User) -> Self {
        Self {
            subject_type: SubjectType::User,
            id: user.id,
            name: user.name.clone(),
        }
    }
}

fn author() -> String {
    context::get_hidden::<String>("author").unwrap_or_default()
}
