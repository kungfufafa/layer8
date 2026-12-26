use laravel::prelude::*;

use crate::graph::Graph;
use crate::http::handlers::topology::scope;
use crate::topology::{TopologyModel, build_topology};

#[laravel::query]
pub struct Filters {
    /// A client or project, such as `project:3`. Left out for everything.
    project: Option<String>,
}

pub async fn show(Query(filters): Query<Filters>) -> laravel::Result<Json<TopologyModel>> {
    let graph = Graph::visible_with_ages().await?;
    let scope = scope(&graph, filters.project.as_deref())?;
    let paths = graph.paths();
    let problems = graph.problems(&paths);

    Ok(Json(build_topology(&graph, &paths, &problems, scope)))
}
