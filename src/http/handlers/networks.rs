use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Network};
use crate::rules::CidrRange;

#[laravel::input(fills = Network)]
#[validate(authenticated)]
pub struct NetworkInput {
    #[validate(max_length(255))]
    name: String,
    #[validate(CidrRange, label = "CIDR")]
    cidr: Option<String>,
    #[validate(ip)]
    gateway: Option<String>,
    #[validate(max_length(50), label = "VLAN")]
    vlan: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Network, table, &request).await
}

pub async fn store(Valid(input): Valid<NetworkInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Network { ..&input }).await }).await
}

pub async fn update(mut network: Network, Valid(input): Valid<NetworkInput>) -> laravel::Result<Redirect> {
    inventory::updated((&network).into(), &input.details, async {
        update!(network { ..&input }).await
    })
    .await
}

pub async fn destroy(network: Network, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&network, options).await
}
