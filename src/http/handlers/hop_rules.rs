use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions};
use crate::models::{EntityType, Hop, HopListener, HopRule, Workload};
use crate::rules::HostName;

#[laravel::input(fills = HopRule)]
#[validate(authenticated)]
pub struct HopRuleInput {
    #[validate(exists(HopListener::id), label = "listener")]
    listener_id: u64,
    #[transform(lowercase)]
    #[validate(max_length(253), HostName, label = "host")]
    match_host: Option<String>,
    #[validate(max_length(255), starts_with("/"), label = "path")]
    match_path: Option<String>,
    #[validate(
        required_without(target_workload_id),
        exists(Hop::id),
        prohibits(target_workload_id),
        label = "target hop"
    )]
    target_hop_id: Option<u64>,
    #[validate(exists(Workload::id), label = "target workload")]
    target_workload_id: Option<u64>,
    #[validate(min_value(1), label = "target port")]
    target_port: Option<u16>,
    #[fill(skip)]
    details: Details,
}

pub async fn index() -> laravel::Result<Page> {
    inventory::page(EntityType::HopRule).await
}

pub async fn store(Valid(input): Valid<HopRuleInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(HopRule { ..&input }).await }).await
}

pub async fn update(mut hop_rule: HopRule, Valid(input): Valid<HopRuleInput>) -> laravel::Result<Redirect> {
    inventory::updated((&hop_rule).into(), &input.details, async {
        update!(hop_rule { ..&input }).await
    })
    .await
}

pub async fn destroy(hop_rule: HopRule, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&hop_rule, options).await
}
