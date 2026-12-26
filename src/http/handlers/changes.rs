pub mod restoration;

use laravel::inertia::{self, Page, props};

use crate::graph::Graph;
use crate::models::Change;

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let mut changes = Change::query().order_by(Change::id.desc()).limit(200).get().await?;
    // A deleted item, and several at once, can't be told apart from another client's...
    if !graph.sees_everything() {
        changes.retain(|change| {
            change
                .entity_id
                .is_some_and(|id| graph.row(change.entity_type.key(id)).is_some())
        });
    }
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
