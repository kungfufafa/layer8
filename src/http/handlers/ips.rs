use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Exposure, Ip, Network};

#[laravel::input(fills = Ip)]
#[validate(authenticated)]
pub struct IpInput {
    #[transform(lowercase)]
    #[validate(bail, required, ip, label = "IP address")]
    address: String,
    #[validate(exists(Network::id), label = "network")]
    network_id: Option<u64>,
    exposure: Option<Exposure>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Ip, table, &request).await
}

pub(crate) async fn create_from(input: &IpInput) -> laravel::Result<Ip> {
    inventory::save_new_entity(&input.details, async { create!(Ip { ..input }).await }).await
}

pub async fn store(Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Ip { ..&input }).await }).await
}

pub async fn update(mut ip: Ip, Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    inventory::updated((&ip).into(), &input.details, async { update!(ip { ..&input }).await }).await
}

pub async fn destroy(ip: Ip, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&ip, options).await
}
