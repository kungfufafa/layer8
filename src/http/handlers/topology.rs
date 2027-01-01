pub mod mermaid;
pub mod model;
pub mod view;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::graph::Graph;
use crate::models::{EntityKey, EntityType};
use crate::topology::{self, Focus, Selection, TopologyLayer, View};

/// What is open, hidden, and in focus on the map.
#[laravel::query]
pub struct Filters {
    /// A client or project, such as `project:3`. Left out for everything.
    project: Option<String>,
    #[default]
    open: Vec<String>,
    #[default]
    hidden: Vec<TopologyLayer>,
    subdomain: Option<u64>,
    node: Option<String>,
    #[default]
    reveal: bool,
    #[default]
    problems: bool,
}

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Topology/Index",
        props! { "directory" => graph.directory() },
    ))
}

impl Filters {
    async fn view(self) -> laravel::Result<View> {
        let graph = Graph::visible_with_ages().await?;
        let paths = graph.paths();
        let problems = graph.problems(&paths);
        let selection = Selection {
            scope: scope(&graph, self.project.as_deref())?,
            open: self.open.into_iter().collect(),
            hidden: self.hidden.into_iter().collect(),
            focus: self.subdomain.map(Focus::Subdomain).or(self.node.map(Focus::Node)),
            reveal: self.reveal,
            problems_only: self.problems,
        };

        Ok(topology::view(&graph, &paths, &problems, &selection))
    }
}

fn scope(graph: &Graph, project: Option<&str>) -> laravel::Result<Option<EntityKey>> {
    let Some(project) = project else {
        return Ok(None);
    };
    let key = project.split_once(':').and_then(|(entity_type, id)| {
        let entity_type = match entity_type {
            "client" => EntityType::Client,
            "project" => EntityType::Project,
            _ => return None,
        };

        Some(entity_type.key(id.parse().ok()?))
    });

    key.filter(|key| graph.row(*key).is_some()).or_abort(404).map(Some)
}
