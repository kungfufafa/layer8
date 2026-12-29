use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use serde_json::json;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{ComputeCategory, ComputeNode, EntityType, Environment, HostType, Ownership, Provider};
use crate::rules::HttpLink;

#[laravel::input(fills = ComputeNode)]
#[validate(authenticated)]
pub struct ComputeNodeInput {
    #[validate(max_length(255))]
    name: String,
    category: ComputeCategory,
    #[fill(skip)]
    #[validate(max_length(100))]
    kind: Option<String>,
    #[validate(exists(Environment::id), label = "environment")]
    environment_id: Option<u64>,
    host_type: Option<HostType>,
    #[validate(exists(Provider::id), label = "provider")]
    provider_id: Option<u64>,
    #[validate(max_length(100))]
    provider_ref: Option<String>,
    #[validate(max_length(255))]
    location: Option<String>,
    #[validate(max_length(255))]
    site: Option<String>,
    ownership: Option<Ownership>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    #[validate(ip, label = "public IP")]
    recorded_public_ip: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::ComputeNode, table, &request).await
}

async fn insert(input: &ComputeNodeInput) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        kind: input.kind.as_deref().unwrap_or_default(),
        attributes: match &input.recorded_public_ip {
            Some(address) => json!({ "recorded_public_ip": address }),
            None => json!({}),
        },
        ..input
    })
    .await
}

pub(crate) async fn create_from(input: &ComputeNodeInput) -> laravel::Result<ComputeNode> {
    inventory::save_new_entity(&input.details, insert(input)).await
}

pub async fn store(Valid(input): Valid<ComputeNodeInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, insert(&input)).await
}

pub async fn update(mut compute_node: ComputeNode, Valid(input): Valid<ComputeNodeInput>) -> laravel::Result<Redirect> {
    inventory::updated((&compute_node).into(), &input.details, async {
        let attributes = compute_node.attributes_at(input.recorded_public_ip.as_deref());

        update!(compute_node {
            kind: input.kind.as_deref().unwrap_or_default(),
            attributes,
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(compute_node: ComputeNode, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&compute_node, options).await
}
