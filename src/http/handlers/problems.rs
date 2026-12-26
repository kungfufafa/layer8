use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};

use crate::graph::{Graph, storage_problems};
use crate::models::{Role, User};

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::load_with_ages().await?;
    let problems = graph.problems(&graph.paths());
    // Until people may be given storages of their own, only admins hear about them...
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
