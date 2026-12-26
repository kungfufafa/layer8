use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};

use crate::graph::{Graph, SelfBackupState};
use crate::models::{Role, User};

pub async fn index(auth: Auth<User>) -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    let is_admin = auth.user().await?.is_some_and(|user| user.role == Role::Admin);
    let self_backup_problems = if is_admin {
        SelfBackupState::load().await?.problems(&graph)
    } else {
        Vec::new()
    };

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            "interruptions" => graph.interruptions(),
            self_backup_problems,
            "directory" => graph.directory(),
        },
    ))
}
