use std::collections::BTreeMap;

use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::Value;

use crate::http::handlers::api::{self, Params};
use crate::models::EntityKey;

/// One item as Terraform's `external` data source takes it: a flat map of texts.
pub async fn show(request: Request) -> laravel::Result<Json<BTreeMap<String, String>>> {
    let params = Params::of(&request, &["kind", "name", "id", "client"])?;
    let Some(kind) = params.get("kind").map(api::kind_named).transpose()? else {
        invalid!(kind => lang::get!("Choose the kind of item."));
    };
    let id = match params.get("id").map(str::parse::<u64>) {
        None => None,
        Some(Ok(id)) => Some(id),
        Some(Err(_)) => invalid!(id => lang::get!("Give the id as a number.")),
    };
    let name = params.get("name");
    if id.is_none() && name.is_none() {
        invalid!(name => lang::get!("Name the item, or give its id."));
    }
    let graph = api::graph(params.get("client")).await?;
    let matches: Vec<EntityKey> = graph
        .keys()
        .filter(|key| key.entity_type == kind)
        .filter(|key| match (id, name) {
            (Some(id), _) => key.id == id,
            (None, Some(name)) => graph.label(*key) == name || graph.row(*key).is_some_and(|row| row["name"] == name),
            (None, None) => false,
        })
        .collect();

    match matches.as_slice() {
        [] => Err(laravel::abort(404)),
        [key] => Ok(Json(flat(&api::item(&graph, *key)))),
        _ => invalid!(name => lang::get!("Several items have this name. Ask for one by its id.")),
    }
}

/// Every value as a text: nested objects by dotted keys such as `fields.price.amount`, an item that it
/// points at as `kind:id`, lists joined by commas, links as `links.<relation>`, and `null` as nothing.
fn flat(item: &Value) -> BTreeMap<String, String> {
    let mut flat = BTreeMap::new();
    for (name, value) in item.as_object().into_iter().flatten() {
        match name.as_str() {
            "links" => {
                for link in value.as_array().into_iter().flatten() {
                    let entry: &mut String = flat.entry(format!("links.{}", text(&link["relation"]))).or_default();
                    if !entry.is_empty() {
                        entry.push(',');
                    }
                    entry.push_str(&text(&link["item"]));
                }
            }
            _ => add(&mut flat, name.clone(), value),
        }
    }

    flat
}

fn add(flat: &mut BTreeMap<String, String>, key: String, value: &Value) {
    match value {
        Value::Object(object) if !is_pointer(value) => {
            for (name, value) in object {
                add(flat, format!("{key}.{name}"), value);
            }
        }
        value => {
            flat.insert(key, text(value));
        }
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(text).collect::<Vec<_>>().join(","),
        value if is_pointer(value) => format!("{}:{}", text(&value["kind"]), value["id"]),
        value => value.to_string(),
    }
}

fn is_pointer(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.len() == 3 && ["kind", "id", "name"].iter().all(|key| object.contains_key(*key)))
}
