use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{ComputeNode, Lifecycle};

#[model(table = "provider_accounts", hooks)]
#[derive(Deserialize)]
pub struct Provider {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub category: String,
    #[default]
    pub kind: String,
    #[default]
    pub kinds: String,
    pub account_label: Option<String>,
    pub manage_url: Option<String>,
    pub ns_hint: Option<String>,
    pub access_how: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub subscriptions: HasMany<Subscription>,
    #[has_many]
    pub compute_nodes: HasMany<ComputeNode>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Provider: name);

impl Provider {
    pub fn is_isp(&self) -> bool {
        self.kinds.split(',').any(|kind| kind.trim() == "isp")
    }
}

#[model(hooks)]
#[derive(Deserialize)]
pub struct Subscription {
    pub id: u64,
    #[default]
    pub slug: String,
    pub provider_id: Option<u64>,
    pub service_kind: ServiceKind,
    #[default]
    pub plan_name: String,
    pub provider_ref: Option<String>,
    pub starts_on: Option<Date>,
    pub billing_cycle: Option<BillingCycle>,
    pub cycle_months: Option<u16>,
    pub price: Option<Decimal>,
    #[default]
    pub currency: String,
    pub expires_on: Option<Date>,
    pub auto_renew: Option<bool>,
    pub renewal_url: Option<String>,
    pub payment_method: Option<String>,
    pub owner: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub provider: BelongsTo<Option<Provider>>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Subscription: plan_name);

impl Subscription {
    /// Whether the subscription has no end date, because it's free or paid by usage.
    pub fn skips_expiry(&self) -> bool {
        matches!(self.billing_cycle, Some(BillingCycle::UsageBased | BillingCycle::Free))
    }

    pub fn monthly_price(&self) -> Option<Decimal> {
        let price = self.price.clone();

        match self.billing_cycle? {
            // What is used has no price of its own, so this is what the bill comes to in a month...
            BillingCycle::Monthly | BillingCycle::UsageBased => price,
            BillingCycle::Quarterly => Some(price? / Decimal::from(3)),
            BillingCycle::Yearly => Some(price? / Decimal::from(12)),
            BillingCycle::MultiYear => {
                let months = self.cycle_months.filter(|&months| months > 0)?;

                Some(price? / Decimal::from(i64::from(months)))
            }
            BillingCycle::Free => Some(Decimal::from(0)),
            BillingCycle::OneTime => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Domain,
    Vps,
    SharedHosting,
    CloudAccount,
    CloudResource,
    Dedicated,
    Colocation,
    Cdn,
    Email,
    Certificate,
    License,
    IspLink,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BillingCycle {
    Monthly,
    Quarterly,
    Yearly,
    MultiYear,
    UsageBased,
    Free,
    OneTime,
}

#[factory(Provider)]
pub struct ProviderFactory;

impl ProviderFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Provider> {
        create!(Provider {
            name: fake.company(),
            category: "provider",
        })
    }
}
