pub mod restoration;

use laravel::inertia::{self, Page, props};

use crate::graph::Graph;
use crate::models::Change;

pub async fn index() -> laravel::Result<Page> {
    let changes = Change::query().order_by(Change::id.desc()).limit(200).get().await?;
    let restorable: Vec<_> = changes
        .iter()
        .filter(|change| change.is_restorable())
        .map(|change| change.id)
        .collect();
    let graph = Graph::load().await?;

    Ok(inertia::render(
        "Changes/Index",
        props! { changes, restorable, "directory" => graph.directory() },
    ))
}
