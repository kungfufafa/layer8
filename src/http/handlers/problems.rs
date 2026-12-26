use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};

use crate::graph::{Graph, admin_problems};
use crate::models::{Role, User};

pub async fn index(auth: Auth<User>) -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    let is_admin = auth.user().await?.is_some_and(|user| user.role == Role::Admin);
    let admin_problems = if is_admin {
        admin_problems(&graph).await?
    } else {
        Vec::new()
    };

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            "interruptions" => graph.interruptions(),
            admin_problems,
            "directory" => graph.directory(),
        },
    ))
}
