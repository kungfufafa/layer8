use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{App, EntityType};
use crate::rules::HttpLink;

#[laravel::input(fills = App)]
#[validate(authenticated)]
pub struct AppInput {
    #[validate(max_length(255), label = "service name")]
    service_name: String,
    #[validate(max_length(100), label = "version")]
    service_version: Option<String>,
    #[validate(min_value(1), max_value(5))]
    tier: Option<u8>,
    #[validate(max_length(100), label = "framework")]
    framework_kind: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::App, table, &request).await
}

pub(crate) async fn create_from(input: &AppInput) -> laravel::Result<App> {
    inventory::save_new_entity(&input.details, async { create!(App { ..input }).await }).await
}

pub async fn store(Valid(input): Valid<AppInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(App { ..&input }).await }).await
}

pub async fn update(mut app: App, Valid(input): Valid<AppInput>) -> laravel::Result<Redirect> {
    inventory::updated((&app).into(), &input.details, async { update!(app { ..&input }).await }).await
}

pub async fn destroy(app: App, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&app, options).await
}
