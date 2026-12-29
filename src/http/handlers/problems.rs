use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};

use crate::graph::{Graph, admin_problems, muted_marks};
use crate::models::{Role, User};

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible_with_ages().await?;
    let problems = graph.problems(&graph.paths());
    let admin_problems = match user.role {
        Role::Admin => admin_problems(&graph).await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };
    let interruptions = graph.interruptions();
    let muted = muted_marks(&problems, &admin_problems, &interruptions).await?;

    Ok(inertia::render(
        "Problems/Index",
        props! {
            problems,
            interruptions,
            admin_problems,
            muted,
            "directory" => graph.directory(),
        },
    ))
}
