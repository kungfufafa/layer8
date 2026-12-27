use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Team};

#[laravel::input(fills = Team)]
#[validate(authenticated)]
pub struct TeamInput {
    #[validate(max_length(255))]
    name: String,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Team, table, &request).await
}

pub async fn store(Valid(input): Valid<TeamInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Team { ..&input }).await }).await
}

pub async fn update(mut team: Team, Valid(input): Valid<TeamInput>) -> laravel::Result<Redirect> {
    inventory::updated((&team).into(), &input.details, async {
        update!(team { ..&input }).await
    })
    .await
}

pub async fn destroy(team: Team, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&team, options).await
}
