use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};

use crate::graph::Graph;
use crate::models::{Role, User};

pub async fn index(auth: Auth<User>) -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    let is_admin = auth.user().await?.is_some_and(|user| user.role == Role::Admin);

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            "interruptions" => graph.interruptions(),
            "self_backup_problems" => if is_admin { graph.self_backup_problems() } else { Vec::new() },
            "directory" => graph.directory(),
        },
    ))
}
