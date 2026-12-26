pub mod applications;

use laravel::inertia::{self, Page, props};

use crate::graph::Graph;
use crate::models::StackTemplate;

pub async fn index() -> laravel::Result<Page> {
    let templates = StackTemplate::query().order_by(StackTemplate::name).get().await?;
    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Templates/Index",
        props! { templates, "directory" => graph.directory() },
    ))
}
