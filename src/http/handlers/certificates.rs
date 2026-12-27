use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::civil::Date;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{Certificate, EntityType, HopListener};

#[laravel::input(fills = Certificate)]
#[validate(authenticated)]
pub struct CertificateInput {
    #[validate(exists(HopListener::id), label = "listener")]
    listener_id: u64,
    #[transform(lowercase)]
    #[validate(max_length(2000))]
    hostnames: String,
    #[validate(max_length(255))]
    issuer: Option<String>,
    auto_renew: Option<bool>,
    #[validate(max_length(255))]
    auto_renew_method: Option<String>,
    expires_at: Option<Date>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Certificate, table, &request).await
}

pub async fn store(Valid(input): Valid<CertificateInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Certificate { ..&input }).await }).await
}

pub async fn update(mut certificate: Certificate, Valid(input): Valid<CertificateInput>) -> laravel::Result<Redirect> {
    inventory::updated((&certificate).into(), &input.details, async {
        update!(certificate { ..&input }).await
    })
    .await
}

pub async fn destroy(certificate: Certificate, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&certificate, options).await
}
