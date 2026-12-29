use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Person};

#[laravel::input(fills = Person)]
#[validate(authenticated)]
pub struct PersonInput {
    #[validate(max_length(255))]
    name: String,
    active: bool,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Person, table, &request).await
}

pub async fn store(Valid(input): Valid<PersonInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Person { ..&input }).await }).await
}

pub async fn update(mut person: Person, Valid(input): Valid<PersonInput>) -> laravel::Result<Redirect> {
    inventory::updated((&person).into(), &input.details, async {
        update!(person { ..&input }).await
    })
    .await
}

pub async fn destroy(person: Person, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&person, options).await
}
