use std::collections::HashSet;
use std::net::IpAddr;

use laravel::model::{create, update};
use laravel::time::civil::Date;
use laravel::{db, lang};
use serde_json::{Value, json};

use crate::actions::{delete_entity, parent_domain, relate, set_domain_expiry};
use crate::graph::{Difference, Fix, Graph};
use crate::models::{
    BillingCycle, Change, ChangeAction, ComputeCategory, ComputeNode, DnsRecord, Domain, EntityKey, EntityType,
    Exposure, Ip, Lifecycle, LinkedAccount, Provider, Relation, RelationType, Source, Subdomain, Subscription,
};
use crate::sources::{ObservedRecord, ObservedServer, ObservedSubscription};

/// How often an added entity is compared again, to fill in what is only known once it exists.
const MAX_PASSES: usize = 4;

/// Makes the inventory agree with the providers for the chosen differences, and returns how many
/// were still there to apply.
pub async fn apply_differences(keys: &[String]) -> laravel::Result<usize> {
    db::transaction(async |_| {
        let mut chosen: HashSet<&str> = keys.iter().map(String::as_str).collect();
        let mut added: HashSet<EntityKey> = HashSet::new();
        let mut updated: HashSet<EntityKey> = HashSet::new();
        let mut applied = 0;

        for _ in 0..MAX_PASSES {
            let graph = Graph::load().await?;
            let differences = graph.compare().differences;
            let mut is_done = true;

            for difference in &differences {
                let is_chosen = chosen.remove(difference.key.as_str());
                let is_new = difference.entity.is_some_and(|entity| added.contains(&entity));

                if !is_chosen && !is_new {
                    continue;
                }

                is_done = false;
                applied += usize::from(is_chosen);
                if let Some(account) = graph
                    .accounts
                    .iter()
                    .find(|account| account.id == difference.account_id)
                {
                    added.extend(apply(difference, account).await?);
                }

                if let Some(entity) = difference.entity
                    && !is_new
                    && !matches!(difference.fix, Fix::Delete)
                    && updated.insert(entity)
                {
                    let summary = lang::get!(
                        ":name was updated from :source.",
                        name = difference.label,
                        source = difference.source
                    );
                    Change::record(entity, ChangeAction::Update, summary).await?;
                }
            }

            if is_done {
                break;
            }
        }

        Ok(applied)
    })
    .await
}

/// Returns the entity that was added, if any.
async fn apply(difference: &Difference, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    let added = match &difference.fix {
        Fix::AddDomain(name) => add_domain(name).await?,
        Fix::AddRecord(record) => add_record(record, account).await?,
        Fix::AddIp(address) => Some(add_ip(address).await?),
        Fix::AddServer(server) => add_server(server, account).await?,
        Fix::AddSubscription(subscription) => add_subscription(subscription, account).await?,
        fix => {
            return match difference.entity {
                Some(entity) => change(entity, fix, account).await,
                None => Ok(None),
            };
        }
    };

    if let Some(entity) = added {
        record_added(entity, &difference.label, account).await?;
    }

    Ok(added)
}

async fn record_added(entity: EntityKey, name: &str, account: &LinkedAccount) -> laravel::Result<()> {
    let summary = lang::get!(":name was added from :source.", name = name, source = account.name);
    Change::record(entity, ChangeAction::Create, summary).await?;

    Ok(())
}

/// Returns `None` when the domain was added in the meantime, along with one of its records.
async fn add_domain(name: &str) -> laravel::Result<Option<EntityKey>> {
    if Domain::query().filter(Domain::name.eq(name)).exists().await? {
        return Ok(None);
    }

    Ok(Some((&create!(Domain { name }).await?).into()))
}

async fn add_record(record: &ObservedRecord, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    let known = Subdomain::query()
        .filter(Subdomain::hostname.eq(&record.hostname))
        .first()
        .await?;

    let subdomain = match known {
        Some(subdomain) => subdomain,
        None => {
            let domain_id = parent_domain(&record.hostname).await?.map(|domain| domain.id);
            let subdomain = create!(Subdomain {
                hostname: &record.hostname,
                domain_id
            })
            .await?;
            record_added((&subdomain).into(), &subdomain.hostname, account).await?;

            subdomain
        }
    };

    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: &record.record_type,
        target: &record.target,
        proxied: record.proxied,
    })
    .await?;

    Ok(Some((&record).into()))
}

pub(super) async fn add_ip(address: &str) -> laravel::Result<EntityKey> {
    let is_internal = match address.parse() {
        Ok(IpAddr::V4(address)) => address.is_private(),
        Ok(IpAddr::V6(address)) => address.is_unique_local(),
        Err(_) => false,
    };
    let exposure = if is_internal {
        Exposure::Internal
    } else {
        Exposure::Public
    };
    let ip = create!(Ip { address, exposure }).await?;

    Ok((&ip).into())
}

async fn add_server(server: &ObservedServer, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    let server = create!(ComputeNode {
        name: &server.name,
        category: ComputeCategory::Host,
        host_type: server.host_type,
        ownership: server.ownership,
        provider_id: provider_for(account).await?.id,
        provider_ref: server.reference.clone(),
        attributes: public_ip(server.address.as_deref()),
    })
    .await?;

    Ok(Some((&server).into()))
}

async fn add_subscription(
    subscription: &ObservedSubscription,
    account: &LinkedAccount,
) -> laravel::Result<Option<EntityKey>> {
    let subscription = create!(Subscription {
        provider_id: provider_for(account).await?.id,
        provider_ref: &subscription.reference,
        service_kind: subscription.service_kind,
        plan_name: &subscription.plan_name,
        billing_cycle: subscription.billing_cycle,
        cycle_months: subscription.cycle_months,
        price: subscription.price.clone(),
        currency: &subscription.currency,
        expires_on: subscription.expires_on,
        auto_renew: subscription.auto_renew,
    })
    .await?;

    Ok(Some((&subscription).into()))
}

/// Returns the subscription that was added for a domain, if any.
async fn change(entity: EntityKey, fix: &Fix, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    if matches!(fix, Fix::Delete) {
        delete_entity(entity, true).await?;

        return Ok(None);
    }

    match entity.entity_type {
        EntityType::Domain => return change_domain(Domain::find_or_fail(entity.id).await?, fix, account).await,
        EntityType::DnsRecord => change_record(DnsRecord::find_or_fail(entity.id).await?, fix).await,
        EntityType::ComputeNode => change_server(ComputeNode::find_or_fail(entity.id).await?, fix, account).await,
        EntityType::Subscription => {
            change_subscription(Subscription::find_or_fail(entity.id).await?, fix, account).await
        }
        _ => Ok(()),
    }?;

    Ok(None)
}

async fn change_domain(mut domain: Domain, fix: &Fix, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    match fix {
        Fix::SetDomainProvider(role) => set_domain_provider(&domain, *role, account).await?,
        Fix::SetNameservers(nameservers) => update!(domain { nameservers }).await?,
        Fix::SetExpiry(expires_on) => {
            let provider = provider_for(account).await?;
            return set_domain_expiry(&domain, *expires_on, (&provider).into()).await;
        }
        _ => {}
    }

    Ok(None)
}

async fn set_domain_provider(domain: &Domain, role: RelationType, account: &LinkedAccount) -> laravel::Result<()> {
    let provider = provider_for(account).await?;
    let mut relation = relate(domain, role, &provider).await?;

    update!(relation {
        source: &account.name,
        last_verified: laravel::now().date()
    })
    .await
}

async fn change_record(mut record: DnsRecord, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetTarget(target) => update!(record { target }).await,
        Fix::SetProxied(proxied) => update!(record { proxied: *proxied }).await,
        _ => Ok(()),
    }
}

async fn change_server(mut server: ComputeNode, fix: &Fix, account: &LinkedAccount) -> laravel::Result<()> {
    match fix {
        Fix::SetAddress(address) => {
            let attributes = public_ip(Some(address));
            update!(server { attributes }).await
        }
        Fix::SetProvider => {
            let provider_id = provider_for(account).await?.id;
            update!(server { provider_id }).await
        }
        Fix::SetReference(provider_ref) => update!(server { provider_ref }).await,
        Fix::SetHost(host) => set_host(&server, *host).await,
        Fix::Decommission => {
            update!(server {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn set_host(server: &ComputeNode, host: EntityKey) -> laravel::Result<()> {
    let hosts = Relation::rel_type.eq(RelationType::RunsOn)
        & Relation::from_type.eq(EntityType::ComputeNode)
        & Relation::from_id.eq(server.id);
    Relation::query().filter(hosts).delete().await?;
    relate(server, RelationType::RunsOn, host).await?;

    Ok(())
}

async fn change_subscription(
    mut subscription: Subscription,
    fix: &Fix,
    account: &LinkedAccount,
) -> laravel::Result<()> {
    match fix {
        Fix::SetProvider => {
            let provider_id = provider_for(account).await?.id;
            update!(subscription { provider_id }).await
        }
        Fix::SetReference(reference) => {
            update!(subscription {
                provider_ref: reference
            })
            .await
        }
        Fix::SetExpiry(expires_on) => set_expiry(subscription, *expires_on).await,
        Fix::SetAutoRenew(auto_renew) => {
            update!(subscription {
                auto_renew: *auto_renew
            })
            .await
        }
        Fix::SetPrice(price, currency) => {
            update!(subscription {
                price: price.clone(),
                currency
            })
            .await
        }
        Fix::SetCycle(cycle, months) => {
            update!(subscription {
                billing_cycle: *cycle,
                cycle_months: months.filter(|_| *cycle == BillingCycle::MultiYear),
            })
            .await
        }
        Fix::Cover(entity) => {
            relate(&subscription, RelationType::Covers, *entity).await?;

            Ok(())
        }
        Fix::Decommission => {
            update!(subscription {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn set_expiry(mut subscription: Subscription, expires_on: Date) -> laravel::Result<()> {
    update!(subscription { expires_on }).await
}

/// Finds the provider in the inventory that stands for an account, or adds it.
async fn provider_for(account: &LinkedAccount) -> laravel::Result<Provider> {
    let mut account = LinkedAccount::find_or_fail(account.id).await?;
    let graph = Graph::load().await?;

    let provider = match graph.provider_of(&account) {
        Some(provider) => provider.clone(),
        None => add_provider(&account).await?,
    };
    update!(account {
        provider_id: provider.id
    })
    .await?;

    Ok(provider)
}

async fn add_provider(account: &LinkedAccount) -> laravel::Result<Provider> {
    let (kinds, manage_url) = match account.source {
        Source::Hostinger => (
            "registrar,dns_host,web_hosting,cloud",
            Some("https://hpanel.hostinger.com"),
        ),
        Source::Cloudflare => ("dns_host,cdn", Some("https://dash.cloudflare.com")),
        Source::Proxmox => ("cloud", account.address.as_deref()),
    };
    let provider = create!(Provider {
        name: &account.name,
        category: "provider",
        kinds,
        manage_url
    })
    .await?;
    record_added((&provider).into(), &provider.name, account).await?;

    Ok(provider)
}

fn public_ip(address: Option<&str>) -> Value {
    match address {
        Some(address) => json!({ "recorded_public_ip": address }),
        None => json!({}),
    }
}
