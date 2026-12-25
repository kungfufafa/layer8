use std::collections::{BTreeSet, HashSet};

use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::graph::Graph;
use crate::models::{
    ComputeNode, DataStore, DnsRecord, EntityKey, EntityType, Environment, EnvironmentClass, Hop, HopListener, HopRule,
    Lifecycle, Provider, RelationType, Subdomain, Workload,
};

const MAX_CNAMES: usize = 8;

/// The way a hostname takes from its DNS record to the workload that answers it.
#[derive(Clone, Debug, Serialize)]
pub struct Path {
    pub subdomain_id: u64,
    pub host: String,
    pub status: PathStatus,
    pub steps: Vec<Step>,
    pub workload_id: Option<u64>,
    #[serde(skip)]
    pub listeners: Vec<u64>,
    #[serde(skip)]
    pub address: Option<String>,
    #[serde(skip)]
    pub servers: Vec<u64>,
    /// Everything that requests can pass and end up at. The steps only follow the first address and
    /// target, while this has all the ones that requests are spread over.
    #[serde(skip)]
    pub reached: BTreeSet<EntityKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum PathStatus {
    Complete,
    Incomplete,
    Error,
    NoDns,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    pub kind: StepKind,
    pub status: StepStatus,
    pub label: String,
    pub detail: Option<String>,
    pub entity: Option<EntityKey>,
    pub note: Option<StepNote>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Dns,
    Ip,
    Hop,
    Workload,
    Server,
    Hosting,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Ok,
    Unknown,
    Problem,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StepNote {
    DnsUnknown,
    CnameOutsideInventory,
    CnameLoop,
    IpNotInInventory,
    NoListener,
    NoMatchingRule,
    RuleWithoutTarget,
    HopLoop,
    RouteUnknown,
    ServerUnknown,
}

impl Path {
    /// Whether the route itself leads to a workload, rather than one that only shares its name.
    pub fn reaches_workload(&self) -> bool {
        self.workload_id.is_some() && !self.has(StepNote::RouteUnknown)
    }

    pub fn has_dns(&self) -> bool {
        self.status != PathStatus::NoDns
    }

    pub fn has(&self, note: StepNote) -> bool {
        self.steps.iter().any(|step| step.note == Some(note))
    }

    fn found(&mut self, kind: StepKind, entity: EntityKey, label: String, detail: Option<String>) {
        self.steps.push(Step {
            kind,
            status: StepStatus::Ok,
            label,
            detail,
            entity: Some(entity),
            note: None,
        });
    }

    fn stuck(&mut self, kind: StepKind, status: StepStatus, note: StepNote, label: impl Into<String>) {
        self.steps.push(Step {
            kind,
            status,
            label: label.into(),
            detail: None,
            entity: None,
            note: Some(note),
        });
    }

    fn finish(&mut self) {
        let has = |status| self.steps.iter().any(|step| step.status == status);

        self.status = if self.has(StepNote::DnsUnknown) {
            PathStatus::NoDns
        } else if has(StepStatus::Problem) {
            PathStatus::Error
        } else if has(StepStatus::Unknown) {
            PathStatus::Incomplete
        } else {
            PathStatus::Complete
        };
    }
}

impl Graph {
    pub fn paths(&self) -> Vec<Path> {
        self.subdomains.iter().map(|subdomain| self.path(subdomain)).collect()
    }

    pub fn path(&self, subdomain: &Subdomain) -> Path {
        let mut path = Path {
            subdomain_id: subdomain.id,
            host: subdomain.hostname.clone(),
            status: PathStatus::Incomplete,
            steps: Vec::new(),
            workload_id: None,
            listeners: Vec::new(),
            address: None,
            servers: Vec::new(),
            reached: self.reached_from(subdomain),
        };

        self.follow_dns(subdomain, &mut path);

        if let Some(address) = path.address.clone() {
            self.follow_hops(&address, &mut path);
        }

        if path.workload_id.is_none()
            && let Some(workload) = self.recorded_workload(&path.host)
        {
            path.workload_id = Some(workload.id);
            path.reached.insert(workload.into());
            path.found(
                StepKind::Workload,
                workload.into(),
                self.label(workload.into()),
                workload_detail(workload),
            );

            if let Some(step) = path.steps.last_mut() {
                step.status = StepStatus::Unknown;
                step.note = Some(StepNote::RouteUnknown);
            }
        }

        if let Some(id) = path.workload_id {
            self.follow_servers(EntityType::Workload.key(id), &mut path);
        }

        path.finish();
        path
    }

    /// The servers an entity runs on, from the nearest one up to the machine that hosts it.
    pub fn servers_of(&self, entity: impl Into<EntityKey>) -> Vec<&ComputeNode> {
        let mut servers: Vec<&ComputeNode> = Vec::new();
        let mut current = entity.into();

        while let Some(server) = self
            .related(current, RelationType::RunsOn)
            .find_map(|key| self.find::<ComputeNode>(key.id))
            && !servers.iter().any(|seen| seen.id == server.id)
            && EntityKey::from(server) != current
        {
            servers.push(server);
            current = server.into();
        }

        servers
    }

    /// The servers an entity runs on itself, without the machines that host those.
    pub fn hosts_of(&self, entity: impl Into<EntityKey>) -> Vec<&ComputeNode> {
        self.related(entity, RelationType::RunsOn)
            .filter_map(|key| self.find::<ComputeNode>(key.id))
            .collect()
    }

    /// The servers a data store runs on, or else the one that it was found on or is backed up from.
    pub fn hosts_of_store(&self, store: &DataStore) -> Vec<&ComputeNode> {
        let hosts = self.hosts_of(store);

        if !hosts.is_empty() {
            return hosts;
        }

        let backed_up_from = self
            .backup_plans
            .iter()
            .find(|plan| plan.data_store_id == store.id)
            .map(|plan| plan.compute_node_id);

        backed_up_from
            .or_else(|| store.attributes["server_id"].as_u64())
            .and_then(|id| self.find(id))
            .into_iter()
            .collect()
    }

    pub fn environment_of(&self, workload_id: u64) -> Option<&Environment> {
        let workload = self.find::<Workload>(workload_id)?;
        let deployment = self.find::<crate::models::Deployment>(workload.deployment_id)?;

        self.find(deployment.environment_id)
    }

    pub fn is_production(&self, workload_id: u64) -> bool {
        self.environment_of(workload_id)
            .is_some_and(|environment| environment.class == EnvironmentClass::Prod)
    }

    fn reached_from(&self, subdomain: &Subdomain) -> BTreeSet<EntityKey> {
        let mut reached = BTreeSet::new();
        let mut waiting = vec![EntityKey::from(subdomain)];

        while let Some(key) = waiting.pop() {
            if reached.insert(key) {
                waiting.extend(self.next_after(key, &subdomain.hostname));
            }
        }

        reached
    }

    fn next_after(&self, key: EntityKey, host: &str) -> Vec<EntityKey> {
        match key.entity_type {
            EntityType::Subdomain => self.address_records(key.id).map(EntityKey::from).collect(),
            EntityType::DnsRecord => {
                let alias = self
                    .find::<DnsRecord>(key.id)
                    .filter(|record| record.record_type == "CNAME")
                    .and_then(|record| self.subdomain_named(record.target.trim_end_matches('.')));
                let addresses = self.edges_from(key).filter(|edge| edge.via == "target");

                addresses
                    .map(|edge| edge.to)
                    .chain(alias.map(EntityKey::from))
                    .collect()
            }
            EntityType::Ip => entry_points(self.active_listeners_of(key))
                .into_iter()
                .map(EntityKey::from)
                .collect(),
            EntityType::HopListener => self
                .rules_for(key, host)
                .into_iter()
                .flat_map(|rule| self.targets_of(rule))
                .chain(
                    self.edges_from(key)
                        .filter(|edge| edge.via == "hop_id")
                        .map(|edge| edge.to),
                )
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The rules that take the requests for a host. Every path has its own, which is the one that
    /// names the host most closely, or several that share the requests.
    fn rules_for(&self, listener: EntityKey, host: &str) -> Vec<&HopRule> {
        let ranked: Vec<_> = self
            .edges_to(listener)
            .filter_map(|edge| {
                self.find::<HopRule>(edge.from.id)
                    .filter(|rule| edge.from == (*rule).into())
            })
            .filter(|rule| rule.lifecycle == Lifecycle::Active)
            .filter_map(|rule| Some((specificity(rule, host)?, rule)))
            .collect();
        let is_overruled = |rank, rule: &HopRule| {
            ranked
                .iter()
                .any(|(other_rank, other)| *other_rank < rank && other.match_path == rule.match_path)
        };

        ranked
            .iter()
            .filter(|(rank, rule)| !is_overruled(*rank, rule))
            .map(|(_, rule)| *rule)
            .collect()
    }

    fn targets_of(&self, rule: &HopRule) -> Vec<EntityKey> {
        let workload = rule.target_workload_id.map(|id| EntityType::Workload.key(id));
        let hop = rule.target_hop_id.map(|id| EntityType::Hop.key(id));
        let mut listeners: Vec<_> = hop.into_iter().flat_map(|hop| self.active_listeners_of(hop)).collect();

        if listeners.iter().any(|listener| listener.port == rule.target_port) {
            listeners.retain(|listener| listener.port == rule.target_port);
        }

        let listeners = listeners.into_iter().map(EntityKey::from);

        workload.into_iter().chain(hop).chain(listeners).collect()
    }

    /// The active listeners at an IP or of a hop.
    fn active_listeners_of(&self, key: EntityKey) -> Vec<&HopListener> {
        self.edges_to(key)
            .filter(|edge| edge.from.entity_type == EntityType::HopListener)
            .filter_map(|edge| self.find::<HopListener>(edge.from.id))
            .filter(|listener| listener.lifecycle == Lifecycle::Active)
            .collect()
    }

    fn address_records(&self, subdomain_id: u64) -> impl Iterator<Item = &DnsRecord> {
        self.edges_to(EntityType::Subdomain.key(subdomain_id))
            .filter(|edge| edge.from.entity_type == EntityType::DnsRecord)
            .filter_map(|edge| self.find::<DnsRecord>(edge.from.id))
            .filter(|record| {
                record.lifecycle != Lifecycle::Decommissioned
                    && matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME")
            })
    }

    fn follow_dns(&self, subdomain: &Subdomain, path: &mut Path) {
        let mut subdomain = subdomain;
        let mut seen = HashSet::from([subdomain.id]);

        for _ in 0..MAX_CNAMES {
            let Some(record) = self.address_records(subdomain.id).next() else {
                let note = if path.steps.is_empty() {
                    StepNote::DnsUnknown
                } else {
                    StepNote::CnameOutsideInventory
                };

                return path.stuck(StepKind::Dns, StepStatus::Unknown, note, &subdomain.hostname);
            };

            path.found(
                StepKind::Dns,
                record.into(),
                record.target.clone(),
                Some(record.record_type.clone()),
            );

            if record.record_type != "CNAME" {
                path.address = Some(record.target.clone());
                return;
            }

            let target = record.target.trim_end_matches('.');

            let Some(next) = self.subdomain_named(target) else {
                return path.stuck(
                    StepKind::Dns,
                    StepStatus::Unknown,
                    StepNote::CnameOutsideInventory,
                    target,
                );
            };

            if !seen.insert(next.id) {
                break;
            }

            subdomain = next;
        }

        path.stuck(
            StepKind::Dns,
            StepStatus::Problem,
            StepNote::CnameLoop,
            &subdomain.hostname,
        );
    }

    pub fn subdomain_named(&self, hostname: &str) -> Option<&Subdomain> {
        self.subdomains
            .iter()
            .find(|subdomain| subdomain.hostname.eq_ignore_ascii_case(hostname))
    }

    fn follow_hops(&self, address: &str, path: &mut Path) {
        let Some(ip) = self.ips.iter().find(|ip| ip.address == address) else {
            return path.stuck(StepKind::Ip, StepStatus::Problem, StepNote::IpNotInInventory, address);
        };

        let network = ip.network_id.map(|id| self.label(EntityType::Network.key(id)));
        path.found(StepKind::Ip, ip.into(), ip.address.clone(), network);

        let mut listeners = entry_points(self.active_listeners_of(ip.into()));

        // HTTPS is what visitors end up on when a hop also listens on port 80...
        listeners.sort_by_key(|listener| listener.port != Some(443));

        // Several hops can share a public address behind one router. Then it's the one that knows the host...
        let knowing = self
            .matching_rule(&listeners, &path.host)
            .and_then(|rule| listeners.iter().find(|listener| listener.id == rule.listener_id));

        let Some(hop_id) = knowing.or(listeners.first()).map(|listener| listener.hop_id) else {
            if let Some(server) = self.server_at(address) {
                let server_has_hop = self.hops.iter().any(|hop| {
                    hop.lifecycle == Lifecycle::Active
                        && self.servers_of(hop).first().is_some_and(|host| host.id == server.id)
                });

                if !server_has_hop {
                    if self.recorded_workload(&path.host).is_none() {
                        let place = server.site.clone().or_else(|| server.location.clone());
                        path.servers.push(server.id);
                        path.found(StepKind::Server, server.into(), server.name.clone(), place);
                        for parent in self.servers_of(server) {
                            let place = parent.site.clone().or_else(|| parent.location.clone());
                            path.servers.push(parent.id);
                            path.found(StepKind::Server, parent.into(), parent.name.clone(), place);
                        }
                    }
                    return;
                }
            } else if let Some(provider) = self.hosting_of(&path.host) {
                return path.found(StepKind::Hosting, provider.into(), provider.name.clone(), None);
            }

            return path.stuck(StepKind::Hop, StepStatus::Unknown, StepNote::NoListener, address);
        };

        listeners.retain(|listener| listener.hop_id == hop_id);

        let mut seen = HashSet::new();
        let mut next = Some((hop_id, listeners));

        while let Some((hop_id, listeners)) = next.take() {
            let label = self.label(EntityType::Hop.key(hop_id));

            if !seen.insert(hop_id) {
                return path.stuck(StepKind::Hop, StepStatus::Problem, StepNote::HopLoop, label);
            }

            let rule = self.matching_rule(&listeners, &path.host);
            let listener = match rule {
                Some(rule) => self.find::<HopListener>(rule.listener_id),
                None => listeners.first().copied(),
            };
            let port = listener
                .and_then(|listener| listener.port)
                .map(|port| format!(":{port}"));

            path.found(StepKind::Hop, EntityType::Hop.key(hop_id), label.clone(), port);
            path.listeners.extend(listener.map(|listener| listener.id));

            let Some(rule) = rule else {
                return path.stuck(StepKind::Hop, StepStatus::Unknown, StepNote::NoMatchingRule, label);
            };

            if let Some(workload) = rule.target_workload_id.and_then(|id| self.find::<Workload>(id)) {
                path.workload_id = Some(workload.id);

                return path.found(
                    StepKind::Workload,
                    workload.into(),
                    self.label(workload.into()),
                    workload_detail(workload),
                );
            }

            let Some(target) = rule.target_hop_id.and_then(|id| self.find::<Hop>(id)) else {
                return path.stuck(StepKind::Hop, StepStatus::Unknown, StepNote::RuleWithoutTarget, label);
            };

            let mut listeners = self.active_listeners_of(target.into());

            if listeners.iter().any(|listener| listener.port == rule.target_port) {
                listeners.retain(|listener| listener.port == rule.target_port);
            }

            next = Some((target.id, listeners));
        }
    }

    /// Who hosts the website of a domain, which is what the domain itself and `www` in front of it open.
    fn hosting_of(&self, host: &str) -> Option<&Provider> {
        let name = host.strip_prefix("www.").unwrap_or(host);
        let domain = self.domains.iter().find(|domain| domain.name == name)?;

        self.related(domain, RelationType::HostedAt)
            .find_map(|key| self.find(key.id))
    }

    /// The most specific active rule for a host: its own name, then a wildcard, then any host.
    fn matching_rule(&self, listeners: &[&HopListener], host: &str) -> Option<&HopRule> {
        self.rules
            .iter()
            .filter(|rule| {
                rule.lifecycle == Lifecycle::Active && listeners.iter().any(|listener| listener.id == rule.listener_id)
            })
            .filter_map(|rule| Some(((specificity(rule, host)?, rule.match_path.is_some(), rule.id), rule)))
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, rule)| rule)
    }

    fn recorded_workload(&self, host: &str) -> Option<&Workload> {
        let app = self
            .apps
            .iter()
            .find(|app| app.service_name.eq_ignore_ascii_case(host))?;

        self.workloads
            .iter()
            .filter(|workload| {
                workload.lifecycle != Lifecycle::Decommissioned
                    && self
                        .find::<crate::models::Deployment>(workload.deployment_id)
                        .is_some_and(|deployment| deployment.app_id == app.id)
            })
            .min_by_key(|workload| (!self.is_production(workload.id), workload.role != "web", workload.id))
    }

    fn follow_servers(&self, workload: EntityKey, path: &mut Path) {
        let servers = self.servers_of(workload);

        if servers.is_empty() {
            return path.stuck(
                StepKind::Server,
                StepStatus::Unknown,
                StepNote::ServerUnknown,
                self.label(workload),
            );
        }

        for server in servers {
            let place = server.site.clone().or_else(|| server.location.clone());
            path.servers.push(server.id);
            path.found(StepKind::Server, server.into(), server.name.clone(), place);
        }
    }
}

/// Whether a certificate name or rule host, such as `*.example.com`, covers a hostname.
pub fn covers_host(pattern: &str, host: &str) -> bool {
    if pattern.eq_ignore_ascii_case(host) {
        return true;
    }

    let (Some(suffix), Some((_, parent))) = (pattern.strip_prefix("*."), host.split_once('.')) else {
        return false;
    };

    suffix.eq_ignore_ascii_case(parent)
}

/// How closely a rule names a host, if it's for that host at all. The lowest number is the closest.
fn specificity(rule: &HopRule, host: &str) -> Option<u8> {
    match rule.match_host.as_deref() {
        Some(pattern) if pattern.eq_ignore_ascii_case(host) => Some(0),
        Some(pattern) if covers_host(pattern, host) => Some(1),
        Some(_) => None,
        None => Some(2),
    }
}

/// The listeners at an address that visitors of a website end up at.
fn entry_points(mut listeners: Vec<&HopListener>) -> Vec<&HopListener> {
    let is_web = |listener: &&HopListener| matches!(listener.port, Some(80 | 443));

    if listeners.iter().any(is_web) {
        listeners.retain(is_web);
    }

    listeners
}

fn workload_detail(workload: &Workload) -> Option<String> {
    workload
        .listen_port
        .map(|port| format!(":{port}"))
        .or_else(|| workload.socket.clone())
}
