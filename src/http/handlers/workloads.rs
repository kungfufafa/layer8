use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules};

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{Deployment, EntityType, Workload};
use crate::rules::HttpLink;

#[laravel::input(fills = Workload)]
#[validate(authenticated, rules = Self::rules)]
pub struct WorkloadInput {
    #[validate(exists(Deployment::id), label = "deployment")]
    deployment_id: u64,
    #[validate(max_length(50), alpha_dash)]
    role: String,
    #[fill(skip)]
    #[validate(max_length(100), label = "runtime")]
    runtime_kind: Option<String>,
    #[validate(ip)]
    listen_address: Option<String>,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    listen_port: Option<u16>,
    #[validate(max_length(255))]
    socket: Option<String>,
    #[validate(max_value(100_000))]
    instance_count: Option<u32>,
    #[validate(max_value(100_000), label = "lowest instance count")]
    min_instances: Option<u32>,
    #[validate(max_value(100_000), label = "highest instance count")]
    max_instances: Option<u32>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    details: Details,
}

impl WorkloadInput {
    async fn rules(&self, _request: &Request, rules: Rules) -> laravel::Result<Rules> {
        Ok(match self.min_instances {
            Some(fewest) => rules.field("max_instances", [Rule::min_value(fewest)]),
            None => rules,
        })
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Workload, table, &request).await
}

async fn insert(input: &WorkloadInput) -> laravel::Result<Workload> {
    create!(Workload {
        runtime_category: "runtime",
        runtime_kind: input.runtime_kind.as_deref().unwrap_or_default(),
        ..input
    })
    .await
}

pub(crate) async fn create_from(input: &WorkloadInput) -> laravel::Result<Workload> {
    inventory::save_new_entity(&input.details, insert(input)).await
}

pub async fn store(Valid(input): Valid<WorkloadInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, insert(&input)).await
}

pub async fn update(mut workload: Workload, Valid(input): Valid<WorkloadInput>) -> laravel::Result<Redirect> {
    inventory::updated((&workload).into(), &input.details, async {
        update!(workload {
            runtime_category: "runtime",
            runtime_kind: input.runtime_kind.as_deref().unwrap_or_default(),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(workload: Workload, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&workload, options).await
}
