use laravel::prelude::*;
use serde_json::{Value, json};

use crate::http::handlers::api::{self, ClientFilter};
use crate::topology::{TopologyEdge, TopologyItem, build_topology};

/// The map of Topologi as places and lines, without how the page draws them.
pub async fn index(Query(filter): Query<ClientFilter>) -> laravel::Result<Json<Value>> {
    let graph = api::graph(filter.client.as_deref()).await?;
    let paths = graph.paths();
    let map = build_topology(&graph, &paths, &graph.problems(&paths), None);

    Ok(Json(json!({
        "nodes": map.items.iter().map(node).collect::<Vec<_>>(),
        "edges": map.edges.iter().map(edge).collect::<Vec<_>>(),
    })))
}

fn node(place: &TopologyItem) -> Value {
    let item = place
        .entity_type
        .zip(place.entity_id)
        .map(|(kind, id)| json!({ "kind": kind, "id": id }));

    json!({
        "id": place.id,
        "parent_id": place.parent_id,
        "group": place.group,
        "layer": place.layer,
        "kind": place.kind,
        "name": place.title,
        "detail": place.subtitle,
        "count": place.count,
        "problem": place.problem,
        "item": item,
    })
}

fn edge(line: &TopologyEdge) -> Value {
    json!({
        "source": line.source,
        "target": line.target,
        "kind": line.kind,
        "label": line.label,
        "problem": line.problem,
    })
}
