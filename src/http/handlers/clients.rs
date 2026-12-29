use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{Client, EntityType};

#[laravel::input(fills = Client)]
#[validate(authenticated)]
pub struct ClientInput {
    #[validate(max_length(255))]
    name: String,
    #[validate(max_length(255), label = "contact")]
    contact_pic: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Client, table, &request).await
}

pub async fn store(Valid(input): Valid<ClientInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Client { ..&input }).await }).await
}

pub async fn update(mut client: Client, Valid(input): Valid<ClientInput>) -> laravel::Result<Redirect> {
    inventory::updated((&client).into(), &input.details, async {
        update!(client { ..&input }).await
    })
    .await
}

pub async fn destroy(client: Client, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&client, options).await
}
