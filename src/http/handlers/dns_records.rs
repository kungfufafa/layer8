use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{db, lang};

use crate::actions::{Details, RecordEdit, delete_entity, publish_record};
use crate::http::inventory::{self, Table, toast_of};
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
    /// Whether to change the record at the provider that hosts the DNS too.
    #[serde(default)]
    #[fill(skip)]
    publish: bool,
    #[fill(skip)]
    details: Details,
}

#[laravel::query]
pub struct DeleteOptions {
    #[default]
    force: bool,
    #[default]
    publish: bool,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::DnsRecord, table, &request).await
}

pub(crate) async fn create_from(input: &DnsRecordInput) -> laravel::Result<DnsRecord> {
    inventory::save_new_entity(&input.details, async { create!(DnsRecord { ..input }).await }).await
}

pub async fn store(Valid(input): Valid<DnsRecordInput>) -> laravel::Result<Redirect> {
    let mut published = None;

    let saved = inventory::created(&input.details, async {
        let record = create!(DnsRecord { ..&input }).await?;

        if input.publish {
            published = Some(publish_record(&record, RecordEdit::Added).await?);
        }

        Ok(record)
    })
    .await?;

    match published {
        Some(change) => toast_of(change).await,
        None => Ok(saved),
    }
}

pub async fn update(mut dns_record: DnsRecord, Valid(input): Valid<DnsRecordInput>) -> laravel::Result<Redirect> {
    let is_moved = dns_record.subdomain_id != input.subdomain_id || dns_record.record_type != input.record_type;
    let from = dns_record.target.clone();
    let mut published = None;

    if input.publish && is_moved {
        invalid!(publish => lang::get!(
            "A provider can't rename a record or change its type. Add a new one, then delete this one."
        ));
    }

    let saved = inventory::updated((&dns_record).into(), &input.details, async {
        update!(dns_record { ..&input }).await?;

        if input.publish {
            published = Some(publish_record(&dns_record, RecordEdit::Changed { from: &from }).await?);
        }

        Ok(())
    })
    .await?;

    match published {
        Some(change) => toast_of(change).await,
        None => Ok(saved),
    }
}

pub async fn destroy(dns_record: DnsRecord, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    if !options.publish {
        return inventory::deleted(&dns_record, inventory::DeleteOptions { force: options.force }).await;
    }

    let change = db::transaction(async |_| {
        delete_entity(&dns_record, options.force).await?;
        publish_record(&dns_record, RecordEdit::Removed).await
    })
    .await?;

    toast_of(change).await
}
