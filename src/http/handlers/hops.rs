use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Hop, HopCategory, TlsMode};
use crate::rules::HttpLink;

#[laravel::input(fills = Hop)]
#[validate(authenticated)]
pub struct HopInput {
    #[validate(max_length(255))]
    name: String,
    category: HopCategory,
    #[fill(skip)]
    #[validate(max_length(100))]
    kind: Option<String>,
    tls_mode: Option<TlsMode>,
    #[validate(max_length(255))]
    config_location: Option<String>,
    #[validate(max_length(255))]
    managed_by: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Hop, table, &request).await
}

async fn insert(input: &HopInput) -> laravel::Result<Hop> {
    create!(Hop {
        kind: input.kind.as_deref().unwrap_or_default(),
        ..input
    })
    .await
}

pub(crate) async fn create_from(input: &HopInput) -> laravel::Result<Hop> {
    inventory::save_new_entity(&input.details, insert(input)).await
}

pub async fn store(Valid(input): Valid<HopInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, insert(&input)).await
}

pub async fn update(mut hop: Hop, Valid(input): Valid<HopInput>) -> laravel::Result<Redirect> {
    inventory::updated((&hop).into(), &input.details, async {
        update!(hop {
            kind: input.kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(hop: Hop, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&hop, options).await
}
