mod balancers;
mod edge;
mod firewall;
mod made_by_host;

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use laravel::model::{create, update};
use laravel::time::civil::Date;
use laravel::{db, lang};
use serde_json::{Value, json};

use crate::actions::relate::wait_for_other_hosts;
use crate::actions::{Maker, delete_entity, parent_domain, relate_from, set_domain_expiry};
use crate::graph::{Difference, DifferenceKind, DifferenceOrigin, Fix, Graph, RuleTarget, diff};
use crate::models::{
    App, BillingCycle, Change, ChangeAction, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment,
    DnsRecord, Domain, EntityKey, EntityType, Environment, EnvironmentClass, Exposure, FieldMeta, FieldState,
    GraphSetting, Hop, HopCategory, HopListener, HopRule, Ip, Lifecycle, LinkedAccount, Origin, Provider, Relation,
    RelationType, ServerConnection, Source, Subdomain, Subscription, TlsMode, Workload,
};
use crate::sources::{ObservedRecord, ObservedServer, ObservedSubscription, ObservedWorkload, is_public};

/// How often an added entity is compared again, to fill in what is only known once it exists.
const MAX_PASSES: usize = 6;
const MAX_SAFE_ROUNDS: usize = 6;

/// Applies safe differences (new and changed items, never deletions) from healthy accounts and
/// connected servers when automatic syncing is enabled. What providers made for their own programs leaves
/// the inventory too.
pub async fn apply_safe_differences() -> laravel::Result<usize> {
    if !GraphSetting::flag("auto_apply_sync", true).await? {
        return Ok(0);
    }

    made_by_host::forget().await?;

    let mut total = 0;

    for _ in 0..MAX_SAFE_ROUNDS {
        let graph = Graph::load().await?;
        let changes = Change::query()
            .filter(Change::entity_type.eq(EntityType::DnsRecord))
            .order_by(Change::id.desc())
            .get()
            .await?;
        let mut dns_history: HashMap<u64, Vec<Change>> = HashMap::new();
        for change in changes {
            if let Some(id) = change.entity_id {
                dns_history.entry(id).or_default().push(change);
            }
        }

        let keys: Vec<String> = graph
            .compare()
            .differences
            .into_iter()
            .filter(|difference| difference.ignored_id.is_none() && difference.kind != DifferenceKind::Gone)
            .filter(|difference| origin_healthy(&graph, difference.origin))
            .filter(|difference| !is_local_dns_edit(difference, &dns_history))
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

/// Whether a person here set the value that a provider reports otherwise, which the sync then keeps.
/// The newest change that set that field tells, so a check or a change to another field doesn't. A
/// rollback hands the field back to whoever set the value that it put back.
fn is_local_dns_edit(difference: &Difference, dns_history: &HashMap<u64, Vec<Change>>) -> bool {
    if difference.entity_type != EntityType::DnsRecord || difference.kind != DifferenceKind::Changed {
        return false;
    }
    let (Some(entity), Some(field)) = (difference.entity, difference.field) else {
        return false;
    };
    let mut put_back = None;

    for change in dns_history.get(&entity.id).into_iter().flatten() {
        let Some(value) = value_set(change, field) else {
            continue;
        };

        if change.action == ChangeAction::Revert {
            put_back = put_back.or(value);
        } else if put_back.zip(value).is_none_or(|(wanted, value)| wanted == value) {
            return change.origin() == Origin::Edit;
        }
    }

    false
}

/// What a change set a field to, or `None` when it didn't set it. Some set every field without
/// saying to what: what a sync added, what a person published, and rows from before diffs were kept.
fn value_set<'a>(change: &'a Change, field: &str) -> Option<Option<&'a Value>> {
    match &change.diff {
        Some(diff) if diff.0.is_empty() && change.source.is_some() => Some(None),
        Some(diff) => diff.0.iter().find(|set| set.field == field).map(|set| Some(&set.after)),
        None => Some(None),
    }
}

/// Makes the inventory agree with the providers for the chosen differences, and returns how many
/// were still there to apply.
pub async fn apply_differences(keys: &[String]) -> laravel::Result<usize> {
    db::transaction(async |_| {
        let mut chosen: HashSet<&str> = keys.iter().map(String::as_str).collect();
        let mut added: HashSet<EntityKey> = HashSet::new();
        let mut updated: HashSet<EntityKey> = HashSet::new();
        let mut summaries = Vec::new();
        let mut applied = 0;
        let before = Graph::load().await?;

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
                            added.extend(Box::pin(apply_from_server(difference, connection)).await?);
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
                    summaries.push((entity, difference.source.to_string(), summary));
                }
            }

            if is_done {
                break;
            }
        }

        let after = Graph::load().await?;
        for (entity, source, summary) in summaries {
            Change::record_from(
                &source,
                entity,
                ChangeAction::Update,
                summary,
                diff(&before, &after, entity),
            )
            .await?;
        }

        Ok(applied)
    })
    .await
}

/// Returns the entity that was added, if any.
async fn apply_from_account(difference: &Difference, account: &LinkedAccount) -> laravel::Result<Option<EntityKey>> {
    let maker = Maker {
        origin: DifferenceOrigin::Account(account.id),
        name: &account.name,
    };
    let added = match &difference.fix {
        Fix::AddDomain(name) => add_domain(name).await?,
        Fix::AddRecord(record) => add_record(record, account).await?,
        Fix::AddIp(address) => Some(add_ip(address).await?),
        Fix::AddServer(server) => add_server(server, account).await?,
        Fix::AddSubscription(subscription) => add_subscription(subscription, account).await?,
        Fix::AddPlatform(name) => Some(edge::add_platform(name, account).await?),
        Fix::AddEdge(name) => Some(edge::add_edge(name, account).await?),
        Fix::AddTunnel { id, name } => Some(edge::add_tunnel(id, name, account).await?),
        Fix::AddGateway(name) => Some(add_gateway(name, account).await?),
        Fix::AddFirewallRule {
            hop_id,
            reference,
            name,
            notes,
        } => Some(firewall::add_rule(*hop_id, reference, name, notes, account).await?),
        Fix::AddBalancer { id, name } => Some(balancers::add_balancer(id, name, account).await?),
        Fix::AddPanelServer {
            reference,
            name,
            address,
            is_cluster,
        } => Some(add_panel_server(reference, name, address.as_deref(), *is_cluster, account).await?),
        Fix::AddProgram {
            platform_id,
            app,
            environment_id,
            program,
        } => Some(edge::add_program(*platform_id, app, *environment_id, program, maker).await?),
        fix => match (add_part(fix, Some(account), maker).await?, difference.entity) {
            (Some(added), _) => Some(added),
            (None, Some(entity)) => return Box::pin(change(entity, fix, Some(account), maker)).await,
            (None, None) => None,
        },
    };

    if let Some(entity) = added {
        record_added(entity, &difference.label, &account.name).await?;
    }

    Ok(added)
}

async fn apply_from_server(
    difference: &Difference,
    connection: &ServerConnection,
) -> laravel::Result<Option<EntityKey>> {
    let maker = Maker {
        origin: DifferenceOrigin::Server(connection.id),
        name: difference.source.as_str(),
    };
    let added = match (add_part(&difference.fix, None, maker).await?, difference.entity) {
        (Some(added), _) => added,
        (None, Some(entity)) => return Box::pin(change(entity, &difference.fix, None, maker)).await,
        (None, None) => return Ok(None),
    };
    record_added(added, &difference.label, maker.name).await?;

    Ok(Some(added))
}

/// Adds what a server and a provider can both report, if that is what it takes. The provider is
/// remembered, so that nobody else says that it's gone.
async fn add_part(fix: &Fix, account: Option<&LinkedAccount>, maker: Maker<'_>) -> laravel::Result<Option<EntityKey>> {
    let discovered = match account {
        Some(account) => json!({ "discovered": true, "account_id": account.id }),
        None => json!({ "discovered": true }),
    };
    let added = match fix {
        Fix::AddIp(address) => add_ip(address).await?,
        Fix::AddProxy {
            server_id,
            name,
            tls_mode,
            config_location,
        } => add_proxy(*server_id, name, *tls_mode, config_location.clone(), account, maker).await?,
        Fix::AddHopListener {
            hop_id,
            ip_id,
            port,
            protocol,
            notes,
        } => {
            let listener = create!(HopListener {
                hop_id: *hop_id,
                ip_id: *ip_id,
                port: *port,
                protocol,
                notes,
                attributes: discovered,
            })
            .await?;

            (&listener).into()
        }
        Fix::AddHopRule {
            listener_id,
            match_host,
            match_path,
            target,
        } => add_hop_rule(*listener_id, match_host.clone(), match_path.clone(), target, discovered).await?,
        Fix::AddWorkload {
            server_id,
            workload,
            is_discovered,
        } => {
            let attributes = if *is_discovered { discovered } else { json!({}) };

            add_workload(*server_id, workload, attributes, maker).await?
        }
        Fix::AddDataStore {
            server_id,
            name,
            kind,
            container,
        } => add_data_store(*server_id, name, kind, container.as_deref(), discovered, maker).await?,
        Fix::AddDataResource { store_id, name, kind } => {
            let resource = create!(DataResource {
                store_id: *store_id,
                name,
                kind,
                attributes: discovered,
            })
            .await?;

            (&resource).into()
        }
        _ => return Ok(None),
    };

    Ok(Some(added))
}

async fn record_added(entity: EntityKey, name: &str, source: &str) -> laravel::Result<()> {
    let summary = lang::get!(":name was added from :source.", name = name, source = source);
    Change::record_from(source, entity, ChangeAction::Create, summary, Vec::new()).await?;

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
            let domain_id = parent_domain(&record.hostname, &[]).await?.map(|domain| domain.id);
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
    let ip = Ip::first_or_create(
        Ip::address.eq(address) & Ip::network_scope.eq(0),
        create!(Ip { address, exposure }),
    )
    .await?;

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

    // Something that is paid for as long as it's there has no day that it ends on...
    if subscription.expires_on.is_none() && subscription.auto_renew == Some(true) {
        FieldMeta::mark(&subscription, "general", "expires_on", FieldState::NotApplicable).await?;
    }

    Ok(Some((&subscription).into()))
}

async fn add_gateway(name: &str, account: &LinkedAccount) -> laravel::Result<EntityKey> {
    let hop = create!(Hop {
        name,
        category: HopCategory::Forwarding,
        kind: "nat",
        managed_by: account.source.name().to_lowercase(),
        attributes: json!({ "account_id": account.id }),
    })
    .await?;
    // It passes requests on without looking into them...
    FieldMeta::mark(&hop, "general", "tls_mode", FieldState::NotApplicable).await?;

    Ok((&hop).into())
}

/// Adds a server without a provider, because a panel only knows what runs on it.
async fn add_panel_server(
    reference: &str,
    name: &str,
    address: Option<&str>,
    is_cluster: bool,
    account: &LinkedAccount,
) -> laravel::Result<EntityKey> {
    let mut attributes = public_ip(address.filter(|address| is_public(address)));
    attributes["account_id"] = json!(account.id);
    attributes["panel_ref"] = json!(reference);

    let server = if is_cluster {
        create!(ComputeNode {
            name,
            category: ComputeCategory::Cluster,
            kind: "kubernetes",
            attributes,
        })
        .await?
    } else {
        create!(ComputeNode {
            name,
            category: ComputeCategory::Host,
            attributes,
        })
        .await?
    };

    Ok((&server).into())
}

async fn add_proxy(
    server_id: u64,
    name: &str,
    tls_mode: Option<TlsMode>,
    config_location: Option<String>,
    account: Option<&LinkedAccount>,
    maker: Maker<'_>,
) -> laravel::Result<EntityKey> {
    let server = ComputeNode::find_or_fail(server_id).await?;
    let kind = if server.category == ComputeCategory::Cluster {
        "ingress"
    } else {
        "reverse_proxy"
    };
    let hop = create!(Hop {
        name,
        category: HopCategory::Proxy,
        kind,
        tls_mode,
        config_location,
        managed_by: account.map_or("ssh".to_owned(), |account| account.source.name().to_lowercase()),
    })
    .await?;
    relate_from(maker, &hop, RelationType::RunsOn, &server).await?;

    Ok((&hop).into())
}

async fn add_hop_rule(
    listener_id: u64,
    match_host: Option<String>,
    match_path: Option<String>,
    target: &RuleTarget,
    mut attributes: Value,
) -> laravel::Result<EntityKey> {
    if let Some(service) = &target.service {
        attributes["service"] = json!(service);
    }
    let rule = create!(HopRule {
        listener_id,
        match_host,
        match_path,
        target_hop_id: target.hop_id,
        target_workload_id: target.workload_id,
        target_port: target.port,
        attributes,
    })
    .await?;

    Ok((&rule).into())
}

async fn add_workload(
    server_id: u64,
    observed: &ObservedWorkload,
    attributes: Value,
    maker: Maker<'_>,
) -> laravel::Result<EntityKey> {
    let server = ComputeNode::find_or_fail(server_id).await?;
    let deployment = deployment_for(
        &observed.service_name,
        observed.framework_kind.clone(),
        server.environment_id,
    )
    .await?;

    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        runtime_category: "runtime",
        runtime_kind: &observed.runtime_kind,
        listen_address: observed.listen_address.clone(),
        listen_port: observed.listen_port,
        socket: observed.socket.clone(),
        attributes,
    })
    .await?;
    relate_from(maker, &workload, RelationType::RunsOn, &server).await?;

    Ok((&workload).into())
}

/// Finds or adds an app in an environment, which is production unless something else is known.
async fn deployment_for(
    name: &str,
    framework_kind: Option<String>,
    environment_id: Option<u64>,
) -> laravel::Result<Deployment> {
    let environment_id = match environment_id {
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

    let app = match App::query().filter(App::service_name.eq(name)).first().await? {
        Some(app) => app,
        None => {
            create!(App {
                service_name: name,
                framework_kind,
            })
            .await?
        }
    };

    match Deployment::query()
        .filter(Deployment::app_id.eq(app.id) & Deployment::environment_id.eq(environment_id))
        .first()
        .await?
    {
        Some(deployment) => Ok(deployment),
        None => Ok(create!(Deployment {
            app: &app,
            environment_id,
        })
        .await?),
    }
}

async fn add_data_store(
    server_id: u64,
    name: &str,
    kind: &str,
    container: Option<&str>,
    mut attributes: Value,
    maker: Maker<'_>,
) -> laravel::Result<EntityKey> {
    attributes["server_id"] = json!(server_id);
    if let Some(container) = container {
        attributes["container"] = json!(container);
    }
    let store = create!(DataStore { name, kind, attributes }).await?;
    relate_from(
        maker,
        &store,
        RelationType::RunsOn,
        EntityType::ComputeNode.key(server_id),
    )
    .await?;

    if store.is_kept_by_provider() {
        FieldMeta::mark(&store, "general", "backup_schedule", FieldState::NotApplicable).await?;
    }

    Ok((&store).into())
}

/// Returns the subscription that was added for a domain, if any.
async fn change(
    entity: EntityKey,
    fix: &Fix,
    account: Option<&LinkedAccount>,
    maker: Maker<'_>,
) -> laravel::Result<Option<EntityKey>> {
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
        EntityType::ComputeNode => {
            change_server(ComputeNode::find_or_fail(entity.id).await?, fix, account, maker).await
        }
        EntityType::Subscription => {
            change_subscription(Subscription::find_or_fail(entity.id).await?, fix, account, maker).await
        }
        EntityType::Hop => change_hop(Hop::find_or_fail(entity.id).await?, fix, maker).await,
        EntityType::HopListener => change_listener(HopListener::find_or_fail(entity.id).await?, fix).await,
        EntityType::HopRule => change_rule(HopRule::find_or_fail(entity.id).await?, fix).await,
        EntityType::Policy => firewall::change_policy(entity.id, fix).await,
        EntityType::App => change_app(App::find_or_fail(entity.id).await?, fix).await,
        EntityType::Deployment => change_deployment(Deployment::find_or_fail(entity.id).await?, fix, maker).await,
        EntityType::Workload => change_workload(Workload::find_or_fail(entity.id).await?, fix, maker).await,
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
    let maker = Maker {
        origin: DifferenceOrigin::Account(account.id),
        name: &account.name,
    };
    relate_from(maker, domain, role, &provider).await?;

    Ok(())
}

async fn change_record(mut record: DnsRecord, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetTarget(target) => update!(record { target }).await,
        Fix::SetProxied(proxied) => update!(record { proxied: *proxied }).await,
        _ => Ok(()),
    }
}

async fn change_server(
    mut server: ComputeNode,
    fix: &Fix,
    account: Option<&LinkedAccount>,
    maker: Maker<'_>,
) -> laravel::Result<()> {
    match fix {
        Fix::SetAddress(address) => {
            let attributes = server.attributes_at(Some(address));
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
        Fix::SetHost(host) => set_host((&server).into(), *host, maker).await,
        Fix::AddHost(host) => relate_from(maker, &server, RelationType::RunsOn, *host)
            .await
            .map(|_| ()),
        Fix::Decommission => {
            update!(server {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn set_host(entity: EntityKey, host: EntityKey, maker: Maker<'_>) -> laravel::Result<()> {
    Box::pin(wait_for_other_hosts(entity, RelationType::RunsOn)).await?;

    let hosts = Relation::rel_type.eq(RelationType::RunsOn)
        & Relation::from_type.eq(entity.entity_type)
        & Relation::from_id.eq(entity.id);
    Relation::query().filter(hosts).delete().await?;
    relate_from(maker, entity, RelationType::RunsOn, host).await?;

    Ok(())
}

async fn change_hop(mut hop: Hop, fix: &Fix, maker: Maker<'_>) -> laravel::Result<()> {
    match fix {
        Fix::SetHopTlsMode(tls_mode) => update!(hop { tls_mode: *tls_mode }).await,
        Fix::SetHopConfig(config_location) => update!(hop { config_location }).await,
        Fix::SetHost(host) => set_host((&hop).into(), *host, maker).await,
        Fix::AddHost(host) => relate_from(maker, &hop, RelationType::RunsOn, *host).await.map(|_| ()),
        Fix::SetTunnel(id) => {
            let mut attributes = hop.attributes.clone();
            attributes["tunnel_id"] = json!(id);
            update!(hop { attributes }).await
        }
        Fix::Decommission => {
            if hop.is_tunnel() || hop.is_load_balancer() {
                edge::retire_rules(&hop).await?;
            }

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
        Fix::Decommission => {
            edge::retire_rules_of(&listener).await?;
            update!(listener {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}

async fn change_rule(mut rule: HopRule, fix: &Fix) -> laravel::Result<()> {
    match fix {
        Fix::SetRuleTarget(target) => {
            let mut attributes = rule.attributes.clone();
            if let Some(service) = &target.service {
                attributes["service"] = json!(service);
            }
            update!(rule {
                target_hop_id: target.hop_id,
                target_workload_id: target.workload_id,
                target_port: target.port,
                attributes,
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

async fn change_deployment(deployment: Deployment, fix: &Fix, maker: Maker<'_>) -> laravel::Result<()> {
    match fix {
        Fix::BindData(resource) => {
            relate_from(maker, &deployment, RelationType::BindsTo, *resource).await?;
            Ok(())
        }
        Fix::DependOn(called) => {
            relate_from(maker, &deployment, RelationType::DependsOn, *called).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

async fn change_workload(mut workload: Workload, fix: &Fix, maker: Maker<'_>) -> laravel::Result<()> {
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
        Fix::SetHost(host) => set_host((&workload).into(), *host, maker).await,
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
    maker: Maker<'_>,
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
            relate_from(maker, &subscription, RelationType::Covers, *entity).await?;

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
        Source::Cpanel | Source::Whm => ("dns_host,web_hosting,email", account.address.as_deref()),
        Source::Digitalocean => ("cloud,vps,dns_host", Some("https://cloud.digitalocean.com")),
        Source::Vultr => ("cloud,vps,dns_host", Some("https://my.vultr.com")),
        Source::Linode => ("cloud,vps,dns_host", Some("https://cloud.linode.com")),
        Source::Hetzner => ("cloud,vps,dns_host", Some("https://console.hetzner.com")),
        Source::Contabo => ("registrar,vps,dns_host", Some("https://my.contabo.com")),
        Source::Idcloudhost => ("cloud,vps", Some("https://console.idcloudhost.com")),
        Source::Namecheap => ("registrar,dns_host", Some("https://ap.www.namecheap.com")),
        Source::Godaddy => ("registrar,dns_host", Some("https://dcc.godaddy.com")),
        Source::Porkbun => ("registrar,dns_host", Some("https://porkbun.com/account/domainsSpeedy")),
        // Nobody pays these, because they are programs on a router or server of one's own...
        Source::Mikrotik
        | Source::Opnsense
        | Source::Pfsense
        | Source::Coolify
        | Source::Dokploy
        | Source::Portainer
        | Source::Kubernetes => ("cloud", account.address.as_deref()),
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
