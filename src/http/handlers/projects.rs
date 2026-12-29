use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{Client, EntityType, Project};

#[laravel::input(fills = Project)]
#[validate(authenticated)]
pub struct ProjectInput {
    #[validate(exists(Client::id), label = "client")]
    client_id: u64,
    #[validate(max_length(255))]
    name: String,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Project, table, &request).await
}

pub async fn store(Valid(input): Valid<ProjectInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Project { ..&input }).await }).await
}

pub async fn update(mut project: Project, Valid(input): Valid<ProjectInput>) -> laravel::Result<Redirect> {
    inventory::updated((&project).into(), &input.details, async {
        update!(project { ..&input }).await
    })
    .await
}

pub async fn destroy(project: Project, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&project, options).await
}
