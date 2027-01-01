use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules};

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Hop, HopListener, HopRule, Workload};
use crate::rules::HostName;

#[laravel::input(fills = HopRule)]
#[validate(authenticated, rules = Self::rules)]
pub struct HopRuleInput {
    #[validate(exists(HopListener::id), label = "listener")]
    listener_id: u64,
    #[transform(lowercase)]
    #[validate(max_length(253), HostName, label = "host")]
    match_host: Option<String>,
    #[validate(max_length(255), starts_with("/"), label = "path")]
    match_path: Option<String>,
    #[validate(exists(Hop::id), prohibits(target_workload_id), label = "target hop")]
    target_hop_id: Option<u64>,
    #[validate(exists(Workload::id), label = "target workload")]
    target_workload_id: Option<u64>,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    target_port: Option<u16>,
    #[fill(skip)]
    details: Details,
}

impl HopRuleInput {
    /// A rule needs somewhere to send the requests, except one that a sync made without that, which can be
    /// saved as it is.
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        if let Some(id) = inventory::edited(request, EntityType::HopRule) {
            let rule = HopRule::find(id).await?.ok_or_else(|| laravel::abort(404))?;
            let has_target = rule.target_hop_id.is_some() || rule.target_workload_id.is_some();

            if !has_target && rule.is_discovered() {
                return Ok(rules);
            }
        }

        Ok(rules.field("target_hop_id", [Rule::required_without(["target_workload_id"])]))
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::HopRule, table, &request).await
}

pub(crate) async fn create_from(input: &HopRuleInput) -> laravel::Result<HopRule> {
    inventory::save_new_entity(&input.details, async { create!(HopRule { ..input }).await }).await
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
