use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::graph::Graph;
use crate::models::{EntityKey, EntityType, FieldChange, FieldState, ServiceKind};

const LINK_FIELDS: [&str; 3] = ["share_pct", "strength", "dns_url"];

/// What the form of a domain changes in the subscription that renews it.
pub const RENEWAL_FIELDS: [&str; 6] = [
    "provider_id",
    "starts_on",
    "expires_on",
    "auto_renew",
    "renewal_url",
    "price",
];

impl Graph {
    /// Every field that the form of an entity saves, by name: its columns, the keys of its
    /// attributes, its links, what a policy protects, what was marked as not applicable, and how a
    /// domain is renewed. A field that points at another entity holds its type and id.
    pub fn fields(&self, entity: EntityKey) -> BTreeMap<String, Value> {
        let mut fields = BTreeMap::new();
        let Some(row) = self.row(entity).and_then(Value::as_object) else {
            return fields;
        };

        for (column, value) in row {
            match column.as_str() {
                "id" => {}
                "attributes" => {
                    for (key, value) in value.as_object().into_iter().flatten() {
                        fields.insert(format!("attributes.{key}"), value.clone());
                    }
                }
                _ => {
                    fields.insert(column.clone(), column_value(entity.entity_type, column, value));
                }
            }
        }

        let mut targets: BTreeMap<String, BTreeMap<EntityKey, Value>> = BTreeMap::new();

        for relation in self.relations.iter().filter(|relation| relation.from_key() == entity) {
            let mut target = reference(relation.to_key());
            for name in LINK_FIELDS.into_iter().filter(|name| !relation.fields[name].is_null()) {
                target[name] = relation.fields[name].clone();
            }
            let field = format!("links.{}", relation.rel_type.name());
            targets.entry(field).or_default().insert(relation.to_key(), target);
        }

        for attachment in self
            .attachments
            .iter()
            .filter(|attachment| attachment.policy_key() == entity)
        {
            let target = attachment.target_key();
            targets
                .entry("protects".to_owned())
                .or_default()
                .insert(target, reference(target));
        }

        fields.extend(
            targets
                .into_iter()
                .map(|(field, targets)| (field, targets.into_values().collect())),
        );

        let marks: BTreeSet<&str> = self
            .field_meta
            .iter()
            .filter(|meta| meta.state == FieldState::NotApplicable && meta.entity_type.key(meta.entity_id) == entity)
            .map(|meta| meta.field_name.as_str())
            .collect();
        if !marks.is_empty() {
            fields.insert("not_applicable".to_owned(), json!(marks));
        }

        if let Some(renewal) = self.renewal_of(entity).and_then(|subscription| self.row(subscription)) {
            for name in RENEWAL_FIELDS {
                let value = column_value(EntityType::Subscription, name, &renewal[name]);
                fields.insert(format!("renewal.{name}"), value);
            }
        }

        fields
    }

    /// The subscription that the form of a domain renews it with.
    pub fn renewal_of(&self, entity: EntityKey) -> Option<EntityKey> {
        if entity.entity_type != EntityType::Domain {
            return None;
        }

        self.subscriptions_covering(entity)
            .filter(|subscription| subscription.service_kind == ServiceKind::Domain)
            .map(EntityKey::from)
            .min()
    }

    /// A value with the names that the entities it points at have now, so that a page can still show
    /// them after they're gone.
    pub fn named(&self, value: &Value) -> Value {
        match (value, key_of(value)) {
            (Value::Array(items), _) => items.iter().map(|item| self.named(item)).collect(),
            (Value::Object(_), Some(key)) => {
                let mut named = value.clone();
                named["label"] = json!(self.label(key));
                named
            }
            _ => value.clone(),
        }
    }
}

/// The fields of an entity that differ between two states of the inventory, each with the names
/// that what it pointed at had at the time.
pub fn diff(before: &Graph, after: &Graph, entity: EntityKey) -> Vec<FieldChange> {
    let (old, new) = (before.fields(entity), after.fields(entity));
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();

    names
        .into_iter()
        .filter_map(|name| {
            let was = old.get(name).unwrap_or(&Value::Null);
            let is = new.get(name).unwrap_or(&Value::Null);

            (was != is).then(|| FieldChange::new(name.clone(), before.named(was), after.named(is)))
        })
        .collect()
}

/// A value without the names that `Graph::named` added, to compare it with what's recorded now.
pub fn unnamed(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(unnamed).collect(),
        Value::Object(object) if key_of(value).is_some() => {
            let mut object = object.clone();
            object.remove("label");
            Value::Object(object)
        }
        _ => value.clone(),
    }
}

pub fn key_of(value: &Value) -> Option<EntityKey> {
    let entity_type: EntityType = serde_json::from_value(value.get("entity_type")?.clone()).ok()?;

    Some(entity_type.key(value.get("id")?.as_u64()?))
}

/// The kind of entity that a column of another kind points at.
pub fn parent_of(entity_type: EntityType, column: &str) -> Option<EntityType> {
    EntityType::all().find(|parent| {
        parent
            .children()
            .iter()
            .any(|child| child.entity_type == entity_type && child.foreign_key == column)
    })
}

/// What a column holds, with the type and id of the entity that it points at, if it does.
fn column_value(entity_type: EntityType, column: &str, value: &Value) -> Value {
    match parent_of(entity_type, column) {
        Some(parent) => value.as_u64().map_or(Value::Null, |id| reference(parent.key(id))),
        None => value.clone(),
    }
}

fn reference(key: EntityKey) -> Value {
    json!({ "entity_type": key.entity_type, "id": key.id })
}
