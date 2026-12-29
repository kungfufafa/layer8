use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::{Rule, Rules};

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{BillingCycle, EntityType, Provider, ServiceKind, Subscription};
use crate::rules::{NoCardNumber, WebAddress};
use crate::support::urls;

#[laravel::input(fills = Subscription)]
#[validate(authenticated, rules = Self::rules)]
pub struct SubscriptionInput {
    #[validate(exists(Provider::id), label = "provider")]
    provider_id: Option<u64>,
    service_kind: ServiceKind,
    #[validate(max_length(255))]
    plan_name: String,
    #[validate(max_length(255))]
    provider_ref: Option<String>,
    starts_on: Option<Date>,
    billing_cycle: Option<BillingCycle>,
    #[validate(required_if(billing_cycle, "multi_year").message("Enter how many months one cycle lasts."), min_value(1), max_value(600))]
    cycle_months: Option<u16>,
    #[validate(min_value(0))]
    price: Option<Decimal>,
    #[transform(uppercase)]
    #[validate(regex(r"\A[A-Z]{3}\z").message("Use a three-letter currency code, such as IDR."))]
    currency: String,
    expires_on: Option<Date>,
    auto_renew: Option<bool>,
    #[fill(skip)]
    #[validate(max_length(2000), WebAddress)]
    renewal_url: Option<String>,
    #[validate(max_length(255), NoCardNumber)]
    payment_method: Option<String>,
    #[validate(max_length(255))]
    owner: Option<String>,
    #[fill(skip)]
    details: Details,
}

impl SubscriptionInput {
    async fn rules(&self, _request: &Request, rules: Rules) -> laravel::Result<Rules> {
        // A date without a start to compare it with is fine...
        Ok(match self.starts_on {
            Some(_) => rules.field("expires_on", [Rule::after_or_equal("starts_on")]),
            None => rules,
        })
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Subscription, table, &request).await
}

pub async fn store(Valid(input): Valid<SubscriptionInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async {
        create!(Subscription {
            renewal_url: input.renewal_url.as_deref().and_then(urls::clean),
            ..&input
        })
        .await
    })
    .await
}

pub async fn update(
    mut subscription: Subscription,
    Valid(input): Valid<SubscriptionInput>,
) -> laravel::Result<Redirect> {
    inventory::updated((&subscription).into(), &input.details, async {
        update!(subscription {
            renewal_url: input.renewal_url.as_deref().and_then(urls::clean),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(subscription: Subscription, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&subscription, options).await
}
