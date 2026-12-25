use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use laravel::model::{create, update};
use laravel::time::civil::Date;
use laravel::{db, lang};
use serde_json::{Value, json};

use crate::actions::{delete_entity, parent_domain, relate, set_domain_expiry};
use crate::graph::{Difference, DifferenceKind, DifferenceOrigin, Fix, Graph};
use crate::models::{
    App, BillingCycle, Change, ChangeAction, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment,
    DnsRecord, Domain, EntityKey, EntityType, Environment, EnvironmentClass, Exposure, GraphSetting, Hop, HopCategory,
    HopListener, HopRule, Ip, Lifecycle, LinkedAccount, Provider, Relation, RelationType, ServerConnection, Source,
    Subdomain, Subscription, TlsMode, Workload,
};
use crate::sources::{ObservedRecord, ObservedServer, ObservedSubscription, ObservedWorkload};

/// How often an added entity is compared again, to fill in what is only known once it exists.
const MAX_PASSES: usize = 6;
const MAX_SAFE_ROUNDS: usize = 6;

/// Applies safe differences (new and changed items, never deletions) from healthy accounts and
/// connected servers when automatic syncing is enabled.
pub async fn apply_safe_differences() -> laravel::Result<usize> {
    if !GraphSetting::flag("auto_apply_sync", true).await? {
        return Ok(0);
    }

    let mut total = 0;

    for _ in 0..MAX_SAFE_ROUNDS {
        let graph = Graph::load().await?;
        let changes = Change::query()
            .filter(Change::entity_type.eq(EntityType::DnsRecord))
            .order_by(Change::id.desc())
            .get()
            .await?;
        let mut latest_dns: HashMap<u64, Change> = HashMap::new();
        for change in changes {
            if let Some(id) = change.entity_id {
                latest_dns.entry(id).or_insert(change);
            }
        }

        let keys: Vec<String> = graph
            .compare()
            .differences
            .into_iter()
            .filter(|difference| difference.ignored_id.is_none() && difference.kind != DifferenceKind::Gone)
            .filter(|difference| origin_healthy(&graph, difference.origin))
            .filter(|difference| !is_local_dns_edit(difference, &latest_dns))
            .map(|difference| difference.key)
            .collect();

        if keys.is_empty() {
            break;
        }

        let applied = Box::pin(apply_differences(&keys)).await?;
        total += applied;
        if applied == 0 {
            break;
        }
    }

    Ok(total)
}

fn origin_healthy(graph: &Graph, origin: DifferenceOrigin) -> bool {
    match origin {
        DifferenceOrigin::Account(id) => graph
            .accounts
            .iter()
            .find(|account| account.id == id)
            .is_some_and(|account| account.failure.is_none()),
        DifferenceOrigin::Server(id) => graph
            .connections
            .iter()
            .find(|connection| connection.id == id)
            .is_some_and(|connection| connection.failure.is_none()),
    }
}

fn is_local_dns_edit(difference: &Difference, latest_dns: &HashMap<u64, Change>) -> bool {
    if difference.entity_type != EntityType::DnsRecord || difference.kind != DifferenceKind::Changed {
        return false;
    }

    difference.entity.is_some_and(|entity| {
        latest_dns.get(&entity.id).is_some_and(|change| {
            !change.changed_by.is_empty()
                && change.action == ChangeAction::Update
                && change.summary == lang::get!(":name was updated.", name = difference.label)
        })
    })
}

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
                let is_new = difference
                    .entity
                    .or(difference.parent)
                    .is_some_and(|entity| added.contains(&entity));

                if !is_chosen && !is_new {
                    continue;
                }

                is_done = false;
                applied += usize::from(is_chosen);
                match difference.origin {
                    DifferenceOrigin::Account(id) => {
                        if let Some(account) = graph.accounts.iter().find(|account| account.id == id) {
                            added.extend(Box::pin(apply_from_account(difference, account)).await?);
                        }
                    }
                    DifferenceOrigin::Server(id) => {
                        if let Some(connection) = graph.connections.iter().find(|connection| connection.id == id) {
                            added
                                .extend(Box::pin(apply_from_server(difference, connection, &difference.source)).await?);
                        }
                    }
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
async fn apply_from_account(difference: &Difference, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    let added = match &difference.fix {
        Fix::AddDomain(name) => add_domain(name).await?,
        Fix::AddRecord(record) => add_record(record, account).await?,
        Fix::AddIp(address) => Some(add_ip(address).await?),
        Fix::AddServer(server) => add_server(server, account).await?,
        Fix::AddSubscription(subscription) => add_subscription(subscription, account).await?,
        fix => {
            return match difference.entity {
                Some(entity) => Box::pin(change(entity, fix, Some(account))).await,
                None => Ok(None),
            };
        }
    };

    if let Some(entity) = added {
        record_added(entity, &difference.label, &account.name).await?;
    }

    Ok(added)
}

async fn apply_from_server(
    difference: &Difference,
    _connection: &ServerConnection,
    source: &str,
) -> laravel::Result<Option<EntityKey>> {
    let added = match &difference.fix {
        Fix::AddIp(address) => Some(add_ip(address).await?),
        Fix::AddProxy {
            server_id,
            name,
            tls_mode,
            config_location,
        } => Some(add_proxy(*server_id, name, *tls_mode, config_location.clone()).await?),
        Fix::AddHopListener { hop_id, ip_id, port } => Some(add_hop_listener(*hop_id, *ip_id, *port).await?),
        Fix::AddHopRule {
            listener_id,
            match_host,
            match_path,
            target_workload_id,
            target_port,
        } => Some(
            add_hop_rule(
                *listener_id,
                match_host.clone(),
                match_path.clone(),
                *target_workload_id,
                *target_port,
            )
            .await?,
        ),
        Fix::AddWorkload { server_id, workload } => Some(add_workload(*server_id, workload).await?),
        Fix::AddDataStore {
            server_id,
            name,
            kind,
            container,
        } => Some(add_data_store(*server_id, name, kind, container.as_deref()).await?),
        Fix::AddDataResource { store_id, name, kind } => Some(add_data_resource(*store_id, name, kind).await?),
        fix => {
            return match difference.entity {
                Some(entity) => Box::pin(change(entity, fix, None)).await,
                None => Ok(None),
            };
        }
    };

    if let Some(entity) = added {
        record_added(entity, &difference.label, source).await?;
    }

    Ok(added)
}

async fn record_added(entity: EntityKey, name: &str, source: &str) -> laravel::Result<()> {
    let summary = lang::get!(":name was added from :source.", name = name, source = source);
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
            record_added((&subdomain).into(), &subdomain.hostname, &account.name).await?;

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

async fn add_proxy(
    server_id: u64,
    name: &str,
    tls_mode: Option<TlsMode>,
    config_location: Option<String>,
) -> laravel::Result<EntityKey> {
    let server = ComputeNode::find_or_fail(server_id).await?;
    let hop = create!(Hop {
        name,
        category: HopCategory::Proxy,
        kind: "reverse_proxy",
        tls_mode,
        config_location,
        managed_by: "ssh",
    })
    .await?;
    relate(&hop, RelationType::RunsOn, &server).await?;

    Ok((&hop).into())
}

async fn add_hop_listener(hop_id: u64, ip_id: u64, port: u16) -> laravel::Result<EntityKey> {
    let listener = create!(HopListener {
        hop_id,
        ip_id,
        port,
        protocol: "tcp",
    })
    .await?;

    Ok((&listener).into())
}

async fn add_hop_rule(
    listener_id: u64,
    match_host: Option<String>,
    match_path: Option<String>,
    target_workload_id: Option<u64>,
    target_port: Option<u16>,
) -> laravel::Result<EntityKey> {
    let rule = create!(HopRule {
        listener_id,
        match_host,
        match_path,
        target_workload_id,
        target_port,
        attributes: json!({ "discovered": true }),
    })
    .await?;

    Ok((&rule).into())
}

async fn add_workload(server_id: u64, observed: &ObservedWorkload) -> laravel::Result<EntityKey> {
    let server = ComputeNode::find_or_fail(server_id).await?;
    let env_id = match server.environment_id {
        Some(id) => id,
        None => {
            if let Some(env) = Environment::query()
                .filter(Environment::class.eq(EnvironmentClass::Prod))
                .order_by(Environment::id)
                .first()
                .await?
            {
                env.id
            } else {
                Environment::first_or_create(
                    Environment::name.eq("Production"),
                    create!(Environment {
                        class: EnvironmentClass::Prod,
                        ..
                    }),
                )
                .await?
                .id
            }
        }
    };

    let app = match App::query()
        .filter(App::service_name.eq(&observed.service_name))
        .first()
        .await?
    {
        Some(app) => app,
        None => {
            create!(App {
                service_name: &observed.service_name,
                framework_kind: observed.framework_kind.clone(),
            })
            .await?
        }
    };

    let deployment = match Deployment::query()
        .filter(Deployment::app_id.eq(app.id) & Deployment::environment_id.eq(env_id))
        .first()
        .await?
    {
        Some(deployment) => deployment,
        None => {
            create!(Deployment {
                app: &app,
                environment_id: env_id,
            })
            .await?
        }
    };

    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        runtime_category: "runtime",
        runtime_kind: &observed.runtime_kind,
        listen_address: observed.listen_address.clone(),
        listen_port: observed.listen_port,
        socket: observed.socket.clone(),
        attributes: json!({ "discovered": true }),
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &server).await?;

    Ok((&workload).into())
}

async fn add_data_store(server_id: u64, name: &str, kind: &str, container: Option<&str>) -> laravel::Result<EntityKey> {
    let mut attributes = json!({
        "discovered": true,
        "server_id": server_id,
    });
    if let Some(container) = container {
        attributes["container"] = json!(container);
    }
    let store = create!(DataStore { name, kind, attributes }).await?;
    relate(&store, RelationType::RunsOn, EntityType::ComputeNode.key(server_id)).await?;

    Ok((&store).into())
}

async fn add_data_resource(store_id: u64, name: &str, kind: &str) -> laravel::Result<EntityKey> {
    let resource = create!(DataResource {
        store_id,
        name,
        kind,
        attributes: json!({ "discovered": true }),
    })
    .await?;

    Ok((&resource).into())
}

/// Returns the subscription that was added for a domain, if any.
async fn change(entity: EntityKey, fix: &Fix, account: Option<&LinkedAccount>) -> laravel::Result<Option<EntityKey>> {
    if matches!(fix, Fix::Delete) {
        delete_entity(entity, true).await?;

        return Ok(None);
    }

    match entity.entity_type {
        EntityType::Domain => {
            if let Some(account) = account {
                return change_domain(Domain::find_or_fail(entity.id).await?, fix, account).await;
            }
            Ok(())
        }
        EntityType::DnsRecord => change_record(DnsRecord::find_or_fail(entity.id).await?, fix).await,
        EntityType::ComputeNode => change_server(ComputeNode::find_or_fail(entity.id).await?, fix, account).await,
        EntityType::Subscription => {
            change_subscription(Subscription::find_or_fail(entity.id).await?, fix, account).await
        }
        EntityType::Hop => change_hop(Hop::find_or_fail(entity.id).await?, fix).await,
        EntityType::HopListener => change_listener(HopListener::find_or_fail(entity.id).await?, fix).await,
        EntityType::HopRule => change_rule(HopRule::find_or_fail(entity.id).await?, fix).await,
        EntityType::App => change_app(App::find_or_fail(entity.id).await?, fix).await,
        EntityType::Deployment => change_deployment(Deployment::find_or_fail(entity.id).await?, fix).await,
        EntityType::Workload => change_workload(Workload::find_or_fail(entity.id).await?, fix).await,
        EntityType::DataStore => change_data_store(DataStore::find_or_fail(entity.id).await?, fix).await,
        EntityType::DataResource => change_data_resource(DataResource::find_or_fail(entity.id).await?, fix).await,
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

async fn change_server(mut server: ComputeNode, fix: &Fix, account: Option<&LinkedAccount>) -> laravel::Result<()> {
    match fix {
        Fix::SetAddress(address) => {
            let attributes = public_ip(Some(address));
            update!(server { attributes }).await
        }
        Fix::SetProvider => {
            if let Some(account) = account {
                let provider_id = provider_for(account).await?.id;
                return update!(server { provider_id }).await;
            }
            Ok(())
        }
        Fix::SetReference(provider_ref) => update!(server { provider_ref }).await,
        Fix::SetHost(host) => set_host((&server).into(), *host).await,
        Fix::Decommission => {
            update!(server {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn set_host(entity: EntityKey, host: EntityKey) -> laravel::Result<()> {
    let hosts = Relation::rel_type.eq(RelationType::RunsOn)
        & Relation::from_type.eq(entity.entity_type)
        & Relation::from_id.eq(entity.id);
    Relation::query().filter(hosts).delete().await?;
    relate(entity, RelationType::RunsOn, host).await?;

    Ok(())
}

async fn change_hop(mut hop: Hop, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetHopTlsMode(tls_mode) => update!(hop { tls_mode: *tls_mode }).await,
        Fix::SetHopConfig(config_location) => update!(hop { config_location }).await,
        Fix::SetHost(host) => set_host((&hop).into(), *host).await,
        Fix::Decommission => {
            update!(hop {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_listener(mut listener: HopListener, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetListenerIp(ip_id) => update!(listener { ip_id: *ip_id }).await,
        _ => Ok(()),
    }
}

async fn change_rule(mut rule: HopRule, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetRuleTarget {
            target_workload_id,
            target_port,
        } => {
            update!(rule {
                target_workload_id: target_workload_id.or(rule.target_workload_id),
                target_port: target_port.or(rule.target_port),
            })
            .await
        }
        Fix::Decommission => {
            update!(rule {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_app(mut app: App, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetAppFramework(framework_kind) => update!(app { framework_kind }).await,
        _ => Ok(()),
    }
}

async fn change_deployment(deployment: Deployment, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::BindData(resource) => {
            relate(&deployment, RelationType::BindsTo, *resource).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

async fn change_workload(mut workload: Workload, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetWorkloadRuntime(runtime_kind) => update!(workload { runtime_kind }).await,
        Fix::SetWorkloadListen { address, port, socket } => {
            update!(workload {
                listen_address: address.clone(),
                listen_port: *port,
                socket: socket.clone(),
            })
            .await
        }
        Fix::SetHost(host) => set_host((&workload).into(), *host).await,
        Fix::Decommission => {
            update!(workload {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_data_store(mut store: DataStore, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::Decommission => {
            update!(store {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_data_resource(mut resource: DataResource, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::Decommission => {
            update!(resource {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_subscription(
    mut subscription: Subscription,
    fix: &Fix,
    account: Option<&LinkedAccount>,
) -> laravel::Result<()> {
    match fix {
        Fix::SetProvider => {
            if let Some(account) = account {
                let provider_id = provider_for(account).await?.id;
                return update!(subscription { provider_id }).await;
            }
            Ok(())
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
        Source::Cpanel => ("dns_host,web_hosting,email", account.address.as_deref()),
    };
    let provider = create!(Provider {
        name: &account.name,
        category: "provider",
        kinds,
        manage_url
    })
    .await?;
    record_added((&provider).into(), &provider.name, &account.name).await?;

    Ok(provider)
}

fn public_ip(address: Option<&str>) -> Value {
    match address {
        Some(address) => json!({ "recorded_public_ip": address }),
        None => json!({}),
    }
}
