use laravel::inertia::{self, Page, props};

use crate::graph::Graph;

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible_with_ages().await?;
    let problems = graph.problems(&graph.paths());

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            "interruptions" => graph.interruptions(),
            "directory" => graph.directory(),
        },
    ))
}
