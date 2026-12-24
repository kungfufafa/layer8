use std::collections::HashSet;

use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::graph::Graph;
use crate::models::{
    ComputeNode, DnsRecord, EntityKey, EntityType, Environment, EnvironmentClass, Hop, HopListener, HopRule, Lifecycle,
    RelationType, Subdomain, Workload,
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
        };

        self.follow_dns(subdomain, &mut path);

        if let Some(address) = path.address.clone() {
            self.follow_hops(&address, &mut path);
        }

        if path.workload_id.is_none()
            && let Some(workload) = self.recorded_workload(&path.host)
        {
            path.workload_id = Some(workload.id);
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

    pub fn environment_of(&self, workload_id: u64) -> Option<&Environment> {
        let workload = self.find::<Workload>(workload_id)?;
        let deployment = self.find::<crate::models::Deployment>(workload.deployment_id)?;

        self.find(deployment.environment_id)
    }

    pub fn is_production(&self, workload_id: u64) -> bool {
        self.environment_of(workload_id)
            .is_some_and(|environment| environment.class == EnvironmentClass::Prod)
    }

    fn address_record(&self, subdomain_id: u64) -> Option<&DnsRecord> {
        self.dns_records.iter().find(|record| {
            record.subdomain_id == subdomain_id
                && record.lifecycle != Lifecycle::Decommissioned
                && matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME")
        })
    }

    fn follow_dns(&self, subdomain: &Subdomain, path: &mut Path) {
        let mut subdomain = subdomain;
        let mut seen = HashSet::from([subdomain.id]);

        for _ in 0..MAX_CNAMES {
            let Some(record) = self.address_record(subdomain.id) else {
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

        let mut listeners = self.active_listeners(|listener| listener.ip_id == Some(ip.id));

        if listeners.iter().any(|listener| is_web(listener)) {
            listeners.retain(|listener| is_web(listener));
        }

        // HTTPS is what visitors end up on when a hop also listens on port 80...
        listeners.sort_by_key(|listener| listener.port != Some(443));

        let Some(hop_id) = listeners.first().map(|listener| listener.hop_id) else {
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

            let mut listeners = self.active_listeners(|listener| listener.hop_id == target.id);

            if listeners.iter().any(|listener| listener.port == rule.target_port) {
                listeners.retain(|listener| listener.port == rule.target_port);
            }

            next = Some((target.id, listeners));
        }
    }

    fn active_listeners(&self, matches: impl Fn(&HopListener) -> bool) -> Vec<&HopListener> {
        self.listeners
            .iter()
            .filter(|listener| listener.lifecycle == Lifecycle::Active && matches(listener))
            .collect()
    }

    /// The most specific active rule for a host: its own name, then a wildcard, then any host.
    fn matching_rule(&self, listeners: &[&HopListener], host: &str) -> Option<&HopRule> {
        self.rules
            .iter()
            .filter(|rule| {
                rule.lifecycle == Lifecycle::Active && listeners.iter().any(|listener| listener.id == rule.listener_id)
            })
            .filter_map(|rule| {
                let specificity = match rule.match_host.as_deref() {
                    Some(pattern) if pattern.eq_ignore_ascii_case(host) => 0,
                    Some(pattern) if covers_host(pattern, host) => 1,
                    Some(_) => return None,
                    None => 2,
                };

                Some(((specificity, rule.match_path.is_some(), rule.id), rule))
            })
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

fn is_web(listener: &HopListener) -> bool {
    matches!(listener.port, Some(80 | 443))
}

fn workload_detail(workload: &Workload) -> Option<String> {
    workload
        .listen_port
        .map(|port| format!(":{port}"))
        .or_else(|| workload.socket.clone())
}
