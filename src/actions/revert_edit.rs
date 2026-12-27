use laravel::db::{self, Condition, Values, col};
use laravel::lang;
use laravel::model::{Model, update};
use laravel::validation::invalid;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::actions::describe::{link, mark_not_applicable};
use crate::actions::{LinkTarget, Links, protect, record_edit};
use crate::graph::{Graph, RENEWAL_FIELDS, key_of, out_of_reach, unnamed, unseen};
use crate::models::*;

/// The columns that no two entities of a kind may share, as their forms check them. Where an address may be
/// is settled once it's put back.
const UNIQUE: [(EntityType, &[&str]); 4] = [
    (EntityType::Domain, &["name"]),
    (EntityType::Subdomain, &["hostname"]),
    (EntityType::Environment, &["name"]),
    (EntityType::Deployment, &["app_id", "environment_id", "location"]),
];

/// The fields that say where an address belongs: its own, and the client of its project. Taking back any other
/// one leaves every address where it is, even one that is open.
const PLACES: [&str; 4] = ["address", "network_id", "links.belongs_to_project", "client_id"];

/// Takes an edit back by putting back what its fields were before, the hidden ones from where they're
/// kept encrypted. It's refused when one of them changed again since, points at something that is
/// gone or that its reader may not point at, or is what another entity has now.
pub async fn revert_edit(edit: Change) -> laravel::Result<Change> {
    db::transaction(async |_| {
        // Two rollbacks at once wait here for each other, so the second one sees what the first did.
        let mut edit = Change::query()
            .filter(Change::id.eq(edit.id))
            .lock_for_update()
            .first_or_fail()
            .await?;
        let Some(entity) = edit.entity().filter(|_| edit.is_restorable()) else {
            invalid!(restoration => lang::get!("This can't be rolled back anymore."));
        };
        db::table(entity.entity_type.table())
            .filter(col("id").eq(entity.id))
            .lock_for_update()
            .value::<u64>("id")
            .await?;
        let Some(hidden) = edit.hidden_fields() else {
            invalid!(restoration => lang::get!("The hidden values of this change can't be opened with this app's key, so it can't be rolled back."));
        };
        let mut fields: Vec<FieldChange> = edit.fields().iter().filter(|field| !field.hidden).cloned().collect();
        fields.extend(hidden);
        fields.sort_by(|a, b| a.field.cmp(&b.field));
        let graph = Graph::load().await?;

        if graph.row(entity).is_none() {
            invalid!(restoration => lang::get!("This item was deleted since. Restore it first."));
        }

        reject_out_of_reach(&graph, entity, &fields).await?;
        reject_conflicts(&graph, &edit, entity, &fields).await?;
        reject_taken(&graph, entity, &fields).await?;

        let moved = Ip::moved_by(entity).filter(|_| fields.iter().any(|field| PLACES.contains(&field.field.as_str())));
        let reverted = Box::pin(record_edit(
            entity,
            ChangeAction::Revert,
            Box::pin(Ip::moving(moved, "restoration", put_back(&graph, entity, &fields))),
            |_, name| lang::get!("The change to :name was rolled back.", name = name),
        ))
        .await?;

        update!(edit {
            restored_at: laravel::now().timestamp()
        })
        .await?;

        match reverted {
            Some(change) => Ok(change),
            None => invalid!(restoration => lang::get!("This can't be rolled back anymore.")),
        }
    })
    .await
}

async fn reject_conflicts(
    graph: &Graph,
    edit: &Change,
    entity: EntityKey,
    fields: &[FieldChange],
) -> laravel::Result<()> {
    let current = graph.fields(entity);

    for field in fields {
        if current.get(&field.field).unwrap_or(&Value::Null) != &unnamed(&field.after) {
            let message = match changed_by(edit, entity, &field.field).await? {
                Some(name) => lang::get!("Changed again by :name since.", name = name),
                None => lang::get!("Changed again since."),
            };
            invalid!(field.field.clone() => message);
        }

        if let Some(name) = gone(graph, &field.before) {
            invalid!(field.field.clone() => lang::get!(":name no longer exists.", name = name));
        }
    }

    Ok(())
}

/// Someone with limits may put back only what a save would let them point at. That an item is gone
/// answers like one of another client, which they don't learn of either.
async fn reject_out_of_reach(graph: &Graph, entity: EntityKey, fields: &[FieldChange]) -> laravel::Result<()> {
    let current = graph.fields(entity);

    for field in fields {
        let now = keys_in(current.get(&field.field).unwrap_or(&Value::Null));
        let put_back = keys_in(&field.before).into_iter().filter(|key| !now.contains(key));

        if !out_of_reach(put_back).await?.is_empty() {
            invalid!(field.field.clone() => lang::get!("This points at an item that you can't see."));
        }
    }

    Ok(())
}

fn keys_in(value: &Value) -> Vec<EntityKey> {
    match value {
        Value::Array(items) => items.iter().flat_map(keys_in).collect(),
        value => key_of(value).into_iter().collect(),
    }
}

async fn reject_taken(graph: &Graph, entity: EntityKey, fields: &[FieldChange]) -> laravel::Result<()> {
    let row = graph.row(entity).cloned().unwrap_or_default();
    let value_after = |column: &str| {
        fields
            .iter()
            .find(|field| field.field == column)
            .map_or_else(|| row[column].clone(), |field| column_value(unnamed(&field.before)))
    };

    for (_, columns) in UNIQUE
        .iter()
        .filter(|(entity_type, _)| *entity_type == entity.entity_type)
    {
        let Some(field) = fields.iter().find(|field| columns.contains(&field.field.as_str())) else {
            continue;
        };
        let same = columns.iter().fold(col("id").ne(entity.id), |same, column| {
            same & equals(column, value_after(column))
        });
        let taken_by: Option<u64> = db::table(entity.entity_type.table()).filter(same).value("id").await?;

        if let Some(id) = taken_by {
            let other = entity.entity_type.key(id);
            let name = match unseen([other]).await?.is_empty() {
                true => graph.label(other),
                false => lang::get!("Another client's item"),
            };
            invalid!(field.field.clone() => lang::get!("Already used by :name.", name = name));
        }
    }

    Ok(())
}

/// Matches a column like the unique index on it does, where an empty location is the same as none.
fn equals(column: &str, value: Value) -> Condition {
    match value {
        Value::Null => col(column).is_null() | col(column).eq(""),
        Value::String(text) if text.is_empty() => col(column).is_null() | col(column).eq(""),
        Value::String(text) => col(column).eq(text),
        Value::Number(number) => col(column).eq(number.as_u64()),
        value => col(column).eq(value.to_string()),
    }
}

async fn changed_by(edit: &Change, entity: EntityKey, field: &str) -> laravel::Result<Option<String>> {
    let later = Change::query()
        .filter(Change::entity_type.eq(entity.entity_type) & Change::entity_id.eq(entity.id))
        .filter(Change::id.gt(edit.id))
        .order_by(Change::id.desc())
        .get()
        .await?;

    Ok(later
        .into_iter()
        .find(|change| change.fields().iter().any(|other| other.field == field))
        .map(|change| change.changed_by)
        .filter(|name| !name.is_empty()))
}

fn gone(graph: &Graph, value: &Value) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().find_map(|item| gone(graph, item)),
        _ => {
            let key = key_of(value)?;
            let name = value["label"]
                .as_str()
                .map_or_else(|| format!("#{}", key.id), str::to_owned);

            graph.row(key).is_none().then_some(name)
        }
    }
}

async fn put_back(graph: &Graph, entity: EntityKey, fields: &[FieldChange]) -> laravel::Result<()> {
    let mut row = graph.row(entity).cloned().unwrap_or_default();
    let mut columns = Vec::new();
    let renewal = graph.renewal_of(entity);
    let mut renewal_row = renewal.and_then(|subscription| graph.row(subscription)).cloned();
    let mut renewal_columns = Vec::new();

    for FieldChange { field, before, .. } in fields {
        let before = unnamed(before);

        if let Some(rel) = field.strip_prefix("links.") {
            let Some(rel_type) = RelationType::named(rel) else {
                continue;
            };
            let targets: Vec<LinkTarget> = serde_json::from_value(array(before))?;
            Box::pin(link(entity, &Links { rel_type, targets })).await?;
        } else if let Some(key) = field.strip_prefix("attributes.") {
            let mut attributes = row["attributes"].as_object().cloned().unwrap_or_default();
            match before {
                Value::Null => attributes.remove(key),
                value => attributes.insert(key.to_owned(), value),
            };
            row["attributes"] = Value::Object(attributes);
            columns.push("attributes".to_owned());
        } else if let Some(name) = field.strip_prefix("renewal.") {
            if let (Some(renewal_row), true) = (&mut renewal_row, RENEWAL_FIELDS.contains(&name)) {
                renewal_row[name] = column_value(before);
                renewal_columns.push(name.to_owned());
            }
        } else if field == "protects" {
            let targets: Vec<EntityKey> = array(before)
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(key_of)
                .collect();
            Box::pin(protect(entity.id, &targets)).await?;
        } else if field == "not_applicable" {
            let fields: Vec<String> = serde_json::from_value(array(before))?;
            Box::pin(mark_not_applicable(entity, &fields)).await?;
        } else {
            row[field.as_str()] = column_value(before);
            columns.push(field.clone());
        }
    }

    Box::pin(write_row(entity, row, &columns)).await?;

    match (renewal, renewal_row) {
        (Some(subscription), Some(row)) => Box::pin(write_row(subscription, row, &renewal_columns)).await,
        _ => Ok(()),
    }
}

/// What a column holds for a field that may point at another entity.
fn column_value(field: Value) -> Value {
    key_of(&field).map_or(field, |key| Value::from(key.id))
}

fn array(value: Value) -> Value {
    match value {
        Value::Null => Value::Array(Vec::new()),
        value => value,
    }
}

macro_rules! write_row {
    ($($model:ident: $list:ident),* $(,)?) => {
        async fn write_row(entity: EntityKey, row: Value, columns: &[String]) -> laravel::Result<()> {
            match entity.entity_type {
                $(EntityType::$model => write::<$model>(entity.id, row, columns).await),*
            }
        }
    };
}

for_each_entity!(write_row);

async fn write<M: Model + DeserializeOwned>(id: u64, row: Value, columns: &[String]) -> laravel::Result<()> {
    if columns.is_empty() {
        return Ok(());
    }

    let model: M = serde_json::from_value(row)?;
    let values = M::META
        .columns
        .iter()
        .filter(|column| columns.iter().any(|name| name == column.name))
        .fold(Values::new(), |values, column| {
            values.set(column.name, (column.value)(&model))
        });

    db::table(M::META.table).filter(col("id").eq(id)).update(values).await?;

    Ok(())
}
