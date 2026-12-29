use std::collections::{BTreeMap, HashMap};

use laravel::db::{self, Json, col};
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{context, crypt, lang};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{BackupDestination, EntityKey, EntityType, MaintenanceWindow, NotificationChannel, Relation, User};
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
    /// The values of the fields that `diff` hides, encrypted with the app key as a list of fields.
    #[serde(skip)]
    pub secret_diff: Option<String>,
    /// The account or server that the change took its values from, or published them to.
    pub source: Option<String>,
    /// The import whose row the change saved, by its number and the name of its file.
    pub imported_from: Option<String>,
    pub restored_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ChangeAction {
    Create,
    Update,
    /// A person sent what they changed to the account that hosts it.
    Publish,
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
    /// Where alerts go, which only admins change.
    Channel,
    /// A maintenance window, on the client, project, or server that it's for.
    Window,
}

/// Where a change came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A person changed fields here.
    Edit,
    /// A sync read it from this account or server.
    Sync(String),
    /// A person sent it to this account.
    Publish(String),
    /// Anything else, such as adding, deleting, or checking an item here.
    Other,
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
    /// What may hold a secret is kept encrypted apart from the rest, so its values are left out here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default)]
    pub before: Value,
    #[serde(default)]
    pub after: Value,
    /// The values of a hidden field, until the change is stored.
    #[serde(skip)]
    hidden_values: Option<(Value, Value)>,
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

    /// The change as whoever may edit reads it, with what people wrote unless it looks like a credential.
    /// Without the key that opens the hidden values, they stay hidden.
    pub fn opened_for_editors(mut self) -> Self {
        let Some(hidden) = self.hidden_fields() else {
            return self;
        };

        if let Some(Json(diff)) = &mut self.diff {
            for field in hidden.into_iter().filter(FieldChange::is_readable_by_editors) {
                if let Some(shown) = diff.iter_mut().find(|shown| shown.hidden && shown.field == field.field) {
                    *shown = field;
                }
            }
        }

        self
    }

    /// The hidden fields with their values, or `None` when the app key doesn't open them.
    pub fn hidden_fields(&self) -> Option<Vec<FieldChange>> {
        match &self.secret_diff {
            Some(sealed) => crypt::decrypt(sealed).ok(),
            None => Some(Vec::new()),
        }
    }

    /// Where this change came from. Rows from before the upgrade named their account or server only in
    /// their summary, and told a person's edit by its words.
    pub fn origin(&self) -> Origin {
        if let Some(source) = &self.source {
            return match self.action {
                ChangeAction::Publish => Origin::Publish(source.clone()),
                _ => Origin::Sync(source.clone()),
            };
        }

        if let Some(origin) = Origin::told_by(&self.summary) {
            return origin;
        }

        let is_edit = match self.diff {
            Some(_) => matches!(
                self.action,
                ChangeAction::Update | ChangeAction::Revert | ChangeAction::AssignProject | ChangeAction::ApplyTemplate
            ),
            None => {
                self.action == ChangeAction::Update
                    && names_an_item(&self.summary, &lang::get!(":name was updated.", name = NAME))
            }
        };

        if is_edit && !self.changed_by.is_empty() {
            Origin::Edit
        } else {
            Origin::Other
        }
    }

    /// Whether a deletion can be restored, or an edit be taken back.
    pub fn is_restorable(&self) -> bool {
        let is_edit = matches!(
            self.action,
            ChangeAction::Update | ChangeAction::AssignProject | ChangeAction::Revert
        );
        let has_values = self.secret_diff.is_some() || self.fields().iter().any(|field| !field.hidden);
        let is_undoable = self.snapshot.is_some() || (is_edit && has_values);

        is_undoable && self.restored_at.is_none() && self.subject_type != Some(SubjectType::Window)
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
        let hidden: Vec<FieldChange> = diff.iter().filter_map(FieldChange::with_hidden_values).collect();
        let secret_diff = (!hidden.is_empty()).then(|| crypt::encrypt(&hidden)).transpose()?;

        create!(Self {
            entity_type: entity.entity_type,
            entity_id: entity.id,
            action,
            summary,
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
            diff: Some(Json(diff)),
            secret_diff,
            source,
            imported_from: imported(),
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
            imported_from: imported(),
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

    /// Records what happened to a maintenance window, on the item that it's for, so that whoever sees that item
    /// reads it in its history. Its reason is free text, which stays out of the summary.
    pub async fn record_window(
        window: &MaintenanceWindow,
        action: ChangeAction,
        summary: impl Into<String>,
        diff: Vec<FieldChange>,
    ) -> laravel::Result<Self> {
        let target = window.target();
        let hidden: Vec<FieldChange> = diff.iter().filter_map(FieldChange::with_hidden_values).collect();
        let secret_diff = (!hidden.is_empty()).then(|| crypt::encrypt(&hidden)).transpose()?;

        create!(Self {
            entity_type: target.map(|key| key.entity_type),
            entity_id: target.map(|key| key.id),
            subject_type: SubjectType::Window,
            subject_id: window.id,
            subject_name: String::new(),
            action,
            summary: summary.into(),
            changed_by: author(),
            changed_at: laravel::now().timestamp(),
            diff: Some(Json(diff)),
            secret_diff,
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
            imported_from: imported(),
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

/// Stand for the names that a summary puts in, to read them back out.
const NAME: &str = "\u{1}";
const SOURCE: &str = "\u{2}";

impl Origin {
    /// The sync or the publish that a summary tells of, and the account or server that it names.
    pub fn told_by(summary: &str) -> Option<Self> {
        let synced = [
            lang::get!(":name was added from :source.", name = NAME, source = SOURCE),
            lang::get!(":name was updated from :source.", name = NAME, source = SOURCE),
        ];
        let published = [
            lang::get!(":name was applied at :source.", name = NAME, source = SOURCE),
            lang::get!(":name was removed from :source.", name = NAME, source = SOURCE),
        ];
        let source_in = |templates: [String; 2]| templates.iter().find_map(|template| source_in(summary, template));

        source_in(synced)
            .map(Self::Sync)
            .or_else(|| source_in(published).map(Self::Publish))
    }
}

fn source_in(summary: &str, template: &str) -> Option<String> {
    let (head, rest) = template.split_once(NAME)?;
    let (middle, tail) = rest.split_once(SOURCE)?;
    let (name, source) = summary.strip_prefix(head)?.strip_suffix(tail)?.rsplit_once(middle)?;

    (!name.is_empty() && !source.is_empty()).then(|| source.to_owned())
}

fn names_an_item(summary: &str, template: &str) -> bool {
    template.split_once(NAME).is_some_and(|(head, tail)| {
        summary
            .strip_prefix(head)
            .and_then(|rest| rest.strip_suffix(tail))
            .is_some_and(|name| !name.is_empty())
    })
}

impl FieldChange {
    /// Hides what may hold a secret: free text that people write, and what looks like a credential or
    /// is named like one. What anyone can look up, such as a hostname or the target of a DNS record, is
    /// never hidden.
    pub fn new(field: String, before: Value, after: Value) -> Self {
        let is_public = secrets::is_public(&field, &before) && secrets::is_public(&field, &after);
        let is_hidden = !is_public
            && (is_free_text(&field)
                || secrets::is_secret_name(&field)
                || secrets::may_hold(&before)
                || secrets::may_hold(&after));

        if is_hidden {
            return Self {
                field,
                hidden: true,
                before: Value::Null,
                after: Value::Null,
                hidden_values: Some((before, after)),
            };
        }

        Self {
            field,
            hidden: false,
            before,
            after,
            hidden_values: None,
        }
    }

    /// Whoever may edit reads what people wrote, unless it looks like a credential.
    pub fn is_readable_by_editors(&self) -> bool {
        is_free_text(&self.field)
            && !secrets::is_secret_name(&self.field)
            && !secrets::may_hold(&self.before)
            && !secrets::may_hold(&self.after)
    }

    /// The field as it's kept encrypted, with its values, when it's hidden.
    fn with_hidden_values(&self) -> Option<Self> {
        let (before, after) = self.hidden_values.clone()?;

        Some(Self {
            field: self.field.clone(),
            hidden: false,
            before,
            after,
            hidden_values: None,
        })
    }
}

/// Free text that people write, which may hold anything, such as the reason of a maintenance window.
fn is_free_text(field: &str) -> bool {
    field == "notes" || field == "reason" || field.ends_with(".notes") || field.starts_with("attributes.")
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

impl From<&NotificationChannel> for Subject {
    fn from(channel: &NotificationChannel) -> Self {
        Self {
            subject_type: SubjectType::Channel,
            id: channel.id,
            name: channel.name.clone(),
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

/// The import that the request saves rows of, which its history names as where they came from.
fn imported() -> Option<String> {
    context::get_hidden::<String>("import")
}
