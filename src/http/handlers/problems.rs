use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};

use crate::graph::{Graph, storage_problems};
use crate::models::{Role, User};

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible_with_ages().await?;
    let problems = graph.problems(&graph.paths());
    // Only admins can mend a place for backups, so only they hear about one...
    let storages = match user.role {
        Role::Admin => storage_problems().await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            "storage_problems" => storages,
            "interruptions" => graph.interruptions(),
            "directory" => graph.directory(),
        },
    ))
}
