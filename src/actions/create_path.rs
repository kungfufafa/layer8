use std::collections::BTreeSet;

use laravel::db;
use laravel::lang;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::{InvalidInput, ValidatesRequest};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::graph::{Excerpt, Graph, StepKind, ensure_within_access};
use crate::http::handlers::{
    apps, compute_nodes, deployments, dns_records, hop_listeners, hop_rules, hops, ips, subdomains, workloads,
};
use crate::http::inventory;
use crate::models::{
    App, Change, ChangeAction, ComputeNode, Deployment, DnsRecord, EntityKey, EntityType, Environment, Hop,
    HopListener, HopRule, Ip, Lifecycle, Network, Project, Subdomain, Workload,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepMode {
    Existing,
    New,
    #[default]
    Skip,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PathWizardInput {
    pub project_id: Option<u64>,
    pub subdomain: SubdomainStep,
    pub dns: DnsStep,
    pub ip: IpStep,
    pub hop: HopStep,
    pub server: ServerStep,
    pub app: AppStep,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SubdomainStep {
    pub mode: StepMode,
    pub subdomain_id: Option<u64>,
    pub hostname: Option<String>,
    pub lifecycle: Option<String>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DnsStep {
    pub mode: StepMode,
    pub dns_record_id: Option<u64>,
    pub record_type: Option<String>,
    pub target: Option<String>,
    pub proxied: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct IpStep {
    pub mode: StepMode,
    pub ip_id: Option<u64>,
    pub address: Option<String>,
    pub network_id: Option<u64>,
    pub exposure: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct HopStep {
    pub mode: StepMode,
    pub hops: Vec<HopEntry>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct HopEntry {
    pub mode: StepMode,
    pub hop_id: Option<u64>,
    pub listener_id: Option<u64>,
    pub ip_id: Option<u64>,
    pub name: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
    pub tls_mode: Option<String>,
    pub config_location: Option<String>,
    pub managed_by: Option<String>,
    pub port: Option<Value>,
    pub protocol: Option<String>,
    pub match_path: Option<String>,
    pub target_port: Option<Value>,
    pub runs_on_server: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ServerStep {
    pub mode: StepMode,
    pub compute_node_id: Option<u64>,
    pub name: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
    pub host_type: Option<String>,
    pub environment_id: Option<u64>,
    pub ownership: Option<String>,
    pub provider_id: Option<u64>,
    pub location: Option<String>,
    pub site: Option<String>,
    pub recorded_public_ip: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AppStep {
    pub mode: StepMode,
    pub workload_id: Option<u64>,
    pub app_id: Option<u64>,
    pub deployment_id: Option<u64>,
    pub service_name: Option<String>,
    pub service_version: Option<String>,
    pub tier: Option<Value>,
    pub framework_kind: Option<String>,
    pub environment_id: Option<u64>,
    pub location: Option<String>,
    pub role: Option<String>,
    pub runtime_kind: Option<String>,
    pub listen_address: Option<String>,
    pub listen_port: Option<Value>,
    pub socket: Option<String>,
    pub instance_count: Option<Value>,
    pub min_instances: Option<Value>,
    pub max_instances: Option<Value>,
}

pub struct CreatedPath {
    pub redirect_to: String,
    pub message: String,
}

struct ResolvedHop<'a> {
    entry: &'a HopEntry,
    hop: Hop,
    listener: HopListener,
}

pub async fn create_path(session: &Session, input: &PathWizardInput) -> laravel::Result<CreatedPath> {
    db::transaction(async |_| {
        if let Some(id) = input.project_id
            && Project::find(id).await?.is_none()
        {
            return Err(step_error(
                "project_id",
                lang::get!("The chosen item could not be found."),
            ));
        }

        let mut made: Vec<EntityKey> = Vec::new();

        let subdomain = Box::pin(resolve_subdomain(session, input, &mut made)).await?;
        let ip = Box::pin(resolve_ip(session, input, &mut made)).await?;
        Box::pin(resolve_dns(session, input, subdomain.as_ref(), ip.as_ref(), &mut made)).await?;
        let server = Box::pin(resolve_server(session, input, &mut made)).await?;
        let resolved_hops = Box::pin(resolve_hops(session, input, ip.as_ref(), server.as_ref(), &mut made)).await?;
        let workload = Box::pin(resolve_app(
            session,
            input,
            subdomain.as_ref(),
            server.as_ref(),
            &mut made,
        ))
        .await?;
        Box::pin(wire_hop_rules(
            session,
            &resolved_hops,
            subdomain.as_ref(),
            workload.as_ref(),
            &mut made,
        ))
        .await?;

        if made.is_empty() {
            return Err(step_error(
                "path",
                lang::get!("Choose or add at least one part of the path to save."),
            ));
        }

        let after = Excerpt::of(&made).await?;
        ensure_within_access(&made)
            .await
            .map_err(|error| remap_field(error, "projects", "project_id"))?;

        for &key in &made {
            Change::record(
                key,
                ChangeAction::Create,
                lang::get!(":name was added.", name = after.label(key)),
            )
            .await?;
        }

        let (redirect_to, message) = match &subdomain {
            Some(subdomain) => (
                format!("/subdomains?item={}", subdomain.id),
                lang::get!("The path for :host was saved.", host = subdomain.hostname),
            ),
            None => {
                let first = made[0];
                let path = first.entity_type.name().plural().replace('_', "-");
                (
                    format!("/{path}?item={}", first.id),
                    lang::get!(
                        "The path was saved (:count items added).",
                        count = made.len().to_string()
                    ),
                )
            }
        };

        Ok(CreatedPath { redirect_to, message })
    })
    .await
}

pub fn duplicate_draft(graph: &Graph, subdomain: &Subdomain) -> Value {
    let path = graph.path(subdomain);
    let visible_projects: BTreeSet<u64> = graph.projects.iter().map(|project| project.id).collect();
    let project_id = graph
        .effective_projects(subdomain)
        .ids
        .into_iter()
        .find(|id| visible_projects.contains(id));

    let lifecycle = match subdomain.lifecycle {
        Lifecycle::Decommissioned => Lifecycle::Active,
        other => other,
    };

    let dns_record = graph.dns_records.iter().find(|record| {
        record.subdomain_id == subdomain.id
            && record.lifecycle != Lifecycle::Decommissioned
            && matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME")
    });
    let dns = match dns_record {
        Some(record) => json!({
            "mode": "new",
            "record_type": record.record_type,
            "target": record.target,
            "proxied": record.proxied,
        }),
        None => json!({ "mode": "skip" }),
    };

    let source_ip = path
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Ip)
        .and_then(|step| step.entity)
        .filter(|key| key.entity_type == EntityType::Ip)
        .and_then(|key| graph.find::<Ip>(key.id));
    let ip = match source_ip {
        Some(ip) => json!({
            "mode": "existing",
            "ip_id": ip.id,
            "address": "",
            "network_id": ip.network_id.filter(|id| graph.find::<Network>(*id).is_some()),
            "exposure": ip.exposure,
        }),
        None => json!({ "mode": "skip" }),
    };

    let source_server = path.servers.first().and_then(|&id| graph.find::<ComputeNode>(id));
    let directory = graph.directory();
    let server = match source_server {
        Some(server) => {
            let provider_id = server.provider_id.filter(|id| {
                directory
                    .iter()
                    .any(|listing| listing.entity_type == EntityType::Provider && listing.id == *id)
            });
            json!({
                "mode": "existing",
                "compute_node_id": server.id,
                "name": "",
                "category": server.category,
                "kind": server.kind,
                "host_type": server.host_type,
                "environment_id": server.environment_id.filter(|id| graph.find::<Environment>(*id).is_some()),
                "ownership": server.ownership,
                "provider_id": provider_id,
                "location": server.location,
                "site": server.site,
                "recorded_public_ip": null,
            })
        }
        None => json!({ "mode": "skip" }),
    };

    let hop_entries: Vec<Value> = path
        .listeners
        .iter()
        .filter_map(|&listener_id| {
            let listener = graph.find::<HopListener>(listener_id)?;
            let hop = graph.find::<Hop>(listener.hop_id)?;
            let rule = matching_rule_for(graph, listener.id, &subdomain.hostname);
            let runs_on_server =
                source_server.is_some_and(|server| graph.hosts_of(hop).iter().any(|host| host.id == server.id));

            Some(json!({
                "mode": "existing",
                "hop_id": hop.id,
                "listener_id": listener.id,
                "ip_id": listener.ip_id.filter(|id| graph.find::<Ip>(*id).is_some()),
                "name": "",
                "category": hop.category,
                "kind": hop.kind,
                "tls_mode": hop.tls_mode,
                "config_location": hop.config_location,
                "managed_by": hop.managed_by,
                "port": listener.port,
                "protocol": listener.protocol,
                "match_path": rule.and_then(|rule| rule.match_path.clone()),
                "target_port": rule.and_then(|rule| rule.target_port),
                "runs_on_server": runs_on_server,
            }))
        })
        .collect();
    let hop = if hop_entries.is_empty() {
        json!({ "mode": "skip", "hops": [] })
    } else {
        json!({ "mode": "existing", "hops": hop_entries })
    };

    let source_workload = path.workload_id.and_then(|id| graph.find::<Workload>(id));
    let app = match source_workload.and_then(|workload| {
        let deployment = graph.find::<Deployment>(workload.deployment_id)?;
        let app = graph.find::<App>(deployment.app_id)?;
        Some((workload, deployment, app))
    }) {
        Some((workload, deployment, app)) => json!({
            "mode": "new",
            "workload_id": workload.id,
            "app_id": null,
            "source_app_id": app.id,
            "deployment_id": null,
            "service_name": "",
            "service_version": app.service_version,
            "tier": app.tier,
            "framework_kind": app.framework_kind,
            "environment_id": graph.find::<Environment>(deployment.environment_id).map(|env| env.id),
            "location": deployment.location,
            "role": workload.role,
            "runtime_kind": workload.runtime_kind,
            "listen_address": null,
            "listen_port": workload.listen_port,
            "socket": workload.socket,
            "instance_count": workload.instance_count,
            "min_instances": workload.min_instances,
            "max_instances": workload.max_instances,
        }),
        None => json!({ "mode": "skip" }),
    };

    json!({
        "source_id": subdomain.id,
        "source_hostname": subdomain.hostname,
        "project_id": project_id,
        "subdomain": {
            "mode": "new",
            "hostname": "",
            "lifecycle": lifecycle,
            "notes": null,
        },
        "dns": dns,
        "ip": ip,
        "hop": hop,
        "server": server,
        "app": app,
    })
}

fn matching_rule_for<'a>(graph: &'a Graph, listener_id: u64, host: &str) -> Option<&'a HopRule> {
    let active: Vec<&HopRule> = graph
        .rules
        .iter()
        .filter(|rule| rule.listener_id == listener_id && rule.lifecycle == Lifecycle::Active)
        .collect();

    active
        .iter()
        .copied()
        .find(|rule| {
            rule.match_host
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(host))
        })
        .or_else(|| {
            active.iter().copied().find(|rule| {
                rule.match_host.as_deref().is_some_and(|pattern| {
                    pattern
                        .strip_prefix("*.")
                        .is_some_and(|suffix| host.to_lowercase().ends_with(&format!(".{}", suffix.to_lowercase())))
                })
            })
        })
        .or_else(|| active.into_iter().find(|rule| rule.match_host.is_none()))
}

async fn resolve_subdomain(
    session: &Session,
    input: &PathWizardInput,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Option<Subdomain>> {
    match input.subdomain.mode {
        StepMode::Skip => Ok(None),
        StepMode::Existing => {
            let Some(id) = input.subdomain.subdomain_id else {
                return Err(step_error(
                    "subdomain.subdomain_id",
                    lang::get!("Choose an existing subdomain, or switch to creating a new one."),
                ));
            };
            let Some(subdomain) = Subdomain::find(id).await? else {
                return Err(step_error(
                    "subdomain.subdomain_id",
                    lang::get!("The chosen item could not be found."),
                ));
            };
            Ok(Some(subdomain))
        }
        StepMode::New => {
            let mut form = Map::new();
            form.insert("hostname".to_owned(), json!(trimmed(&input.subdomain.hostname)));
            form.insert(
                "details".to_owned(),
                details_json(
                    input.subdomain.lifecycle.as_deref(),
                    input.project_id,
                    None,
                    trimmed(&input.subdomain.notes),
                ),
            );
            let validated: subdomains::SubdomainInput = validate_step(session, &form, "subdomain").await?;
            let subdomain = subdomains::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, "subdomain"))?;
            made.push(EntityKey::from(&subdomain));
            Ok(Some(subdomain))
        }
    }
}

async fn resolve_ip(
    session: &Session,
    input: &PathWizardInput,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Option<Ip>> {
    match input.ip.mode {
        StepMode::Skip => Ok(None),
        StepMode::Existing => {
            let Some(id) = input.ip.ip_id else {
                return Err(step_error(
                    "ip.ip_id",
                    lang::get!("Choose an existing IP address, or switch to creating a new one."),
                ));
            };
            let Some(ip) = Ip::find(id).await? else {
                return Err(step_error(
                    "ip.ip_id",
                    lang::get!("The chosen item could not be found."),
                ));
            };
            Ok(Some(ip))
        }
        StepMode::New => {
            let mut form = Map::new();
            form.insert("address".to_owned(), json!(trimmed(&input.ip.address)));
            form.insert("network_id".to_owned(), json!(input.ip.network_id));
            form.insert("exposure".to_owned(), json!(trimmed(&input.ip.exposure)));
            form.insert("details".to_owned(), details_json(None, input.project_id, None, None));
            let validated: ips::IpInput = validate_step(session, &form, "ip").await?;
            let ip = ips::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, "ip"))?;
            made.push(EntityKey::from(&ip));
            Ok(Some(ip))
        }
    }
}

async fn resolve_dns(
    session: &Session,
    input: &PathWizardInput,
    subdomain: Option<&Subdomain>,
    ip: Option<&Ip>,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Option<DnsRecord>> {
    match input.dns.mode {
        StepMode::Skip => Ok(None),
        StepMode::Existing => {
            let Some(id) = input.dns.dns_record_id else {
                return Err(step_error(
                    "dns.dns_record_id",
                    lang::get!("Choose an existing DNS record, or switch to creating a new one."),
                ));
            };
            let Some(record) = DnsRecord::find(id).await? else {
                return Err(step_error(
                    "dns.dns_record_id",
                    lang::get!("The chosen item could not be found."),
                ));
            };
            if let Some(subdomain) = subdomain
                && record.subdomain_id != subdomain.id
            {
                return Err(step_error(
                    "dns.dns_record_id",
                    lang::get!("This DNS record does not belong to the chosen subdomain."),
                ));
            }
            Ok(Some(record))
        }
        StepMode::New => {
            let Some(subdomain) = subdomain else {
                return Err(step_error(
                    "dns.record_type",
                    lang::get!(
                        "A new DNS record needs a subdomain. Choose or add a subdomain in step 1, or skip the DNS step."
                    ),
                ));
            };
            let record_type = trimmed(&input.dns.record_type).unwrap_or("A");
            let target = trimmed(&input.dns.target)
                .or_else(|| {
                    matches!(record_type.to_ascii_uppercase().as_str(), "A" | "AAAA")
                        .then(|| ip.map(|ip| ip.address.as_str()))
                        .flatten()
                })
                .unwrap_or("");
            let mut form = Map::new();
            form.insert("subdomain_id".to_owned(), json!(subdomain.id));
            form.insert("record_type".to_owned(), json!(record_type));
            form.insert("target".to_owned(), json!(target));
            form.insert("proxied".to_owned(), json!(input.dns.proxied));
            form.insert("publish".to_owned(), json!(false));
            form.insert("details".to_owned(), details_json(None, None, None, None));
            let validated: dns_records::DnsRecordInput = validate_step(session, &form, "dns").await?;
            let record = dns_records::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, "dns"))?;
            made.push(EntityKey::from(&record));
            Ok(Some(record))
        }
    }
}

async fn resolve_server(
    session: &Session,
    input: &PathWizardInput,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Option<ComputeNode>> {
    match input.server.mode {
        StepMode::Skip => Ok(None),
        StepMode::Existing => {
            let Some(id) = input.server.compute_node_id else {
                return Err(step_error(
                    "server.compute_node_id",
                    lang::get!("Choose an existing server, or switch to creating a new one."),
                ));
            };
            let Some(server) = ComputeNode::find(id).await? else {
                return Err(step_error(
                    "server.compute_node_id",
                    lang::get!("The chosen item could not be found."),
                ));
            };
            Ok(Some(server))
        }
        StepMode::New => {
            let mut form = Map::new();
            form.insert("name".to_owned(), json!(trimmed(&input.server.name).unwrap_or("")));
            form.insert(
                "category".to_owned(),
                json!(trimmed(&input.server.category).unwrap_or("host")),
            );
            form.insert("kind".to_owned(), json!(trimmed(&input.server.kind)));
            form.insert("host_type".to_owned(), json!(trimmed(&input.server.host_type)));
            form.insert("environment_id".to_owned(), json!(input.server.environment_id));
            form.insert("ownership".to_owned(), json!(trimmed(&input.server.ownership)));
            form.insert("provider_id".to_owned(), json!(input.server.provider_id));
            form.insert("provider_ref".to_owned(), Value::Null);
            form.insert("location".to_owned(), json!(trimmed(&input.server.location)));
            form.insert("site".to_owned(), json!(trimmed(&input.server.site)));
            form.insert(
                "recorded_public_ip".to_owned(),
                json!(trimmed(&input.server.recorded_public_ip)),
            );
            form.insert("details".to_owned(), details_json(None, input.project_id, None, None));
            let validated: compute_nodes::ComputeNodeInput = validate_step(session, &form, "server").await?;
            let server = compute_nodes::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, "server"))?;
            made.push(EntityKey::from(&server));
            Ok(Some(server))
        }
    }
}

async fn resolve_hops<'a>(
    session: &Session,
    input: &'a PathWizardInput,
    ip: Option<&Ip>,
    server: Option<&ComputeNode>,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Vec<ResolvedHop<'a>>> {
    if input.hop.mode == StepMode::Skip {
        return Ok(Vec::new());
    }
    if input.hop.hops.is_empty() {
        return Err(step_error(
            "hop",
            lang::get!("Add at least one hop, or skip the NAT/hop/proxy step."),
        ));
    }

    let mut resolved = Vec::with_capacity(input.hop.hops.len());
    for (index, entry) in input.hop.hops.iter().enumerate() {
        let prefix = format!("hop.hops.{index}");
        let hop = match entry.mode {
            StepMode::Existing => {
                let Some(id) = entry.hop_id else {
                    return Err(step_error(
                        format!("{prefix}.hop_id"),
                        lang::get!("Choose an existing hop, or switch to creating a new one."),
                    ));
                };
                let Some(hop) = Hop::find(id).await? else {
                    return Err(step_error(
                        format!("{prefix}.hop_id"),
                        lang::get!("The chosen item could not be found."),
                    ));
                };
                hop
            }
            StepMode::New | StepMode::Skip => {
                let mut form = Map::new();
                form.insert("name".to_owned(), json!(trimmed(&entry.name).unwrap_or("")));
                form.insert(
                    "category".to_owned(),
                    json!(trimmed(&entry.category).unwrap_or("proxy")),
                );
                form.insert("kind".to_owned(), json!(trimmed(&entry.kind)));
                form.insert("tls_mode".to_owned(), json!(trimmed(&entry.tls_mode)));
                form.insert("config_location".to_owned(), json!(trimmed(&entry.config_location)));
                form.insert("managed_by".to_owned(), json!(trimmed(&entry.managed_by)));
                let runs_on = entry.runs_on_server.then(|| server.map(|s| s.id)).flatten();
                form.insert(
                    "details".to_owned(),
                    details_json(None, input.project_id, runs_on, None),
                );
                let validated: hops::HopInput = validate_step(session, &form, &prefix).await?;
                let hop = hops::create_from(&validated)
                    .await
                    .map_err(|error| prefix_errors(error, &prefix))?;
                made.push(EntityKey::from(&hop));
                hop
            }
        };

        let listener = if entry.mode == StepMode::Existing
            && let Some(listener_id) = entry.listener_id
        {
            let Some(listener) = HopListener::find(listener_id).await? else {
                return Err(step_error(
                    format!("{prefix}.listener_id"),
                    lang::get!("The chosen item could not be found."),
                ));
            };
            if listener.hop_id != hop.id {
                return Err(step_error(
                    format!("{prefix}.listener_id"),
                    lang::get!("This listener does not belong to the chosen hop."),
                ));
            }
            listener
        } else {
            let listener_ip_id = entry
                .ip_id
                .or_else(|| (index == 0).then(|| ip.map(|ip| ip.id)).flatten());
            let mut form = Map::new();
            form.insert("hop_id".to_owned(), json!(hop.id));
            form.insert("ip_id".to_owned(), json!(listener_ip_id));
            form.insert("port".to_owned(), optional_number(&entry.port));
            form.insert("protocol".to_owned(), json!(trimmed(&entry.protocol).unwrap_or("tcp")));
            form.insert("details".to_owned(), details_json(None, None, None, None));
            let validated: hop_listeners::HopListenerInput = validate_step(session, &form, &prefix).await?;
            let listener = hop_listeners::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, &prefix))?;
            made.push(EntityKey::from(&listener));
            listener
        };

        resolved.push(ResolvedHop { entry, hop, listener });
    }

    Ok(resolved)
}

async fn resolve_app(
    session: &Session,
    input: &PathWizardInput,
    subdomain: Option<&Subdomain>,
    server: Option<&ComputeNode>,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<Option<Workload>> {
    match input.app.mode {
        StepMode::Skip => Ok(None),
        StepMode::Existing => {
            let Some(id) = input.app.workload_id else {
                return Err(step_error(
                    "app.workload_id",
                    lang::get!("Choose an existing workload, or switch to creating a new one."),
                ));
            };
            let Some(workload) = Workload::find(id).await? else {
                return Err(step_error(
                    "app.workload_id",
                    lang::get!("The chosen item could not be found."),
                ));
            };
            Ok(Some(workload))
        }
        StepMode::New => {
            let app = match input.app.app_id {
                Some(id) => App::find(id)
                    .await?
                    .ok_or_else(|| step_error("app.app_id", lang::get!("The chosen item could not be found.")))?,
                None => {
                    let service_name = trimmed(&input.app.service_name)
                        .or_else(|| subdomain.map(|subdomain| subdomain.hostname.as_str()))
                        .unwrap_or("");
                    let mut form = Map::new();
                    form.insert("service_name".to_owned(), json!(service_name));
                    form.insert("service_version".to_owned(), json!(trimmed(&input.app.service_version)));
                    form.insert("tier".to_owned(), optional_number(&input.app.tier));
                    form.insert("framework_kind".to_owned(), json!(trimmed(&input.app.framework_kind)));
                    form.insert("details".to_owned(), details_json(None, input.project_id, None, None));
                    let validated: apps::AppInput = validate_step(session, &form, "app").await?;
                    let app = apps::create_from(&validated)
                        .await
                        .map_err(|error| prefix_errors(error, "app"))?;
                    made.push(EntityKey::from(&app));
                    app
                }
            };

            let deployment = match input.app.deployment_id {
                Some(id) => {
                    let deployment = Deployment::find(id).await?.ok_or_else(|| {
                        step_error("app.deployment_id", lang::get!("The chosen item could not be found."))
                    })?;
                    if deployment.app_id != app.id {
                        return Err(step_error(
                            "app.deployment_id",
                            lang::get!("This deployment does not belong to the chosen app."),
                        ));
                    }
                    deployment
                }
                None => {
                    let mut form = Map::new();
                    form.insert("app_id".to_owned(), json!(app.id));
                    form.insert("environment_id".to_owned(), json!(input.app.environment_id));
                    form.insert("location".to_owned(), json!(trimmed(&input.app.location)));
                    form.insert("details".to_owned(), details_json(None, None, None, None));
                    let validated: deployments::DeploymentInput = validate_step(session, &form, "app").await?;
                    let deployment = deployments::create_from(&validated)
                        .await
                        .map_err(|error| prefix_errors(error, "app"))?;
                    made.push(EntityKey::from(&deployment));
                    deployment
                }
            };

            let mut form = Map::new();
            form.insert("deployment_id".to_owned(), json!(deployment.id));
            form.insert("role".to_owned(), json!(trimmed(&input.app.role).unwrap_or("web")));
            form.insert("runtime_kind".to_owned(), json!(trimmed(&input.app.runtime_kind)));
            form.insert("listen_address".to_owned(), json!(trimmed(&input.app.listen_address)));
            form.insert("listen_port".to_owned(), optional_number(&input.app.listen_port));
            form.insert("socket".to_owned(), json!(trimmed(&input.app.socket)));
            form.insert("instance_count".to_owned(), optional_number(&input.app.instance_count));
            form.insert("min_instances".to_owned(), optional_number(&input.app.min_instances));
            form.insert("max_instances".to_owned(), optional_number(&input.app.max_instances));
            form.insert(
                "details".to_owned(),
                details_json(None, None, server.map(|server| server.id), None),
            );
            let validated: workloads::WorkloadInput = validate_step(session, &form, "app").await?;
            let workload = workloads::create_from(&validated)
                .await
                .map_err(|error| prefix_errors(error, "app"))?;
            made.push(EntityKey::from(&workload));

            Ok(Some(workload))
        }
    }
}

async fn wire_hop_rules(
    session: &Session,
    hops: &[ResolvedHop<'_>],
    subdomain: Option<&Subdomain>,
    workload: Option<&Workload>,
    made: &mut Vec<EntityKey>,
) -> laravel::Result<()> {
    let match_host = subdomain.map(|subdomain| subdomain.hostname.as_str());

    for (index, current) in hops.iter().enumerate() {
        let next = hops.get(index + 1);
        let (target_hop_id, target_workload_id, fallback_port) = match (next, workload) {
            (Some(next), _) => (Some(next.hop.id), None, next.listener.port),
            (None, Some(workload)) => (None, Some(workload.id), workload.listen_port),
            (None, None) => continue,
        };

        let match_path = trimmed(&current.entry.match_path);
        let already_exists = HopRule::query()
            .filter(HopRule::listener_id.eq(current.listener.id))
            .filter(HopRule::lifecycle.eq(Lifecycle::Active))
            .get()
            .await?
            .into_iter()
            .any(|rule| {
                same_host(rule.match_host.as_deref(), match_host)
                    && rule.match_path.as_deref() == match_path
                    && rule.target_hop_id == target_hop_id
                    && rule.target_workload_id == target_workload_id
            });
        if already_exists {
            continue;
        }

        let target_port = match optional_number(&current.entry.target_port) {
            Value::Null => json!(fallback_port),
            value => value,
        };
        let prefix = format!("hop.hops.{index}");
        let mut form = Map::new();
        form.insert("listener_id".to_owned(), json!(current.listener.id));
        form.insert("match_host".to_owned(), json!(match_host));
        form.insert("match_path".to_owned(), json!(match_path));
        form.insert("target_hop_id".to_owned(), json!(target_hop_id));
        form.insert("target_workload_id".to_owned(), json!(target_workload_id));
        form.insert("target_port".to_owned(), target_port);
        form.insert("details".to_owned(), details_json(None, None, None, None));

        let validated: hop_rules::HopRuleInput = validate_step(session, &form, &prefix).await?;
        let rule = hop_rules::create_from(&validated)
            .await
            .map_err(|error| prefix_errors(error, &prefix))?;
        made.push(EntityKey::from(&rule));
    }

    Ok(())
}

async fn validate_step<T>(session: &Session, form: &Map<String, Value>, prefix: &str) -> laravel::Result<T>
where
    T: serde::de::DeserializeOwned + ValidatesRequest + Send,
{
    inventory::validate_input(session, form, None)
        .await
        .map_err(|error| prefix_errors(error, prefix))
}

fn prefix_errors(error: laravel::Error, prefix: &str) -> laravel::Error {
    let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
        return error;
    };
    let mut mapped = InvalidInput::new();
    for (field, messages) in invalid.errors() {
        let key = if field.is_empty() {
            prefix.to_owned()
        } else {
            format!("{prefix}.{field}")
        };
        for message in messages {
            mapped.add(key.clone(), message.clone());
        }
    }
    mapped.into()
}

fn remap_field(error: laravel::Error, from: &str, to: &str) -> laravel::Error {
    let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
        return error;
    };
    let mut mapped = InvalidInput::new();
    for (field, messages) in invalid.errors() {
        let key = if field == from { to.to_owned() } else { field.clone() };
        for message in messages {
            mapped.add(key.clone(), message.clone());
        }
    }
    mapped.into()
}

fn step_error(field: impl Into<String>, message: String) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add(field.into(), message);
    errors.into()
}

fn details_json(lifecycle: Option<&str>, project_id: Option<u64>, runs_on: Option<u64>, notes: Option<&str>) -> Value {
    let mut links = Vec::new();
    if let Some(id) = project_id {
        links.push(json!({
            "rel_type": "belongs_to_project",
            "targets": [{ "entity_type": "project", "id": id }],
        }));
    }
    if let Some(id) = runs_on {
        links.push(json!({
            "rel_type": "runs_on",
            "targets": [{ "entity_type": "compute_node", "id": id }],
        }));
    }

    json!({
        "lifecycle": lifecycle.filter(|text| !text.trim().is_empty()).unwrap_or("active"),
        "tags": null,
        "notes": notes,
        "links": links,
        "not_applicable": [],
    })
}

fn trimmed(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|text| !text.is_empty())
}

fn optional_number(value: &Option<Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) if text.trim().is_empty() => Value::Null,
        Some(other) => other.clone(),
    }
}

fn same_host(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}
