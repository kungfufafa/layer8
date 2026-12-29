use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, ExternalService};

#[laravel::input(fills = ExternalService)]
#[validate(authenticated)]
pub struct ExternalServiceInput {
    #[validate(max_length(255))]
    name: String,
    #[fill(skip)]
    #[validate(max_length(100))]
    kind: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::ExternalService, table, &request).await
}

pub async fn store(Valid(input): Valid<ExternalServiceInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async {
        create!(ExternalService {
            kind: input.kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn update(
    mut external_service: ExternalService,
    Valid(input): Valid<ExternalServiceInput>,
) -> laravel::Result<Redirect> {
    inventory::updated((&external_service).into(), &input.details, async {
        update!(external_service {
            kind: input.kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(
    external_service: ExternalService,
    Query(options): Query<DeleteOptions>,
) -> laravel::Result<Redirect> {
    inventory::deleted(&external_service, options).await
}
