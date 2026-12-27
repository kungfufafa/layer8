use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::http::handlers::api::{self, Params};
use crate::topology::{TopologyEdge, TopologyItem, build_topology};

/// The map of Topologi as places and lines, without how the page draws them.
pub async fn index(request: Request) -> laravel::Result<Json<Value>> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;
    let paths = graph.paths();
    let map = build_topology(&graph, &paths, &graph.problems(&paths), None);

    Ok(Json(json!({
        "nodes": map.items.iter().map(|place| node(&graph, place)).collect::<Vec<_>>(),
        "edges": map.edges.iter().map(edge).collect::<Vec<_>>(),
    })))
}

fn node(graph: &Graph, place: &TopologyItem) -> Value {
    let item = place
        .entity_type
        .zip(place.entity_id)
        .map_or(Value::Null, |(kind, id)| api::pointer(graph, kind.key(id)));

    json!({
        "id": place.id,
        "parent_id": place.parent_id,
        "group": place.group,
        "layer": place.layer,
        "type": place.kind,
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
        "type": line.kind,
        "label": line.label,
        "problem": line.problem,
    })
}
