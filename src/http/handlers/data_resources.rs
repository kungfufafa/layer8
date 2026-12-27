use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{DataResource, DataStore, EntityType};

#[laravel::input(fills = DataResource)]
#[validate(authenticated)]
pub struct DataResourceInput {
    #[validate(exists(DataStore::id), label = "data store")]
    store_id: u64,
    #[validate(max_length(255))]
    name: String,
    #[validate(max_length(100))]
    kind: String,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::DataResource, table, &request).await
}

pub async fn store(Valid(input): Valid<DataResourceInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(DataResource { ..&input }).await }).await
}

pub async fn update(
    mut data_resource: DataResource,
    Valid(input): Valid<DataResourceInput>,
) -> laravel::Result<Redirect> {
    inventory::updated((&data_resource).into(), &input.details, async {
        update!(data_resource { ..&input }).await
    })
    .await
}

pub async fn destroy(data_resource: DataResource, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&data_resource, options).await
}
