use std::collections::{BTreeMap, BTreeSet};

use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use crate::graph::Graph;
use crate::models::{
    BillingCycle, ComputeNode, Domain, EntityKey, EntityType, FieldState, Ip, Ownership, Provider, RelationType,
    ServiceKind, Subscription,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ExpiryBucket {
    Expired,
    Week,
    Month,
    Quarter,
    Later,
    Unknown,
    NotApplicable,
}

impl ExpiryBucket {
    pub fn of(days_left: Option<i64>) -> Self {
        match days_left {
            None => Self::Unknown,
            Some(..0) => Self::Expired,
            Some(0..=7) => Self::Week,
            Some(8..=30) => Self::Month,
            Some(31..=90) => Self::Quarter,
            Some(_) => Self::Later,
        }
    }
}

/// How a server is paid for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    SelfOwned,
    Covered,
    Inherited,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct SubscriptionBilling {
    pub monthly: Option<Decimal>,
    pub days_left: Option<i64>,
    pub bucket: ExpiryBucket,
    pub shares: Vec<Share>,
    pub needs_split: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Share {
    pub project_id: u64,
    pub percent: Decimal,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProjectCost {
    pub monthly: BTreeMap<String, Decimal>,
    /// The IDs of subscriptions that aren't in the amounts, because what they cost in a month isn't filled in.
    pub unpriced: BTreeSet<u64>,
    pub nearest_expiry: Option<Date>,
}

pub struct Ending<'a> {
    pub subscription: &'a Subscription,
    pub days_left: i64,
    /// Whether someone has to renew it soon, because it doesn't renew by itself.
    pub is_due: bool,
}

/// Who looks after a domain, and where to renew it or change its DNS.
#[derive(Clone, Debug, Default, Serialize)]
pub struct DomainCare {
    pub registrar: Option<String>,
    pub dns_host: Option<String>,
    pub hosting: Option<String>,
    pub mail: Option<String>,
    pub registered_on: Option<Date>,
    pub expires_on: Option<Date>,
    pub auto_renew: Option<bool>,
    pub renewal_url: Option<String>,
    pub dns_url: Option<String>,
    pub nameservers_match: Option<bool>,
}

impl Graph {
    pub fn days_left(&self, date: Date) -> i64 {
        self.today
            .until(date)
            .map_or(0, |difference| i64::from(difference.get_days()))
    }

    /// How many days a subscription still lasts, once someone has to renew it. One that renews by itself
    /// only needs that after it didn't.
    pub fn days_left_to_renew(&self, subscription: &Subscription) -> Option<i64> {
        let days = self.days_left(subscription.expires_on?);
        let renews_by_itself = subscription.auto_renew == Some(true) && days >= 0;
        let needs_renewing = days <= self.expiry_warn_days && !renews_by_itself && !subscription.skips_expiry();

        needs_renewing.then_some(days)
    }

    /// The subscriptions that run out within a year or already did, with the first one to end at the top. One
    /// that is paid by use or free never runs out.
    pub fn subscriptions_ending(&self) -> Vec<Ending<'_>> {
        let mut ending: Vec<_> = self
            .running_subscriptions()
            .filter(|subscription| !subscription.skips_expiry())
            .filter_map(|subscription| {
                let days_left = self.days_left(subscription.expires_on?);

                (days_left <= 365).then(|| Ending {
                    subscription,
                    days_left,
                    is_due: self.days_left_to_renew(subscription).is_some(),
                })
            })
            .collect();
        ending.sort_by_key(|ending| ending.days_left);

        ending
    }

    pub fn subscriptions_covering(&self, entity: impl Into<EntityKey>) -> impl Iterator<Item = &Subscription> {
        self.relating(entity, RelationType::Covers)
            .filter_map(|key| self.find::<Subscription>(key.id))
    }

    pub fn domain_subscription(&self, domain: &Domain) -> Option<&Subscription> {
        self.subscriptions_covering(domain)
            .min_by_key(|subscription| subscription.service_kind != ServiceKind::Domain)
    }

    /// What the registration of a domain costs, unless it's paid together with something else.
    pub fn domain_price(&self, domain: &Domain) -> Option<Decimal> {
        self.domain_subscription(domain)
            .filter(|subscription| subscription.service_kind == ServiceKind::Domain)
            .and_then(|subscription| subscription.price.clone())
    }

    /// The internet line of the network that an address belongs to.
    pub fn internet_subscription(&self, ip: &Ip) -> Option<&Subscription> {
        let network = EntityType::Network.key(ip.network_id?);

        self.subscriptions_covering(network)
            .find(|subscription| subscription.service_kind == ServiceKind::IspLink)
    }

    pub fn coverage(&self, server: &ComputeNode) -> Coverage {
        let is_covered = |server: &ComputeNode| self.subscriptions_covering(server).next().is_some();

        if server.ownership == Some(Ownership::SelfOwned) {
            Coverage::SelfOwned
        } else if is_covered(server) {
            Coverage::Covered
        } else if self
            .servers_of(server)
            .into_iter()
            .any(|parent| parent.ownership == Some(Ownership::SelfOwned) || is_covered(parent))
        {
            Coverage::Inherited
        } else {
            Coverage::Unknown
        }
    }

    pub fn billing(&self, subscription: &Subscription) -> SubscriptionBilling {
        let days_left = subscription.expires_on.map(|date| self.days_left(date));
        let states = self.field_states(subscription.into());

        let bucket = if states.get("expires_on") == Some(&FieldState::NotApplicable) {
            ExpiryBucket::NotApplicable
        } else {
            ExpiryBucket::of(days_left)
        };

        let mut shares = self.shares(subscription);

        for share in &mut shares {
            share.percent = share.percent.round(2);
        }

        SubscriptionBilling {
            monthly: subscription.monthly_price().map(|price| price.round(2)),
            days_left,
            bucket,
            shares,
            needs_split: self.needs_split(subscription),
        }
    }

    /// The part of a subscription each project pays: its own percentage, or an equal part.
    fn shares(&self, subscription: &Subscription) -> Vec<Share> {
        let projects = self.effective_projects(subscription).ids;
        let equal = || Decimal::from(100) / Decimal::from(projects.len());

        projects
            .iter()
            .map(|&project_id| Share {
                project_id,
                percent: self.agreed_share(subscription, project_id).unwrap_or_else(equal),
            })
            .collect()
    }

    fn agreed_share(&self, subscription: &Subscription, project_id: u64) -> Option<Decimal> {
        let project = EntityType::Project.key(project_id);
        let relation = self.relation(subscription, RelationType::BelongsToProject, project)?;

        relation.fields["share_pct"].as_str()?.parse().ok()
    }

    fn needs_split(&self, subscription: &Subscription) -> bool {
        let projects = self.effective_projects(subscription).ids;

        projects.len() > 1
            && projects
                .iter()
                .any(|&project_id| self.agreed_share(subscription, project_id).is_none())
    }

    /// The subscriptions that weren't stopped.
    pub fn running_subscriptions(&self) -> impl Iterator<Item = &Subscription> {
        self.subscriptions
            .iter()
            .filter(|&subscription| !self.is_decommissioned(subscription.into()))
    }

    pub fn project_cost(&self, project_id: u64) -> ProjectCost {
        self.cost_of(|subscription| self.percent_for(subscription, |id| id == project_id))
    }

    pub fn client_cost(&self, client_id: u64) -> ProjectCost {
        let projects: BTreeSet<u64> = self
            .projects
            .iter()
            .filter(|project| project.client_id == client_id)
            .map(|project| project.id)
            .collect();

        self.cost_of(|subscription| self.percent_for(subscription, |id| projects.contains(&id)))
    }

    /// What is paid for without a project that it belongs to.
    pub fn cost_without_project(&self) -> ProjectCost {
        self.cost_of(|subscription| self.shares(subscription).is_empty().then(|| Decimal::from(100)))
    }

    pub fn total_cost(&self) -> ProjectCost {
        self.cost_of(|_| Some(Decimal::from(100)))
    }

    /// Whether a subscription costs something every month that nobody filled in yet.
    fn lacks_price(&self, subscription: &Subscription) -> bool {
        subscription.monthly_price().is_none()
            && subscription.billing_cycle != Some(BillingCycle::OneTime)
            && !self.not_applicable(subscription.into()).contains("price")
    }

    /// How much of a subscription some projects pay together, unless it isn't for any of them.
    fn percent_for(&self, subscription: &Subscription, is_meant: impl Fn(u64) -> bool) -> Option<Decimal> {
        self.shares(subscription)
            .into_iter()
            .filter(|share| is_meant(share.project_id))
            .map(|share| share.percent)
            .reduce(|sum, percent| sum + percent)
    }

    fn cost_of(&self, percent_of: impl Fn(&Subscription) -> Option<Decimal>) -> ProjectCost {
        let mut cost = ProjectCost::default();

        for subscription in self.running_subscriptions() {
            let Some(percent) = percent_of(subscription) else {
                continue;
            };

            if let Some(price) = subscription.monthly_price() {
                let total = cost.monthly.entry(subscription.currency.clone()).or_default();
                *total += price * percent / Decimal::from(100);
            } else if self.lacks_price(subscription) {
                cost.unpriced.insert(subscription.id);
            }

            if !subscription.skips_expiry() && subscription.expires_on.is_some() {
                cost.nearest_expiry = cost.nearest_expiry.into_iter().chain(subscription.expires_on).min();
            }
        }

        // The parts of a shared bill are added up again elsewhere, which cents are too rough for...
        for total in cost.monthly.values_mut() {
            *total = total.round(6);
        }

        cost
    }

    pub fn domain_care(&self, domain: &Domain) -> DomainCare {
        let subscription = self.domain_subscription(domain);
        let provider = |role| self.related(domain, role).find_map(|key| self.find::<Provider>(key.id));
        let url = |role, field: &str| {
            let relation = self.relation(domain, role, provider(role)?.into())?;
            relation.fields[field].as_str().map(str::to_owned)
        };
        let name = |provider: Option<&Provider>| provider.map(|provider| provider.name.clone());

        let billed_by = subscription
            .and_then(|subscription| subscription.provider_id)
            .and_then(|id| self.find::<Provider>(id));
        let dns_host = provider(RelationType::DnsHostedAt);

        DomainCare {
            registrar: name(provider(RelationType::RegisteredAt).or(billed_by)),
            dns_host: name(dns_host),
            hosting: name(provider(RelationType::HostedAt)),
            mail: name(provider(RelationType::MailAt)),
            registered_on: subscription.and_then(|subscription| subscription.starts_on),
            expires_on: subscription.and_then(|subscription| subscription.expires_on),
            auto_renew: subscription.and_then(|subscription| subscription.auto_renew),
            renewal_url: subscription
                .and_then(|subscription| subscription.renewal_url.clone())
                .or_else(|| url(RelationType::RegisteredAt, "renewal_url")),
            dns_url: url(RelationType::DnsHostedAt, "dns_url")
                .or_else(|| dns_host.and_then(|provider| provider.manage_url.clone())),
            nameservers_match: dns_host.and_then(|provider| nameservers_match(domain, provider)),
        }
    }
}

/// Whether a domain's nameservers are the ones its DNS host uses, or `None` when that isn't known.
fn nameservers_match(domain: &Domain, provider: &Provider) -> Option<bool> {
    let nameservers = split_list(domain.nameservers.as_deref()?);

    if nameservers.is_empty() {
        return None;
    }

    let all_end_with = |suffixes: &[&str]| {
        nameservers
            .iter()
            .all(|nameserver| suffixes.iter().any(|suffix| nameserver.ends_with(suffix)))
    };
    let mentions = |text: &str, word: &str| text.to_lowercase().contains(word);

    let hints = split_list(provider.ns_hint.as_deref().unwrap_or_default());

    if !hints.is_empty() {
        let suffixes: Vec<&str> = hints.iter().map(|hint| hint.trim_start_matches('.')).collect();

        return Some(all_end_with(&suffixes));
    }

    if [&provider.name, &provider.kinds, &provider.kind]
        .iter()
        .any(|text| mentions(text, "cloudflare"))
    {
        return Some(all_end_with(&[".ns.cloudflare.com"]));
    }

    let is_cpanel = provider.manage_url.as_deref().is_some_and(|url| url.contains(":2083"))
        || mentions(&provider.name, "cpanel")
        || mentions(&provider.notes, "cpanel");

    if is_cpanel
        && nameservers
            .iter()
            .any(|nameserver| nameserver.ends_with(".ns.cloudflare.com"))
    {
        return Some(false);
    }

    None
}

/// Splits text such as `ns1.example.com, ns2.example.com` into lowercase names.
pub fn split_list(text: &str) -> Vec<String> {
    text.split(|separator: char| separator == ',' || separator.is_whitespace())
        .map(|item| item.trim_end_matches('.').to_lowercase())
        .filter(|item| !item.is_empty())
        .collect()
}
