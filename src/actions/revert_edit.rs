use laravel::db::{self, Values, col};
use laravel::lang;
use laravel::model::{Model, create, update};
use laravel::validation::invalid;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::actions::describe::{link, mark_not_applicable};
use crate::actions::{LinkTarget, Links, record_edit};
use crate::graph::{Graph, RENEWAL_FIELDS, key_of, unnamed};
use crate::models::*;

/// Takes an edit back by putting back what its fields were before. It's refused when one of them
/// changed again since, or points at something that is gone. A hidden field stays as it is.
pub async fn revert_edit(mut edit: Change) -> laravel::Result<Change> {
    db::transaction(async |_| {
        let fields: Vec<FieldChange> = edit.fields().iter().filter(|field| !field.hidden).cloned().collect();
        let Some(entity) = edit
            .entity()
            .filter(|_| edit.restored_at.is_none() && !fields.is_empty())
        else {
            invalid!(restoration => lang::get!("This can't be rolled back anymore."));
        };
        let graph = Graph::load().await?;

        if graph.row(entity).is_none() {
            invalid!(restoration => lang::get!("This item was deleted since. Restore it first."));
        }

        reject_conflicts(&graph, &edit, entity, &fields).await?;

        let reverted = Box::pin(record_edit(
            entity,
            ChangeAction::Revert,
            Box::pin(put_back(&graph, entity, &fields)),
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
                renewal_row[name] = before;
                renewal_columns.push(name.to_owned());
            }
        } else if field == "protects" {
            Box::pin(protect(entity, &array(before))).await?;
        } else if field == "not_applicable" {
            let fields: Vec<String> = serde_json::from_value(array(before))?;
            Box::pin(mark_not_applicable(entity, &fields)).await?;
        } else {
            row[field.as_str()] = key_of(&before).map_or(before, |key| Value::from(key.id));
            columns.push(field.clone());
        }
    }

    Box::pin(write_row(entity, row, &columns)).await?;

    match (renewal, renewal_row) {
        (Some(subscription), Some(row)) => Box::pin(write_row(subscription, row, &renewal_columns)).await,
        _ => Ok(()),
    }
}

fn array(value: Value) -> Value {
    match value {
        Value::Null => Value::Array(Vec::new()),
        value => value,
    }
}

async fn protect(policy: EntityKey, targets: &Value) -> laravel::Result<()> {
    PolicyAttachment::query()
        .filter(PolicyAttachment::policy_id.eq(policy.id))
        .delete()
        .await?;

    for target in targets.as_array().into_iter().flatten().filter_map(key_of) {
        create!(PolicyAttachment {
            policy_id: policy.id,
            target_type: target.entity_type,
            target_id: target.id,
        })
        .await?;
    }

    Ok(())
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
