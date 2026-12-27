use laravel::prelude::*;

use crate::http::handlers::api::{self, ClientFilter};
use crate::topology::{TopologyModel, build_topology};

pub async fn index(Query(filter): Query<ClientFilter>) -> laravel::Result<Json<TopologyModel>> {
    let graph = api::graph(filter.client.as_deref()).await?;
    let paths = graph.paths();
    let problems = graph.problems(&paths);

    Ok(Json(build_topology(&graph, &paths, &problems, None)))
}
