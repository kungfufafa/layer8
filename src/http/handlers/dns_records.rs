use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions};
use crate::models::{DnsRecord, EntityType, Subdomain};
use crate::rules::DnsTarget;

#[laravel::input(fills = DnsRecord)]
#[validate(authenticated)]
pub struct DnsRecordInput {
    #[validate(exists(Subdomain::id), label = "subdomain")]
    subdomain_id: u64,
    #[transform(uppercase)]
    #[validate(one_of(["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA"]))]
    record_type: String,
    #[validate(max_length(2000), DnsTarget)]
    target: String,
    proxied: Option<bool>,
    #[fill(skip)]
    details: Details,
}

pub async fn index() -> laravel::Result<Page> {
    inventory::page(EntityType::DnsRecord).await
}

pub async fn store(Valid(input): Valid<DnsRecordInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(DnsRecord { ..&input }).await }).await
}

pub async fn update(mut dns_record: DnsRecord, Valid(input): Valid<DnsRecordInput>) -> laravel::Result<Redirect> {
    inventory::updated((&dns_record).into(), &input.details, async {
        update!(dns_record { ..&input }).await
    })
    .await
}

pub async fn destroy(dns_record: DnsRecord, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&dns_record, options).await
}
