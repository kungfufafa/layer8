use laravel::inertia::Page;
use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{Details, protect};
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityKey, EntityType, Policy};

#[laravel::input(fills = Policy)]
#[validate(authenticated)]
pub struct PolicyInput {
    #[validate(max_length(255))]
    name: String,
    #[validate(max_length(100))]
    category: String,
    #[fill(skip)]
    #[serde(default)]
    #[validate(max_items(200))]
    targets: Vec<EntityKey>,
    #[fill(skip)]
    details: Details,
}

impl PolicyInput {
    async fn attach_to(&self, policy: &Policy) -> laravel::Result<()> {
        for target in &self.targets {
            if !target.entity_type.can_be_protected() || !target.exists().await? {
                invalid!(targets => lang::get!("A policy can't be attached to this item."));
            }
        }

        protect(policy.id, &self.targets).await
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Policy, table, &request).await
}

pub async fn store(Valid(input): Valid<PolicyInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async {
        let policy = create!(Policy { ..&input }).await?;
        input.attach_to(&policy).await?;

        Ok(policy)
    })
    .await
}

pub async fn update(mut policy: Policy, Valid(input): Valid<PolicyInput>) -> laravel::Result<Redirect> {
    inventory::updated((&policy).into(), &input.details, async {
        update!(policy { ..&input }).await?;
        input.attach_to(&policy).await
    })
    .await
}

pub async fn destroy(policy: Policy, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&policy, options).await
}
