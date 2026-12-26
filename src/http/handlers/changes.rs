pub mod restoration;

use laravel::inertia::{self, Page, props};

use crate::graph::Graph;
use crate::models::Change;

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let changes: Vec<Change> = Change::query()
        .filter(graph.seen_changes().await?)
        .order_by(Change::id.desc())
        .limit(200)
        .get()
        .await?
        .into_iter()
        .map(|change| graph.told(change))
        .collect();
    let restorable: Vec<_> = changes
        .iter()
        .filter(|change| change.is_restorable())
        .map(|change| change.id)
        .collect();

    Ok(inertia::render(
        "Changes/Index",
        props! { changes, restorable, "directory" => graph.directory() },
    ))
}
