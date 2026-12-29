use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::civil::Date;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{DataStore, EntityType};
use crate::rules::HttpLink;

#[laravel::input(fills = DataStore)]
#[validate(authenticated)]
pub struct DataStoreInput {
    #[validate(max_length(255))]
    name: String,
    #[fill(skip)]
    #[validate(max_length(100))]
    kind: Option<String>,
    #[validate(max_length(255))]
    backup_schedule: Option<String>,
    #[validate(max_length(255))]
    backup_target: Option<String>,
    #[validate(today_or_before)]
    last_restore_test: Option<Date>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::DataStore, table, &request).await
}

pub async fn store(Valid(input): Valid<DataStoreInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async {
        create!(DataStore {
            kind: input.kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn update(mut data_store: DataStore, Valid(input): Valid<DataStoreInput>) -> laravel::Result<Redirect> {
    inventory::updated((&data_store).into(), &input.details, async {
        update!(data_store {
            kind: input.kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(data_store: DataStore, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&data_store, options).await
}
