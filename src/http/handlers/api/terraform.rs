use std::collections::BTreeMap;

use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::Value;

use crate::http::handlers::api;
use crate::models::EntityKey;

/// One item, by its kind and its name or id.
#[laravel::query]
pub struct Lookup {
    kind: Option<String>,
    name: Option<String>,
    id: Option<String>,
    client: Option<String>,
}

/// One item as Terraform's `external` data source takes it: a flat map of texts.
pub async fn show(Query(lookup): Query<Lookup>) -> laravel::Result<Json<BTreeMap<String, String>>> {
    let Some(kind) = lookup.kind.as_deref().map(api::kind_named).transpose()? else {
        invalid!(kind => lang::get!("Choose the kind of item."));
    };
    if lookup.id.is_none() && lookup.name.is_none() {
        invalid!(name => lang::get!("Name the item, or give its id."));
    }
    let graph = api::graph(lookup.client.as_deref()).await?;
    let matches: Vec<EntityKey> = graph
        .keys()
        .filter(|key| key.entity_type == kind)
        .filter(|key| match (&lookup.id, &lookup.name) {
            (Some(id), _) => key.id.to_string() == *id,
            (None, Some(name)) => graph.label(*key) == *name,
            (None, None) => false,
        })
        .collect();

    match matches.as_slice() {
        [] => Err(laravel::abort(404)),
        [key] => Ok(Json(flat(&api::item(&graph, *key)))),
        _ => invalid!(name => lang::get!("Several items have this name. Ask for one by its id.")),
    }
}

/// Every value as a text: fields as `fields.<name>`, links as `links.<via>` with `kind:id` for each, and
/// lists joined by commas.
fn flat(item: &Value) -> BTreeMap<String, String> {
    let mut flat = BTreeMap::new();
    let Value::Object(item) = item else {
        return flat;
    };

    for (name, value) in item {
        match (name.as_str(), value) {
            ("fields", Value::Object(fields)) => {
                for (field, value) in fields {
                    flat.insert(format!("fields.{field}"), text(value));
                }
            }
            ("links", Value::Array(links)) => {
                for link in links {
                    let entry: &mut String = flat.entry(format!("links.{}", text(&link["via"]))).or_default();
                    if !entry.is_empty() {
                        entry.push(',');
                    }
                    entry.push_str(&format!("{}:{}", text(&link["kind"]), link["id"]));
                }
            }
            _ => {
                flat.insert(name.clone(), text(value));
            }
        }
    }

    flat
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(values) if values.iter().all(|value| !value.is_array() && !value.is_object()) => {
            values.iter().map(text).collect::<Vec<_>>().join(",")
        }
        value => value.to_string(),
    }
}
