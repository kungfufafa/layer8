use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules};

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Environment, EnvironmentClass};

#[laravel::input(fills = Environment)]
#[validate(authenticated, rules = Self::rules)]
pub struct EnvironmentInput {
    #[validate(max_length(255))]
    name: String,
    class: EnvironmentClass,
    #[fill(skip)]
    details: Details,
}

impl EnvironmentInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(Environment::name);

        Ok(rules.field(
            "name",
            [if request.route_is(update) {
                unique.ignore_route::<Environment>("environment")
            } else {
                unique
            }],
        ))
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Environment, table, &request).await
}

pub async fn store(Valid(input): Valid<EnvironmentInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Environment { ..&input }).await }).await
}

pub async fn update(mut environment: Environment, Valid(input): Valid<EnvironmentInput>) -> laravel::Result<Redirect> {
    inventory::updated((&environment).into(), &input.details, async {
        update!(environment { ..&input }).await
    })
    .await
}

pub async fn destroy(environment: Environment, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&environment, options).await
}
