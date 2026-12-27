use laravel::lang;
use laravel::prelude::*;

use crate::actions::assign_project;
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{Clearance, EntityKey, Project};

#[laravel::input]
#[validate(authenticated)]
pub struct AssignmentInput {
    #[validate(exists(Project::id), label = "project")]
    project_id: u64,
    #[validate(min_items(1), max_items(500))]
    entities: Vec<EntityKey>,
}

pub async fn store(Valid(input): Valid<AssignmentInput>) -> laravel::Result<Redirect> {
    let project = Project::find_or_fail(input.project_id).await?;
    let name = assign_project(&project, &input.entities).await?;
    let name = match Clearance::current()?.limits {
        Some(_) => Graph::visible_now().await?.label((&project).into()),
        None => name,
    };

    toast(&lang::get!(
        ":count items were moved to :project.",
        count = input.entities.len().to_string(),
        project = name
    ))
}
