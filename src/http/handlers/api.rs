//! What scripts, Ansible, and Terraform read with a token: the inventory as the token may see it, in
//! the shape that `docs/api.md` describes, which only changes with the version in the path.

pub mod ansible;
pub mod inventory;
pub mod problems;
pub mod renewals;
pub mod terraform;
pub mod topology;

use std::collections::BTreeSet;

use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Map, Value, json};

use crate::graph::Graph;
use crate::models::{Clearance, Client, EntityKey, EntityType, Project};

/// Narrows an answer to what someone limited to this client would see.
#[laravel::query]
pub struct ClientFilter {
    client: Option<String>,
}

/// The inventory as the token may read it, of one client when the request names one. A client that
/// it doesn't see answers like one that doesn't exist.
pub async fn graph(client: Option<&str>) -> laravel::Result<Graph> {
    let Some(client) = client else {
        return Graph::load_for(&Clearance::current()?).await;
    };
    let client: u64 = client.parse().ok().or_abort(404)?;
    let access = Clearance::current()?.narrowed_to(&BTreeSet::from([client])).await?;
    access.remember();

    let graph = Graph::load_for(&access).await?;
    graph.find::<Client>(client).or_abort(404)?;

    Ok(graph)
}

pub fn kind_named(name: &str) -> laravel::Result<EntityType> {
    match EntityType::all().find(|kind| kind.name() == name) {
        Some(kind) => Ok(kind),
        None => invalid!(kind => lang::get!("This kind of item doesn't exist.")),
    }
}

/// What an item is, which clients and projects it's of, its own fields, and what it points at that the
/// reader sees too. A column that points at another item is told as a link only, so that nothing tells
/// of an item that the reader doesn't see.
pub fn item(graph: &Graph, key: EntityKey) -> Value {
    let row = graph.row(key).cloned().unwrap_or_default();
    let projects: Vec<&Project> = graph
        .effective_projects(key)
        .ids
        .iter()
        .filter_map(|id| graph.find::<Project>(*id))
        .collect();
    let clients: BTreeSet<u64> = match key.entity_type {
        EntityType::Client => BTreeSet::from([key.id]),
        _ => projects
            .iter()
            .map(|project| project.client_id)
            .filter(|id| graph.find::<Client>(*id).is_some())
            .collect(),
    };
    let links: Vec<Value> = graph
        .edges_from(key)
        .filter(|edge| graph.row(edge.to).is_some())
        .map(|edge| json!({ "via": edge.via, "kind": edge.to.entity_type, "id": edge.to.id }))
        .collect();

    json!({
        "kind": key.entity_type,
        "id": key.id,
        "name": graph.label(key),
        "lifecycle": row["lifecycle"],
        "client_ids": clients,
        "project_ids": projects.iter().map(|project| project.id).collect::<Vec<_>>(),
        "fields": own_fields(row),
        "links": links,
    })
}

/// A row without its id, its lifecycle, and the ids of other rows in Layer8, also among its attributes.
fn own_fields(row: Value) -> Map<String, Value> {
    let Value::Object(mut fields) = row else {
        return Map::new();
    };
    fields.retain(|name, _| !matches!(name.as_str(), "id" | "lifecycle") && !name.ends_with("_id"));
    if let Some(Value::Object(attributes)) = fields.get_mut("attributes") {
        attributes.retain(|name, value| !(name.ends_with("_id") && value.is_number()));
    }

    fields
}
