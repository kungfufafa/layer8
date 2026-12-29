use std::collections::BTreeSet;

use laravel::numeric::Decimal;
use serde_json::{Map, Value, json};

use crate::graph::Graph;
use crate::graph::split_list;
use crate::models::{
    App, Certificate, Client, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey,
    EntityType, Environment, ExternalService, Hop, HopListener, HopRule, Ip, Lifecycle, Network, Person, Policy,
    Project, Provider, RelationType, Subdomain, Subscription, Team, Workload,
};

/// An item in the words of `docs/api.md`, field by field, so that a column that is renamed or added
/// changes nothing here until someone writes it down. It only points at items that the reader sees.
pub fn item(graph: &Graph, key: EntityKey) -> Value {
    let Some((own, fields)) = fields(graph, key) else {
        return Value::Null;
    };
    let projects: Vec<&Project> = graph
        .effective_projects(key)
        .ids
        .iter()
        .filter_map(|id| graph.find::<Project>(*id))
        .collect();
    let clients: BTreeSet<u64> = match key.entity_type {
        EntityType::Client => BTreeSet::from([key.id]),
        _ => projects.iter().map(|project| project.client_id).collect(),
    };
    let clients: Vec<Value> = clients
        .into_iter()
        .map(|id| pointer(graph, EntityType::Client.key(id)))
        .filter(|client| !client.is_null())
        .collect();
    let projects: Vec<Value> = projects
        .into_iter()
        .map(|project| pointer(graph, project.into()))
        .collect();

    json!({
        "kind": key.entity_type,
        "id": key.id,
        "name": graph.label(key),
        "lifecycle": own.lifecycle,
        "clients": clients,
        "projects": projects,
        "tags": list(own.tags),
        "notes": own.notes,
        "attributes": attributes(own.attributes),
        "fields": fields,
        "links": links(graph, key),
    })
}

/// How an answer names another item, or `null` for one that the reader doesn't see.
pub fn pointer(graph: &Graph, key: EntityKey) -> Value {
    match graph.row(key) {
        Some(_) => json!({ "kind": key.entity_type, "id": key.id, "name": graph.label(key) }),
        None => Value::Null,
    }
}

/// A price, or what something costs in a month, as a script can add it up without losing a cent.
pub fn money(amount: &Decimal, currency: &str) -> Value {
    json!({ "amount": amount.round(2).to_string(), "currency": currency })
}

/// The name that v1 gives a link of one item to another. Links that a column makes are fields instead.
pub fn relation_name(rel_type: RelationType) -> Option<&'static str> {
    Some(match rel_type {
        RelationType::RunsOn => "runs_on",
        RelationType::ReplicaOf => "replica_of",
        RelationType::BindsTo => "binds_to",
        RelationType::DependsOn => "depends_on",
        RelationType::AssignedTo => "assigned_to",
        RelationType::OwnedBy => "owned_by",
        RelationType::RegisteredAt => "registered_at",
        RelationType::DnsHostedAt => "dns_hosted_at",
        RelationType::HostedAt => "hosted_at",
        RelationType::MailAt => "mail_at",
        RelationType::Covers => "covers",
        RelationType::BelongsToProject => return None,
    })
}

/// What every kind has, apart from its own fields.
struct Own<'a> {
    lifecycle: Lifecycle,
    tags: &'a str,
    notes: &'a str,
    attributes: &'a Value,
}

macro_rules! own {
    ($item:expr) => {
        Own {
            lifecycle: $item.lifecycle,
            tags: &$item.tags,
            notes: &$item.notes,
            attributes: &$item.attributes,
        }
    };
}

fn fields<'a>(graph: &'a Graph, key: EntityKey) -> Option<(Own<'a>, Value)> {
    let at = |kind: EntityType, id: Option<u64>| id.map_or(Value::Null, |id| pointer(graph, kind.key(id)));
    let id = key.id;

    Some(match key.entity_type {
        EntityType::Domain => {
            let domain = graph.find::<Domain>(id)?;
            let fields = json!({
                "nameservers": domain.nameservers.as_deref().map(split_list).unwrap_or_default(),
                "owner": domain.owner,
                "renewal_method": domain.auto_renew_method,
                "runbook_url": domain.runbook_url,
                "incident_url": domain.incident_url,
            });
            (own!(domain), fields)
        }
        EntityType::Subdomain => {
            let subdomain = graph.find::<Subdomain>(id)?;
            let fields = json!({
                "hostname": subdomain.hostname,
                "domain": at(EntityType::Domain, subdomain.domain_id),
                "runbook_url": subdomain.runbook_url,
                "incident_url": subdomain.incident_url,
            });
            (own!(subdomain), fields)
        }
        EntityType::DnsRecord => {
            let record = graph.find::<DnsRecord>(id)?;
            let fields = json!({
                "subdomain": at(EntityType::Subdomain, Some(record.subdomain_id)),
                "type": record.record_type,
                "value": record.target,
                "proxied": record.proxied,
            });
            (own!(record), fields)
        }
        EntityType::Ip => {
            let ip = graph.find::<Ip>(id)?;
            let fields = json!({
                "address": ip.address,
                "network": at(EntityType::Network, ip.network_id),
                "exposure": ip.exposure,
            });
            (own!(ip), fields)
        }
        EntityType::Network => {
            let network = graph.find::<Network>(id)?;
            let fields = json!({ "cidr": network.cidr, "gateway": network.gateway, "vlan": network.vlan });
            (own!(network), fields)
        }
        EntityType::Hop => {
            let hop = graph.find::<Hop>(id)?;
            let fields = json!({
                "category": hop.category,
                "type": hop.kind,
                "tls_mode": hop.tls_mode,
                "config_location": hop.config_location,
                "managed_by": hop.managed_by,
                "runbook_url": hop.runbook_url,
                "incident_url": hop.incident_url,
            });
            (own!(hop), fields)
        }
        EntityType::HopListener => {
            let listener = graph.find::<HopListener>(id)?;
            let fields = json!({
                "hop": at(EntityType::Hop, Some(listener.hop_id)),
                "ip": at(EntityType::Ip, listener.ip_id),
                "port": listener.port,
                "protocol": listener.protocol,
            });
            (own!(listener), fields)
        }
        EntityType::HopRule => {
            let rule = graph.find::<HopRule>(id)?;
            let fields = json!({
                "listener": at(EntityType::HopListener, Some(rule.listener_id)),
                "match_host": rule.match_host,
                "match_path": rule.match_path,
                "target_hop": at(EntityType::Hop, rule.target_hop_id),
                "target_workload": at(EntityType::Workload, rule.target_workload_id),
                "target_port": rule.target_port,
            });
            (own!(rule), fields)
        }
        EntityType::Certificate => {
            let certificate = graph.find::<Certificate>(id)?;
            let fields = json!({
                "listener": at(EntityType::HopListener, Some(certificate.listener_id)),
                "hostnames": list(&certificate.hostnames),
                "issuer": certificate.issuer,
                "auto_renew": certificate.auto_renew,
                "renewal_method": certificate.auto_renew_method,
                "expires_on": certificate.expires_at,
            });
            (own!(certificate), fields)
        }
        EntityType::ComputeNode => {
            let server = graph.find::<ComputeNode>(id)?;
            let fields = json!({
                "category": server.category,
                "purpose": server.kind,
                "host_type": server.host_type,
                "environment": at(EntityType::Environment, server.environment_id),
                "provider": at(EntityType::Provider, server.provider_id),
                "provider_ref": server.provider_ref,
                "region": server.location,
                "site": server.site,
                "ownership": server.ownership,
                "addresses": graph.known_addresses(server),
                "apps": apps_on(graph, server),
                "runbook_url": server.runbook_url,
                "incident_url": server.incident_url,
            });
            (own!(server), fields)
        }
        EntityType::App => {
            let app = graph.find::<App>(id)?;
            let fields = json!({
                "version": app.service_version,
                "tier": app.tier,
                "framework": app.framework_kind,
                "runbook_url": app.runbook_url,
                "incident_url": app.incident_url,
            });
            (own!(app), fields)
        }
        EntityType::Deployment => {
            let deployment = graph.find::<Deployment>(id)?;
            let fields = json!({
                "app": at(EntityType::App, Some(deployment.app_id)),
                "environment": at(EntityType::Environment, Some(deployment.environment_id)),
                "location": deployment.location,
                "environment_name": deployment.deployment_environment_name,
            });
            (own!(deployment), fields)
        }
        EntityType::Workload => {
            let workload = graph.find::<Workload>(id)?;
            let fields = json!({
                "deployment": at(EntityType::Deployment, Some(workload.deployment_id)),
                "role": workload.role,
                "runtime_category": workload.runtime_category,
                "runtime": workload.runtime_kind,
                "listen_address": workload.listen_address,
                "listen_port": workload.listen_port,
                "socket": workload.socket,
                "instances": workload.instance_count,
                "min_instances": workload.min_instances,
                "max_instances": workload.max_instances,
                "runbook_url": workload.runbook_url,
                "incident_url": workload.incident_url,
            });
            (own!(workload), fields)
        }
        EntityType::DataStore => {
            let store = graph.find::<DataStore>(id)?;
            let fields = json!({
                "category": store.category,
                "type": store.kind,
                "backup_schedule": store.backup_schedule,
                "backup_target": store.backup_target,
                "last_restore_test": store.last_restore_test,
                "runbook_url": store.runbook_url,
                "incident_url": store.incident_url,
            });
            (own!(store), fields)
        }
        EntityType::DataResource => {
            let resource = graph.find::<DataResource>(id)?;
            let fields = json!({
                "data_store": at(EntityType::DataStore, Some(resource.store_id)),
                "type": resource.kind,
            });
            (own!(resource), fields)
        }
        EntityType::ExternalService => {
            let service = graph.find::<ExternalService>(id)?;
            (own!(service), json!({ "type": service.kind }))
        }
        EntityType::Policy => {
            let policy = graph.find::<Policy>(id)?;
            (
                own!(policy),
                json!({ "category": policy.category, "type": policy.kind }),
            )
        }
        EntityType::Provider => {
            let provider = graph.find::<Provider>(id)?;
            let fields = json!({
                "services": list(&provider.kinds),
                "account": provider.account_label,
                "manage_url": provider.manage_url,
                "access_how": provider.access_how,
                "nameserver_suffixes": provider.ns_hint.as_deref().map(list).unwrap_or_default(),
            });
            (own!(provider), fields)
        }
        EntityType::Subscription => {
            let subscription = graph.find::<Subscription>(id)?;
            let fields = json!({
                "provider": at(EntityType::Provider, subscription.provider_id),
                "service": subscription.service_kind,
                "plan": subscription.plan_name,
                "provider_ref": subscription.provider_ref,
                "starts_on": subscription.starts_on,
                "billing_cycle": subscription.billing_cycle,
                "cycle_months": subscription.cycle_months,
                "price": subscription.price.as_ref().map(|price| money(price, &subscription.currency)),
                "expires_on": subscription.expires_on,
                "auto_renew": subscription.auto_renew,
                "renewal_url": subscription.renewal_url,
                "payment_method": subscription.payment_method,
                "owner": subscription.owner,
            });
            (own!(subscription), fields)
        }
        EntityType::Client => {
            let client = graph.find::<Client>(id)?;
            (own!(client), json!({ "contact": client.contact_pic }))
        }
        EntityType::Project => {
            let project = graph.find::<Project>(id)?;
            (
                own!(project),
                json!({ "client": at(EntityType::Client, Some(project.client_id)) }),
            )
        }
        EntityType::Environment => {
            let environment = graph.find::<Environment>(id)?;
            (own!(environment), json!({ "class": environment.class }))
        }
        EntityType::Team => {
            let team = graph.find::<Team>(id)?;
            (own!(team), json!({}))
        }
        EntityType::Person => {
            let person = graph.find::<Person>(id)?;
            (own!(person), json!({ "active": person.active }))
        }
    })
}

/// The apps that have a process on this server itself.
pub fn apps_on(graph: &Graph, server: &ComputeNode) -> Vec<Value> {
    let apps: BTreeSet<u64> = graph
        .relating(server, RelationType::RunsOn)
        .filter(|key| key.entity_type == EntityType::Workload)
        .filter_map(|key| graph.find::<Workload>(key.id))
        .filter_map(|workload| graph.find::<Deployment>(workload.deployment_id))
        .map(|deployment| deployment.app_id)
        .collect();

    apps.into_iter()
        .map(|id| pointer(graph, EntityType::App.key(id)))
        .filter(|app| !app.is_null())
        .collect()
}

/// The links that start at this item, by the names that `docs/api.md` lists.
fn links(graph: &Graph, key: EntityKey) -> Vec<Value> {
    graph
        .edges_from(key)
        .filter_map(|edge| {
            let relation = match RelationType::named(edge.via) {
                Some(rel_type) => relation_name(rel_type)?,
                None if edge.is_derived() => "points_to",
                None if edge.via == "protects" => "protects",
                None => return None,
            };
            let item = pointer(graph, edge.to);

            (!item.is_null()).then(|| json!({ "relation": relation, "item": item }))
        })
        .collect()
}

pub fn list(text: &str) -> Vec<&str> {
    text.split(',').map(str::trim).filter(|part| !part.is_empty()).collect()
}

/// Its attributes, without the ids of other rows in Layer8, which may be of items the reader doesn't see.
fn attributes(attributes: &Value) -> Map<String, Value> {
    let Value::Object(attributes) = attributes else {
        return Map::new();
    };

    attributes
        .iter()
        .filter(|(name, value)| !(name.ends_with("_id") && value.is_number()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}
