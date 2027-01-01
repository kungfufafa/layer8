use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Hop, HopListener, Ip};

#[laravel::input(fills = HopListener)]
#[validate(authenticated)]
pub struct HopListenerInput {
    #[validate(exists(Hop::id), label = "hop")]
    hop_id: u64,
    #[validate(exists(Ip::id), label = "IP address")]
    ip_id: Option<u64>,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    port: Option<u16>,
    #[validate(one_of(["tcp", "udp"]))]
    protocol: String,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::HopListener, table, &request).await
}

pub(crate) async fn create_from(input: &HopListenerInput) -> laravel::Result<HopListener> {
    inventory::save_new_entity(&input.details, async { create!(HopListener { ..input }).await }).await
}

pub async fn store(Valid(input): Valid<HopListenerInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(HopListener { ..&input }).await }).await
}

pub async fn update(mut hop_listener: HopListener, Valid(input): Valid<HopListenerInput>) -> laravel::Result<Redirect> {
    inventory::updated((&hop_listener).into(), &input.details, async {
        update!(hop_listener { ..&input }).await
    })
    .await
}

pub async fn destroy(hop_listener: HopListener, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&hop_listener, options).await
}
