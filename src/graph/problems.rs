mod staleness;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::Hash;
use std::iter;
use std::net::IpAddr;

use laravel::ai::Schema;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::graph::billing::split_list;
use crate::graph::edge::{EdgeTarget, NO_SERVER};
use crate::graph::paths::covers_host;
use crate::graph::{Coverage, Graph, IssueKind, Path, Said, StepNote, Target, ZoneIssue};
use crate::models::{
    App, Backup, BackupPlan, Certificate, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord,
    Domain, EntityKey, EntityType, Environment, EnvironmentClass, Exposure, FieldState, Hop, HopCategory, HopListener,
    HopRule, Ip, Lifecycle, MonitorStatus, Network, Person, RelationType, ServiceKind, Subdomain, TlsMode, Workload,
};
use crate::sources::{MailRecords, SpfFault, TunnelStatus, proves_ownership};
use crate::support::cidr::Cidr;
use crate::support::mail_services::MailService;

mod admin;
mod certificates;
mod copies;
mod hosts;
mod networks;
mod self_backup;
mod storages;

pub use admin::{AdminProblem, admin_problems};
pub use hosts::way_up;
pub use self_backup::SelfBackupState;
pub use storages::storage_problems;

/// An expiry that is this many days away is an error rather than a warning.
const CRITICAL_DAYS: i64 = 7;

/// Other mail servers wait this long for every email before they can even begin.
const SLOW_GREETING_MS: i32 = 5_000;

/// Who gives certificates away, of which some only do that with something else of theirs.
const FREE_ISSUERS: [&str; 7] = [
    "let's encrypt",
    "letsencrypt",
    "zerossl",
    "amazon",
    "cloudflare",
    "cpanel",
    "google trust services",
];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub code: ProblemCode,
    pub severity: Severity,
    pub entity: EntityKey,
    pub label: String,
    pub host: Option<Said>,
    pub values: Values,
    /// The other items that its words name.
    #[serde(skip)]
    pub others: Vec<EntityKey>,
    /// Only true because of something that the person reading it doesn't see.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_hidden_cause: bool,
    /// The person reading it sees the item but may not change it, nor mark it as checked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_unchangeable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incident_url: Option<String>,
}

impl Problem {
    /// The hostname that it's about, if any.
    pub fn host(&self) -> Option<&str> {
        self.host.as_ref().map(Said::as_str)
    }
}

/// What a problem says, by name, each with where it comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values(Vec<(&'static str, Said)>);

impl Values {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|(own, _)| *own == name).map(|(_, said)| &said.value)
    }

    pub fn to_map(&self) -> Map<String, Value> {
        self.0
            .iter()
            .map(|(name, said)| ((*name).to_owned(), said.value.clone()))
            .collect()
    }

    /// Every value as `tell` tells it, or nothing when it doesn't tell one of them.
    pub(super) fn told(&self, tell: impl Fn(&Said) -> Option<Said>) -> Option<Self> {
        self.0
            .iter()
            .map(|(name, said)| Some((*name, tell(said)?)))
            .collect::<Option<_>>()
            .map(Self)
    }

    pub(super) fn insert(&mut self, name: &'static str, value: Said) {
        self.0.retain(|(own, _)| *own != name);
        self.0.push((name, value));
    }
}

impl std::ops::Index<&str> for Values {
    type Output = Value;

    fn index(&self, name: &str) -> &Value {
        self.get(name).unwrap_or(&Value::Null)
    }
}

impl Serialize for Values {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, said)| (name, &said.value)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum, Schema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ProblemCode {
    SubscriptionExpiryPast,
    SubscriptionExpiryCritical,
    SubscriptionExpiry,
    SubscriptionAutoRenew,
    ProdSubscriptionExpiring,
    DiffersFromProvider,
    DatabaseExposed,
    PathLoop,
    RunsOnLoop,
    PathIncomplete,
    PortMismatch,
    DuplicateMatch,
    ListenerConflict,
    ListenConflict,
    TunnelDown,
    DnsMissing,
    DnsDangling,
    DnsWithoutZone,
    SubdomainOrphan,
    ProdDnsOtherEnv,
    DomainNsMismatch,
    NameserversSilent,
    MailUndeliverable,
    SpfBroken,
    MailDetour,
    MailSplit,
    MailServerSlow,
    SpfMissing,
    SpfIncomplete,
    DkimMissing,
    DmarcMissing,
    DnsConflict,
    DnsLeftover,
    TlsTerminationUnknown,
    CertHostname,
    HttpAfterTls,
    IpOutsideCidr,
    IpUsedTwice,
    NetworkOverlap,
    RefsDecommissioned,
    SharedData,
    SharedHost,
    TierInversion,
    SpofInstance,
    SpofHost,
    SpofHop,
    BackupPolicyMissing,
    BackupSameServer,
    RestoreUntested,
    RestoreStale,
    BackupFailed,
    BackupCopyFailed,
    BackupOverdue,
    RestoreFailed,
    StorageUnreachable,
    StorageNearlyFull,
    NotAnswering,
    CertificateExpiring,
    CertificateRenewalDue,
    PicInactive,
    #[serde(rename = "tier1_single_pic")]
    Tier1SinglePic,
    ProdWorkloadUnused,
    HopUnused,
    DomainRegistrarUnknown,
    DomainDnsHostUnknown,
    PaidWithoutSubscription,
    SubscriptionCoversNothing,
    SubscriptionExpiryUnknown,
    SubscriptionSplitMissing,
    ProfileWorkload,
    ProfileListen,
    ProfileRunsOn,
    ProfileOwner,
    ProfilePic,
    ProfileData,
    ComputeTypeUnknown,
    ComputePlacementUnknown,
    DataStale,
    LinksStale,
    ProjectMissing,
}

impl Graph {
    /// Everything in the inventory that is wrong, risky, or still unknown, most severe first. A part
    /// tells what the whole inventory finds, and finds itself only what it read for too long and how it
    /// differs from providers.
    pub fn problems(&self, paths: &[Path]) -> Vec<Problem> {
        let mut problems = match self.told_problems() {
            Some(problems) => problems,
            None => self.found_problems(paths),
        };
        let mut findings = Findings {
            graph: self,
            problems: Vec::new(),
        };
        findings.check_staleness();
        findings.check_providers();
        problems.extend(findings.problems);
        for problem in &mut problems {
            problem.is_unchangeable = !self.may_change(problem.entity);
            let links = self.operational_links(problem.entity);
            problem.runbook_url = links.runbook_url;
            problem.incident_url = links.incident_url;
        }
        problems.sort_by(|a, b| (a.severity, a.code, &a.label).cmp(&(b.severity, b.code, &b.label)));

        problems
    }

    /// What is wrong in this graph itself, besides what it read.
    pub(super) fn found_problems(&self, paths: &[Path]) -> Vec<Problem> {
        let mut findings = Findings {
            graph: self,
            problems: Vec::new(),
        };

        findings.check_paths(paths);
        findings.check_rules();
        findings.check_dns(paths);
        findings.check_tls(paths);
        findings.check_addresses();
        findings.check_open_addresses();
        findings.check_overlaps();
        findings.check_references();
        findings.check_hosts();
        findings.check_sharing();
        findings.check_exposure();
        findings.check_resilience(paths);
        findings.check_data();
        findings.check_backups();
        findings.check_copies();
        findings.check_monitors();
        findings.check_certificates(paths);
        findings.check_people();
        findings.check_domains();
        findings.check_mail();
        findings.check_zones(paths);
        findings.check_subscriptions(paths);
        findings.check_coverage();
        findings.check_profiles();

        findings.problems
    }
}

struct Findings<'a> {
    graph: &'a Graph,
    problems: Vec<Problem>,
}

/// A problem that was just added, to describe it further.
struct Finding<'a>(Option<&'a mut Problem>);

impl Finding<'_> {
    fn on(mut self, host: Said) -> Self {
        if let Some(problem) = &mut self.0 {
            problem.host = Some(host);
        }

        self
    }

    fn with(mut self, name: &'static str, value: Said) -> Self {
        if let Some(problem) = &mut self.0 {
            problem.values.insert(name, value);
        }

        self
    }

    /// A value that the item of the problem holds itself.
    fn own(self, name: &'static str, value: impl Into<Value>) -> Self {
        let entity = self.0.as_ref().map(|problem| problem.entity);

        match entity {
            Some(entity) => self.with(name, Said::of(entity, value)),
            None => self,
        }
    }

    fn naming(mut self, others: impl IntoIterator<Item = EntityKey>) -> Self {
        if let Some(problem) = &mut self.0 {
            problem.others = others.into_iter().collect();
        }

        self
    }
}

impl Findings<'_> {
    fn add(&mut self, severity: Severity, code: ProblemCode, entity: impl Into<EntityKey>) -> Finding<'_> {
        let entity = entity.into();

        if self.graph.is_decommissioned(entity) {
            return Finding(None);
        }

        self.problems.push(Problem {
            code,
            severity,
            entity,
            label: self.graph.label(entity),
            host: None,
            values: Values::default(),
            others: Vec::new(),
            has_hidden_cause: false,
            is_unchangeable: false,
            runbook_url: None,
            incident_url: None,
        });

        Finding(self.problems.last_mut())
    }

    /// Reports information that is missing, unless the field was marked as not applicable.
    fn missing(
        &mut self,
        severity: Severity,
        code: ProblemCode,
        entity: impl Into<EntityKey>,
        field: &str,
    ) -> Finding<'_> {
        let entity = entity.into();

        if self.graph.field_states(entity).get(field) == Some(&FieldState::NotApplicable) {
            return Finding(None);
        }

        self.add(severity, code, entity).with("field", Said::fixed(field))
    }

    fn check_providers(&mut self) {
        for difference in self.graph.compare().differences {
            let Some(entity) = difference.entity.filter(|_| difference.ignored_id.is_none()) else {
                continue;
            };

            // The key repeats both sides...
            let behind = [&difference.source, &difference.recorded, &difference.observed]
                .into_iter()
                .flat_map(|said| said.from.items().to_vec());
            let key = Said::items(iter::once(entity).chain(behind), difference.key);

            self.add(Severity::Warning, ProblemCode::DiffersFromProvider, entity)
                .with("key", key)
                .with("source", difference.source)
                .with("field", Said::fixed(difference.field))
                .with("recorded", difference.recorded)
                .with("observed", difference.observed);
        }
    }

    fn check_paths(&mut self, paths: &[Path]) {
        let graph = self.graph;
        let used: HashSet<EntityKey> = paths.iter().flat_map(|path| &path.reached).copied().collect();

        for path in paths {
            let subdomain = EntityType::Subdomain.key(path.subdomain_id);

            if path.has(StepNote::HopLoop) || path.has(StepNote::CnameLoop) {
                self.add(Severity::Error, ProblemCode::PathLoop, subdomain)
                    .on(host(graph, path));
            }

            let dead_end = path.steps.iter().find(|step| {
                matches!(
                    step.note,
                    Some(
                        StepNote::NoListener
                            | StepNote::NoMatchingRule
                            | StepNote::RuleWithoutTarget
                            | StepNote::TunnelRulesUnknown
                            | StepNote::TunnelHostUnknown
                            | StepNote::ForwardTargetUnknown
                    )
                )
            });

            if let Some(step) = dead_end {
                let severity = match step.note {
                    Some(
                        StepNote::NoListener
                        | StepNote::TunnelRulesUnknown
                        | StepNote::TunnelHostUnknown
                        | StepNote::ForwardTargetUnknown,
                    ) => Severity::Info,
                    _ => Severity::Warning,
                };
                let note = serde_json::to_value(step.note).unwrap_or_default();
                let host = host(graph, path);
                self.add(severity, ProblemCode::PathIncomplete, subdomain)
                    .on(host)
                    .with("note", Said::fixed(note))
                    .with("at", Said::words(&step.label));
            }
        }

        for workload in &self.graph.workloads {
            if self.graph.is_production(workload.id)
                && workload.serves_requests()
                && !used.contains(&workload.into())
                // Its address at the provider itself, such as `name.workers.dev`, may be all it needs...
                && !workload.is_at_edge()
                && !self.graph.is_called(workload.deployment_id)
            {
                self.missing(
                    Severity::Warning,
                    ProblemCode::ProdWorkloadUnused,
                    workload,
                    "subdomain",
                );
            }
        }

        for hop in &self.graph.hops {
            let is_public = self.graph.listeners.iter().any(|listener| {
                listener.hop_id == hop.id
                    && listener
                        .ip_id
                        .and_then(|id| self.graph.find::<Ip>(id))
                        .is_some_and(|ip| ip.exposure == Some(Exposure::Public))
            });

            let tunnel = self.graph.observed_tunnel(hop);
            // Nothing in DNS shows that a private network goes through it...
            let is_private = tunnel.is_some_and(|tunnel| tunnel.is_private_network);
            // A router says itself what it's for, and much of that never has a hostname...
            let is_read = hop.category == HopCategory::Forwarding && !hop.attributes["account_id"].is_null();

            if !used.contains(&hop.into()) {
                // No hostname leads to a database, which is a problem of its own when it's open...
                let listeners = self.graph.active_listeners_of(hop.into());
                let is_for_data = !listeners.is_empty()
                    && listeners
                        .iter()
                        .all(|listener| self.graph.database_behind(listener).is_some());

                if !is_private && !is_read && !is_for_data && (is_public || hop.category == HopCategory::Proxy) {
                    self.add(Severity::Info, ProblemCode::HopUnused, hop);
                }
            } else if let Some(tunnel) = tunnel {
                let severity = match tunnel.status {
                    TunnelStatus::Down | TunnelStatus::Inactive => Severity::Error,
                    TunnelStatus::Degraded => Severity::Warning,
                    TunnelStatus::Healthy | TunnelStatus::Unknown => continue,
                };
                self.add(severity, ProblemCode::TunnelDown, hop)
                    .with("status", Said::read(json!(tunnel.status)));
            }
        }
    }

    fn check_rules(&mut self) {
        for rule in &self.graph.rules {
            let target = rule.target_workload_id.and_then(|id| self.graph.find::<Workload>(id));

            // A path such as /ws can go to another process of the same app, which isn't found by itself. And a
            // panel knows for every domain which port of the app it's for...
            let is_own_process = rule.attributes["discovered"] == json!(true)
                && (rule.match_path.is_some() || !rule.attributes["account_id"].is_null());

            if let (Some(target_port), Some(listen_port)) =
                (rule.target_port, target.and_then(|workload| workload.listen_port))
                && target_port != listen_port
                && !is_own_process
            {
                self.add(Severity::Error, ProblemCode::PortMismatch, rule)
                    .own("target_port", target_port)
                    .with("listen_port", Said::items(target.map(EntityKey::from), listen_port));
            }
        }

        let active = |lifecycle| lifecycle == Lifecycle::Active;

        for rules in duplicates(self.graph.rules.iter().filter(|rule| active(rule.lifecycle)), |rule| {
            let host = rule.match_host.as_ref().map(|host| host.to_lowercase());
            Some((rule.listener_id, host, rule.match_path.clone()))
        }) {
            if self.graph.share_requests(&rules) {
                continue;
            }

            let count = Said::items(rules.iter().map(|rule| EntityKey::from(*rule)), rules.len());
            self.add(Severity::Error, ProblemCode::DuplicateMatch, rules[0])
                .with("count", count);
        }

        for listeners in duplicates(
            self.graph
                .listeners
                .iter()
                .filter(|listener| active(listener.lifecycle)),
            |listener| Some((listener.ip_id?, listener.port?, listener.protocol.to_lowercase())),
        ) {
            // Servers behind one router share its public address, and only the router decides who gets what...
            let is_router = |listener: &&&HopListener| {
                let hop = self.graph.find::<Hop>(listener.hop_id);

                hop.is_some_and(|hop| hop.category == HopCategory::Forwarding)
            };
            let (routers, others): (Vec<&&HopListener>, Vec<_>) = listeners.iter().partition(is_router);
            let server_of = |listener: &&&HopListener| {
                let hop = EntityType::Hop.key(listener.hop_id);

                self.graph.servers_of(hop).first().map(|server| server.id)
            };
            let servers: HashSet<Option<u64>> = others.iter().map(server_of).collect();
            let are_apart = servers.len() == others.len() && !servers.contains(&None);

            if routers.len() <= 1 && (others.len() == 1 || are_apart) {
                continue;
            }

            // Its address rather than its label, which tells apart addresses that look alike elsewhere...
            let ip = listeners[0].ip_id.and_then(|id| self.graph.find::<Ip>(id));
            let address = ip.map_or("", |ip| ip.address.as_str());
            let address = format!("{address}:{}", listeners[0].port.unwrap_or_default());
            let ip = ip.map(EntityKey::from);
            let all = listeners.iter().map(|listener| EntityKey::from(*listener));

            self.add(Severity::Error, ProblemCode::ListenerConflict, listeners[0])
                .with(
                    "address",
                    Said::items(ip.into_iter().chain([listeners[0].into()]), address),
                )
                .with("count", Said::items(all, listeners.len()));
        }

        for workloads in duplicates(
            self.graph
                .workloads
                .iter()
                .filter(|workload| active(workload.lifecycle)),
            |workload| {
                let server = self.graph.hosts_of(workload).first().copied();

                // The same loopback address on two servers, or in two containers of a cluster, is not the same address...
                if server.is_some_and(|server| !server.is_machine()) {
                    return None;
                }

                Some((
                    server.map(|server| server.id),
                    workload.listen_address.clone()?,
                    workload.listen_port?,
                ))
            },
        ) {
            // What was read from a server is what runs there, such as one PHP-FPM for several websites...
            if workloads
                .iter()
                .all(|workload| workload.attributes["discovered"] == json!(true))
            {
                continue;
            }

            let address = workloads[0].listen_address.clone().unwrap_or_default();
            let all = workloads.iter().map(|workload| EntityKey::from(*workload));

            self.add(Severity::Warning, ProblemCode::ListenConflict, workloads[0])
                .own(
                    "address",
                    format!("{address}:{}", workloads[0].listen_port.unwrap_or_default()),
                )
                .with("count", Said::items(all, workloads.len()));
        }
    }

    fn check_dns(&mut self, paths: &[Path]) {
        let graph = self.graph;
        let with_records: HashSet<u64> = graph.dns_records.iter().map(|record| record.subdomain_id).collect();
        for subdomain in &self.graph.subdomains {
            if subdomain.domain_id.is_none() {
                self.add(Severity::Error, ProblemCode::SubdomainOrphan, subdomain)
                    .on(Said::label(graph, subdomain));
            }

            let has_dns = with_records.contains(&subdomain.id);
            let has_app = self
                .graph
                .apps
                .iter()
                .any(|app| app.service_name.eq_ignore_ascii_case(&subdomain.hostname));

            if !has_dns && has_app && subdomain.lifecycle != Lifecycle::Planned {
                self.add(Severity::Error, ProblemCode::DnsMissing, subdomain)
                    .on(Said::label(graph, subdomain));
            }
        }

        for record in &self.graph.dns_records {
            self.check_target(record);

            let subdomain = self.graph.find::<Subdomain>(record.subdomain_id);

            if subdomain.is_none_or(|subdomain| subdomain.domain_id.is_none()) {
                self.add(Severity::Error, ProblemCode::DnsWithoutZone, record);
            }
        }

        for path in paths {
            let Some(words) = &path.address else { continue };
            let address = words.text.as_str();
            let is_production = path.workload_id.is_some_and(|id| self.graph.is_production(id));

            if !is_production || !path.listeners.is_empty() {
                continue;
            }

            let owner = self.graph.compute_nodes.iter().find(|server| {
                server.recorded_public_ip() == Some(address)
                    && server
                        .environment_id
                        .and_then(|id| self.graph.find::<Environment>(id))
                        .is_some_and(|environment| environment.class == EnvironmentClass::Nonprod)
            });

            if let Some(server) = owner {
                self.add(
                    Severity::Warning,
                    ProblemCode::ProdDnsOtherEnv,
                    EntityType::Subdomain.key(path.subdomain_id),
                )
                .on(host(graph, path))
                .with("target", Said::words(words))
                .with("server", Said::label(graph, server));
            }
        }
    }

    fn check_target(&mut self, record: &DnsRecord) {
        let graph = self.graph;
        let subdomain = EntityType::Subdomain.key(record.subdomain_id);
        let host = self.graph.label(subdomain);
        let target = record.target.trim_end_matches('.');
        let edge = self.graph.edge_of(record, &host);

        // Nobody gets to the target when something at the edge answers instead...
        if (target == NO_SERVER && record.proxied != Some(false))
            || edge.is_some_and(|edge| self.graph.answer_at(edge, &host).is_some())
        {
            return;
        }

        let (severity, reason) = match record.record_type.as_str() {
            "A" | "AAAA" => match self.graph.ip_at(target, record) {
                Some(ip) if ip.lifecycle == Lifecycle::Decommissioned => (Severity::Error, "ip_decommissioned"),
                Some(_) => return,
                None if self.graph.ips_at(target).next().is_some() => (Severity::Error, "ip_unclear"),
                None => (Severity::Error, "ip_unknown"),
            },
            "CNAME" => match (self.graph.subdomain_named(target), EdgeTarget::of(target)) {
                (Some(subdomain), _) if subdomain.lifecycle == Lifecycle::Decommissioned => {
                    (Severity::Error, "subdomain_decommissioned")
                }
                (Some(_), _) => return,
                (None, _) if proves_ownership(&target.to_lowercase()) => return,
                (None, Some(EdgeTarget::Bucket)) if edge.is_some() => return,
                (None, Some(EdgeTarget::Tunnel(id))) if self.graph.tunnel(id).is_some() => return,
                (None, Some(EdgeTarget::Tunnel(_))) if self.graph.knows_all_tunnels(record) => {
                    (Severity::Error, "tunnel_missing")
                }
                (None, Some(EdgeTarget::Tunnel(_))) => (Severity::Info, "tunnel_unknown"),
                (None, _) if self.graph.is_below_own_domain(target) => (Severity::Warning, "outside_inventory"),
                (None, _) => return,
            },
            _ => return,
        };

        self.add(severity, ProblemCode::DnsDangling, record)
            .on(Said::label(graph, subdomain))
            .own("target", target)
            .with("reason", Said::fixed(reason));
    }

    fn check_tls(&mut self, paths: &[Path]) {
        let graph = self.graph;
        for path in paths {
            let listeners: Vec<_> = path
                .listeners
                .iter()
                .filter_map(|&id| self.graph.find::<HopListener>(id))
                .collect();

            if !listeners.iter().any(|listener| listener.port == Some(443)) {
                continue;
            }

            let subdomain = EntityType::Subdomain.key(path.subdomain_id);
            let certificates_of = |listener: &HopListener| -> Vec<&Certificate> {
                self.graph
                    .certificates
                    .iter()
                    .filter(|certificate| {
                        certificate.listener_id == listener.id && certificate.lifecycle != Lifecycle::Decommissioned
                    })
                    .collect()
            };

            let is_proxied = self.graph.dns_records.iter().any(|record| {
                record.subdomain_id == path.subdomain_id
                    && record.lifecycle != Lifecycle::Decommissioned
                    && record.proxied == Some(true)
            });
            let has_live_cert = self
                .graph
                .monitor_of(subdomain)
                .is_some_and(|monitor| monitor.certificate_expires_at.is_some());
            let is_terminated = is_proxied
                || has_live_cert
                || listeners.iter().any(|listener| {
                    let mode = self.graph.find::<Hop>(listener.hop_id).and_then(|hop| hop.tls_mode);

                    matches!(mode, Some(TlsMode::Terminate | TlsMode::Reencrypt))
                        || !certificates_of(listener).is_empty()
                });

            let uncovered = listeners.iter().find_map(|listener| {
                let certificates = certificates_of(listener);
                let hostnames: Vec<_> = certificates
                    .iter()
                    .flat_map(|certificate| split_list(&certificate.hostnames))
                    .collect();

                // Visitors come in at a wildcard with the names below it...
                let mut visited: Vec<(&str, EntityKey)> = self
                    .graph
                    .active_rules_at((*listener).into())
                    .filter(|rule| self.graph.is_for(rule, &path.host))
                    .filter_map(|rule| Some((rule.match_host.as_deref()?, rule.into())))
                    .collect();

                if visited.is_empty() {
                    visited.push((&path.host, subdomain));
                }

                visited.retain(|(host, _)| !hostnames.iter().any(|name| covers_host(name, host)));

                (!hostnames.is_empty() && !visited.is_empty()).then(|| {
                    let certificates = certificates.iter().map(|certificate| EntityKey::from(*certificate));
                    let missing: Vec<&str> = visited.iter().map(|(host, _)| *host).collect();
                    (
                        Said::items(certificates, hostnames.join(", ")),
                        Said::items(visited.iter().map(|(_, key)| *key), missing.join(", ")),
                    )
                })
            });

            if !is_terminated {
                self.add(Severity::Warning, ProblemCode::TlsTerminationUnknown, subdomain)
                    .on(host(graph, path));
            }

            if let Some((hostnames, missing)) = uncovered {
                self.add(Severity::Error, ProblemCode::CertHostname, subdomain)
                    .on(host(graph, path))
                    .with("hostnames", hostnames)
                    .with("missing", missing);
            }
        }

        for hop in &self.graph.hops {
            let forwards_http = self.graph.rules.iter().any(|rule| {
                rule.target_port == Some(80)
                    && self
                        .graph
                        .find::<HopListener>(rule.listener_id)
                        .is_some_and(|listener| listener.hop_id == hop.id && listener.port != Some(80))
                    && !self.graph.stays_on_server(hop, rule)
            });

            if hop.tls_mode == Some(TlsMode::Terminate) && forwards_http {
                self.missing(Severity::Warning, ProblemCode::HttpAfterTls, hop, "encryption");
            }
        }
    }

    fn check_addresses(&mut self) {
        for ip in &self.graph.ips {
            let network = ip.network_id.and_then(|id| self.graph.find::<Network>(id));
            let cidr = network.and_then(|network| network.cidr.as_deref());

            let (Some(network), Some(cidr), Ok(address)) = (network, cidr, ip.address.parse::<IpAddr>()) else {
                continue;
            };

            if cidr.parse::<Cidr>().is_ok_and(|range| !range.contains(address)) {
                self.add(Severity::Error, ProblemCode::IpOutsideCidr, ip)
                    .with("cidr", Said::of(network, cidr));
            }
        }
    }

    fn check_references(&mut self) {
        let graph = self.graph;
        // A DNS record that points at a decommissioned IP is reported as dangling instead...
        for edge in self.graph.edges.iter().filter(|edge| edge.via != "target") {
            if self.graph.is_decommissioned(edge.to) {
                self.add(Severity::Error, ProblemCode::RefsDecommissioned, edge.from)
                    .with("target", Said::label(graph, edge.to))
                    .with("target_type", Said::fixed(edge.to.entity_type.name()));
            }
        }
    }

    fn check_sharing(&mut self) {
        let uses_in = |users: Vec<EntityKey>| -> BTreeSet<bool> {
            users
                .into_iter()
                .filter(|&user| !self.graph.is_decommissioned(user))
                .filter_map(|user| self.graph.class_of(user))
                .map(|class| class == EnvironmentClass::Prod)
                .collect()
        };
        let shared_resources: Vec<_> = self
            .graph
            .data_resources
            .iter()
            .filter(|resource| uses_in(self.graph.relating(*resource, RelationType::BindsTo).collect()).len() > 1)
            .collect();
        let shared_servers: Vec<_> = self
            .graph
            .compute_nodes
            .iter()
            .filter(|server| uses_in(self.graph.relating(*server, RelationType::RunsOn).collect()).len() > 1)
            .collect();

        for resource in shared_resources {
            self.add(Severity::Error, ProblemCode::SharedData, resource);
        }

        // What runs at a provider is kept apart there...
        for server in shared_servers
            .into_iter()
            .filter(|server| server.category != ComputeCategory::ManagedPlatform)
        {
            self.add(Severity::Warning, ProblemCode::SharedHost, server);
        }
    }

    fn check_exposure(&mut self) {
        let graph = self.graph;
        for listener in &self.graph.listeners {
            let database = self
                .graph
                .database_behind(listener)
                .filter(|_| listener.lifecycle == Lifecycle::Active && self.graph.is_open_to_anyone(listener));

            if let Some(database) = database {
                let rules = self.graph.active_rules_at(listener.into()).map(EntityKey::from);
                let behind = Said::items(iter::once(listener.into()).chain(rules), database);
                self.missing(Severity::Error, ProblemCode::DatabaseExposed, listener, "public_access")
                    .with("database", behind);
            }
        }

        for store in &self.graph.data_stores {
            if let Some((server, port)) = self.graph.open_port_of(store) {
                self.missing(Severity::Warning, ProblemCode::DatabaseExposed, store, "public_access")
                    .with("server", Said::label(graph, server))
                    .with("port", Said::read(port));
            }
        }
    }

    fn check_resilience(&mut self, paths: &[Path]) {
        let graph = self.graph;
        for deployment in self.graph.deployments.iter().filter(|it| self.graph.is_critical(it)) {
            for target in self.graph.related(deployment, RelationType::DependsOn) {
                let is_hard = self
                    .graph
                    .relation(deployment, RelationType::DependsOn, target)
                    .is_some_and(|relation| relation.fields["strength"] == "hard");

                if let Some(target) = self.graph.find::<Deployment>(target.id).filter(|_| is_hard)
                    && let Some(reason) = self.weakness_of(target)
                {
                    self.add(Severity::Error, ProblemCode::TierInversion, deployment)
                        .with("target", Said::label(graph, target))
                        .with("reason", Said::fixed(reason));
                }
            }

            for workload in self.graph.workloads_of(deployment) {
                if workload.fewest_instances() == Some(1) {
                    self.add(Severity::Warning, ProblemCode::SpofInstance, workload);
                }

                let hosts = self.graph.live_hosts_of(workload);
                let Some(machine) = self.graph.machine_under(&hosts) else {
                    continue;
                };
                let instances = usize::max(
                    self.graph.count_apart(&hosts),
                    workload.fewest_instances().unwrap_or(1) as usize,
                );

                let server = Said::label(graph, machine);
                if instances > 1 {
                    let counted = hosts.iter().map(|host| EntityKey::from(*host));
                    self.add(Severity::Warning, ProblemCode::SpofHost, workload)
                        .with("server", server)
                        .with("instances", Said::items(counted.chain([workload.into()]), instances));
                } else if !self.graph.is_restarted_elsewhere(machine) {
                    self.add(Severity::Info, ProblemCode::SpofHost, workload)
                        .with("server", server);
                }
            }
        }

        for (hop, apps) in self.graph.single_ways(paths) {
            let names: Vec<&str> = apps.iter().take(3).map(|app| app.service_name.as_str()).collect();
            let all = || apps.iter().map(|app| EntityKey::from(*app));

            self.missing(Severity::Warning, ProblemCode::SpofHop, hop, "standby")
                .with("count", Said::items(all(), apps.len()))
                .with("apps", Said::items(all(), names.join(", ")));
        }
    }

    /// Why something critical shouldn't rely on a deployment, if there is a reason.
    fn weakness_of(&self, target: &Deployment) -> Option<&'static str> {
        let tier = self.graph.find::<App>(target.app_id).and_then(|app| app.tier);

        if tier.is_some_and(|tier| tier > 1) {
            Some("tier")
        } else if self.graph.class_of(target.into()) != Some(EnvironmentClass::Prod) {
            Some("environment")
        } else if target.lifecycle == Lifecycle::Deprecated {
            Some("deprecated")
        } else if self.graph.related(target, RelationType::OwnedBy).next().is_none() {
            Some("owner")
        } else {
            None
        }
    }

    fn check_data(&mut self) {
        for store in &self.graph.data_stores {
            if store.backup_schedule.is_none() {
                let is_replica = self.graph.related(store, RelationType::ReplicaOf).next().is_some();

                if self.graph.keeps_production_data(store) && !is_replica {
                    self.missing(
                        Severity::Warning,
                        ProblemCode::BackupPolicyMissing,
                        store,
                        "backup_schedule",
                    );
                }

                continue;
            }

            let Some(tested_on) = store.last_restore_test else {
                self.missing(
                    Severity::Warning,
                    ProblemCode::RestoreUntested,
                    store,
                    "last_restore_test",
                );
                continue;
            };

            let age = -self.graph.days_left(tested_on);
            let max = self.graph.restore_test_max_days;

            if age > max {
                self.add(Severity::Warning, ProblemCode::RestoreStale, store)
                    .own("days", age)
                    .with("max", Said::fixed(max));
            }
        }
    }

    fn check_backups(&mut self) {
        let graph = self.graph;
        for store in &self.graph.data_stores {
            if let Some(machine) = self.graph.machine_under_backup(store) {
                let is_planned = self.graph.plan_of(store.id).is_some();

                self.add(Severity::Warning, ProblemCode::BackupSameServer, store)
                    .with("server", Said::label(graph, machine))
                    .own("is_planned", is_planned);
            }
        }

        for plan in &self.graph.backup_plans {
            let Some(store) = self.graph.find::<DataStore>(plan.data_store_id) else {
                continue;
            };
            let is_own = |backup: &&Backup| backup.backup_plan_id == plan.id;
            let finished = self.graph.finished_backups.iter().find(is_own);
            let tested = self.graph.tested_backups.iter().find(is_own);

            if let Some((backup, failure)) = finished.and_then(|backup| Some((backup, backup.failure.as_deref()?))) {
                self.add(Severity::Error, ProblemCode::BackupFailed, store)
                    .with("reason", Said::failure(backup.id, failure, false));
            }

            if self.graph.is_overdue(plan) {
                let running = self.graph.running_backups.iter().find(is_own);
                self.add(Severity::Error, ProblemCode::BackupOverdue, store)
                    .own("is_running", running.is_some())
                    .own("since", json!(running.or(finished).map(|backup| backup.started_at)));
            }

            if let Some((backup, failure)) = tested.and_then(|backup| Some((backup, backup.test_failure.as_deref()?))) {
                self.add(Severity::Error, ProblemCode::RestoreFailed, store)
                    .with("reason", Said::failure(backup.id, failure, true));
            }
        }
    }

    fn check_monitors(&mut self) {
        let now = laravel::now().timestamp();

        for Target { monitor, entity, .. } in self.graph.targets() {
            let Some(entity) = entity.filter(|_| !monitor.is_paused) else {
                continue;
            };

            if monitor.status == MonitorStatus::Down {
                self.add(Severity::Error, ProblemCode::NotAnswering, entity)
                    .with("reason", Said::read(monitor.failure.as_deref()));
            }

            if let Some(expiry) = monitor.expiring_certificate(now) {
                let days = expiry.duration_since(now).as_secs().div_euclid(86400);
                let severity = if days <= CRITICAL_DAYS {
                    Severity::Error
                } else {
                    Severity::Warning
                };
                self.add(severity, ProblemCode::CertificateExpiring, entity)
                    .with("days", Said::read(days));
            }
        }
    }

    fn check_people(&mut self) {
        let graph = self.graph;
        for deployment in &self.graph.deployments {
            let people: Vec<_> = self
                .graph
                .related(deployment, RelationType::AssignedTo)
                .filter_map(|key| self.graph.find::<Person>(key.id))
                .collect();

            for person in people.iter().filter(|person| !person.active) {
                self.add(Severity::Warning, ProblemCode::PicInactive, deployment)
                    .with("person", Said::label(graph, *person));
            }

            if self.graph.is_critical(deployment) && people.len() == 1 {
                self.add(Severity::Warning, ProblemCode::Tier1SinglePic, deployment)
                    .with("person", Said::label(graph, people[0]));
            }
        }
    }

    fn check_domains(&mut self) {
        for domain in &self.graph.domains {
            let care = self.graph.domain_care(domain);

            if care.registrar.is_none() {
                self.missing(
                    Severity::Warning,
                    ProblemCode::DomainRegistrarUnknown,
                    domain,
                    "registered_at",
                );
            }

            if care.dns_host.is_none() {
                self.missing(
                    Severity::Warning,
                    ProblemCode::DomainDnsHostUnknown,
                    domain,
                    "dns_hosted_at",
                );
            }

            if care.nameservers_match == Some(false) {
                let hosts = self.graph.related(domain, RelationType::DnsHostedAt);
                self.add(Severity::Error, ProblemCode::DomainNsMismatch, domain)
                    .with("dns_host", Said::items(hosts, care.dns_host))
                    .own("nameservers", domain.nameservers.clone());
            }
        }
    }

    fn check_mail(&mut self) {
        for domain in &self.graph.domains {
            let Some(route) = self.graph.mail_route(domain) else {
                continue;
            };
            let records = route.records;

            if records.is_broken {
                self.add(Severity::Error, ProblemCode::NameserversSilent, domain)
                    .own("nameservers", domain.nameservers.clone());
                continue;
            }

            let Some(arrival) = route.arrivals.first() else {
                if let Some(mailbox) = route.mailbox {
                    self.add(Severity::Error, ProblemCode::MailUndeliverable, domain)
                        .with("mailbox", mailbox);
                }
                continue;
            };

            // Senders try the next server when one has no address, so email only stays out when none has...
            if records.servers.iter().all(|server| server.addresses.is_empty())
                && let Some(server) = records.servers.first()
            {
                self.add(Severity::Error, ProblemCode::MailUndeliverable, domain)
                    .with("host", Said::read(server.host.as_str()));
            }

            if route.is_detour {
                self.add(Severity::Warning, ProblemCode::MailDetour, domain)
                    .with("arrival", arrival.clone())
                    .with("mailbox", route.mailbox.clone().unwrap_or_else(Said::nothing));
            }

            // A spare server elsewhere is fine, unless that's a service with mailboxes of its own...
            if route.arrivals.len() > 1
                && records
                    .servers
                    .iter()
                    .any(|server| MailService::of_host(&server.host).is_some())
            {
                self.add(Severity::Warning, ProblemCode::MailSplit, domain)
                    .with("places", Said::joined(&route.arrivals, ", "));
            }

            let slowest = records.servers.iter().max_by_key(|server| server.greeting_ms);

            if let Some((server, greeting_ms)) = slowest.and_then(|server| Some((server, server.greeting_ms?)))
                && greeting_ms >= SLOW_GREETING_MS
            {
                self.add(Severity::Warning, ProblemCode::MailServerSlow, domain)
                    .with("host", Said::read(server.host.as_str()))
                    .with("seconds", Said::read(greeting_ms / 1000));
            }

            self.check_senders(domain, records, route.sender);
        }
    }

    /// Checks whether other mail servers can tell that email is really from the domain, without which
    /// they hold it back, refuse it, or put it with the spam.
    fn check_senders(&mut self, domain: &Domain, records: &MailRecords, sender: Option<&MailService>) {
        let include = sender.map(|service| service.spf);

        match &records.spf {
            None => {
                self.add(Severity::Warning, ProblemCode::SpfMissing, domain)
                    .with("include", Said::fixed(include));
            }
            Some(spf) => {
                if let Some(fault) = &spf.fault {
                    let (reason, detail) = match fault {
                        SpfFault::Repeated => ("repeated", None),
                        SpfFault::InvalidTerm(term) => ("invalid_term", Some(term.clone())),
                        SpfFault::EmptyInclude(name) => ("empty_include", Some(name.clone())),
                        SpfFault::TooManyLookups => ("too_many_lookups", None),
                    };

                    self.add(Severity::Error, ProblemCode::SpfBroken, domain)
                        .with("reason", Said::fixed(reason))
                        .with("detail", Said::read(detail));
                }

                if let Some(service) = sender.filter(|service| !spf.includes.iter().any(|name| service.owns(name))) {
                    self.add(Severity::Warning, ProblemCode::SpfIncomplete, domain)
                        .with("service", Said::fixed(service.name))
                        .with("include", Said::fixed(service.spf));
                }
            }
        }

        if let Some((service, key)) = sender.and_then(|service| Some((service, service.dkim?)))
            && !records.dkim.iter().any(|found| found == key)
        {
            self.add(Severity::Info, ProblemCode::DkimMissing, domain)
                .with("service", Said::fixed(service.name))
                .with("key", Said::fixed(key));
        }

        if records.dmarc.is_none() {
            self.add(Severity::Info, ProblemCode::DmarcMissing, domain);
        }
    }

    fn check_zones(&mut self, paths: &[Path]) {
        for domain in &self.graph.domains {
            let Some(review) = self.graph.review_zone(domain, None, paths) else {
                continue;
            };
            // What is wrong with where email arrives and who sends it is already told in more detail...
            let conflicts = review
                .findings
                .iter()
                .filter(|finding| finding.kind == IssueKind::Conflict)
                .filter(|finding| !matches!(finding.code, ZoneIssue::MailSplit | ZoneIssue::SpfBroken))
                .count();
            let leftovers: usize = review
                .findings
                .iter()
                // A hosting makes a new proof whenever it renews a certificate, so those come back...
                .filter(|finding| finding.kind == IssueKind::Useless && finding.code != ZoneIssue::TemporaryProof)
                .map(|finding| finding.remove.len())
                .sum();

            if conflicts > 0 {
                self.add(Severity::Warning, ProblemCode::DnsConflict, domain)
                    .with("count", Said::read(conflicts));
            }
            if leftovers > 0 {
                self.add(Severity::Info, ProblemCode::DnsLeftover, domain)
                    .with("count", Said::read(leftovers));
            }
        }
    }

    fn check_subscriptions(&mut self, paths: &[Path]) {
        let graph = self.graph;
        let severity_at = |days: i64| {
            if days <= CRITICAL_DAYS {
                Severity::Error
            } else {
                Severity::Warning
            }
        };

        for subscription in &self.graph.subscriptions {
            let billing = self.graph.billing(subscription);

            if self.graph.related(subscription, RelationType::Covers).next().is_none() {
                self.missing(
                    Severity::Warning,
                    ProblemCode::SubscriptionCoversNothing,
                    subscription,
                    "covers",
                );
            }

            if billing.needs_split {
                let projects = billing
                    .shares
                    .iter()
                    .map(|share| EntityType::Project.key(share.project_id));
                self.add(Severity::Info, ProblemCode::SubscriptionSplitMissing, subscription)
                    .with("projects", Said::items(projects, billing.shares.len()));
            }

            if subscription.skips_expiry() {
                continue;
            }

            if billing.days_left.is_none() {
                self.missing(
                    Severity::Warning,
                    ProblemCode::SubscriptionExpiryUnknown,
                    subscription,
                    "expires_on",
                );
            }

            let Some(days) = self.graph.days_left_to_renew(subscription) else {
                continue;
            };

            let code = match days {
                ..0 => ProblemCode::SubscriptionExpiryPast,
                0..=CRITICAL_DAYS => ProblemCode::SubscriptionExpiryCritical,
                _ => ProblemCode::SubscriptionExpiry,
            };
            self.add(severity_at(days), code, subscription).own("days", days);

            if subscription.auto_renew != Some(true) {
                self.add(severity_at(days), ProblemCode::SubscriptionAutoRenew, subscription)
                    .own("days", days)
                    .own("auto_renew", subscription.auto_renew);
            }
        }

        for path in paths {
            if !path.workload_id.is_some_and(|id| self.graph.is_production(id)) {
                continue;
            }

            for subscription in self.graph.subscriptions_of(path) {
                if let Some(days) = self.graph.days_left_to_renew(subscription) {
                    let host = host(graph, path);

                    self.add(
                        severity_at(days),
                        ProblemCode::ProdSubscriptionExpiring,
                        EntityType::Subdomain.key(path.subdomain_id),
                    )
                    .on(host)
                    .with("subscription", Said::label(graph, subscription))
                    .with("days", Said::of(subscription, days));
                }
            }
        }
    }

    fn check_coverage(&mut self) {
        let covers = "covers";

        for domain in &self.graph.domains {
            if self.graph.domain_subscription(domain).is_none() {
                self.missing(Severity::Warning, ProblemCode::PaidWithoutSubscription, domain, covers);
            }
        }

        for server in &self.graph.compute_nodes {
            if self.graph.coverage(server) == Coverage::Unknown {
                self.missing(Severity::Warning, ProblemCode::PaidWithoutSubscription, server, covers);
            }
        }

        let is_covered = |certificate: &Certificate| self.graph.subscriptions_covering(certificate).next().is_some();
        let bought: HashSet<_> = self
            .graph
            .certificates
            .iter()
            .filter(|certificate| is_covered(certificate))
            .filter_map(purchase_of)
            .collect();

        for certificate in &self.graph.certificates {
            let is_free = certificate.issuer.as_deref().is_some_and(|issuer| {
                let issuer = issuer.to_lowercase();
                FREE_ISSUERS.iter().any(|free| issuer.contains(free))
            });

            if !is_free
                && !is_covered(certificate)
                && !purchase_of(certificate).is_some_and(|purchase| bought.contains(&purchase))
            {
                self.missing(
                    Severity::Warning,
                    ProblemCode::PaidWithoutSubscription,
                    certificate,
                    covers,
                );
            }
        }

        for provider in &self.graph.providers {
            let has_internet_line = self.graph.subscriptions.iter().any(|subscription| {
                subscription.provider_id == Some(provider.id) && subscription.service_kind == ServiceKind::IspLink
            });

            if provider.is_isp() && !has_internet_line {
                self.missing(
                    Severity::Warning,
                    ProblemCode::PaidWithoutSubscription,
                    provider,
                    covers,
                );
            }
        }
    }

    fn check_profiles(&mut self) {
        let clients_with = |rel_type| -> BTreeSet<u64> {
            self.graph
                .deployments
                .iter()
                .filter(|deployment| self.graph.related(*deployment, rel_type).next().is_some())
                .flat_map(|deployment| self.graph.clients_of(deployment))
                .collect()
        };
        let (with_teams, with_people) = (
            clients_with(RelationType::OwnedBy),
            clients_with(RelationType::AssignedTo),
        );

        for deployment in &self.graph.deployments {
            let workloads: Vec<_> = self.graph.workloads_of(deployment).collect();

            if workloads.is_empty() {
                self.missing(Severity::Warning, ProblemCode::ProfileWorkload, deployment, "workloads");
            }

            if self.graph.class_of(EntityKey::from(deployment)) != Some(EnvironmentClass::Prod) {
                continue;
            }

            let ownership_severity = if self.graph.is_critical(deployment) {
                Severity::Warning
            } else {
                Severity::Info
            };
            let clients = self.graph.clients_of(deployment);

            for (rel_type, code, exists, clients_with) in [
                (
                    RelationType::OwnedBy,
                    ProblemCode::ProfileOwner,
                    !self.graph.teams.is_empty(),
                    &with_teams,
                ),
                (
                    RelationType::AssignedTo,
                    ProblemCode::ProfilePic,
                    !self.graph.people.is_empty(),
                    &with_people,
                ),
            ] {
                // Another client's teams and people say nothing about this one...
                let is_elsewhere = !clients.is_empty() && !clients_with.is_empty() && clients.is_disjoint(clients_with);

                if exists && !is_elsewhere && self.graph.related(deployment, rel_type).next().is_none() {
                    self.missing(ownership_severity, code, deployment, rel_type.name());
                }
            }

            let has_data = self.graph.related(deployment, RelationType::BindsTo).next().is_some()
                || workloads
                    .iter()
                    .any(|workload| !self.graph.data_of(workload).is_empty());

            if self.graph.is_critical(deployment) && !has_data {
                self.missing(
                    Severity::Info,
                    ProblemCode::ProfileData,
                    deployment,
                    RelationType::BindsTo.name(),
                );
            }
        }

        for workload in &self.graph.workloads {
            if workload.serves_requests() && workload.listen_port.is_none() && self.graph.needs_port(workload) {
                self.missing(Severity::Warning, ProblemCode::ProfileListen, workload, "listen_port");
            }

            if self.graph.related(workload, RelationType::RunsOn).next().is_none() {
                self.missing(Severity::Warning, ProblemCode::ProfileRunsOn, workload, "runs_on");
            }
        }

        for server in &self.graph.compute_nodes {
            if server.host_type.is_none() && server.is_machine() {
                self.missing(Severity::Info, ProblemCode::ComputeTypeUnknown, server, "host_type");
            }

            if server.site.is_none() && server.location.is_none() && server.provider_id.is_none() {
                self.missing(Severity::Info, ProblemCode::ComputePlacementUnknown, server, "site");
            }
        }

        for key in self.graph.keys().filter(|key| needs_project(key.entity_type)) {
            // An item that gets its projects from another one is fixed there...
            let is_fixed_elsewhere = self
                .graph
                .project_parents(key)
                .iter()
                .any(|parent| needs_project(parent.entity_type));

            if !is_fixed_elsewhere && self.graph.effective_projects(key).ids.is_empty() {
                self.missing(
                    Severity::Info,
                    ProblemCode::ProjectMissing,
                    key,
                    RelationType::BelongsToProject.name(),
                );
            }
        }
    }
}

impl Graph {
    pub fn is_decommissioned(&self, key: EntityKey) -> bool {
        self.lifecycle(key) == Some("decommissioned")
    }

    pub fn is_overdue(&self, plan: &BackupPlan) -> bool {
        let is_own = |backup: &&Backup| backup.backup_plan_id == plan.id;

        if let Some(running) = self.running_backups.iter().find(is_own) {
            return running.should_be_finished();
        }

        self.finished_backups
            .iter()
            .find(is_own)
            .zip(self.scheduled_since())
            .and_then(|(finished, since)| plan.is_overdue(finished, since).ok())
            .unwrap_or(false)
    }

    /// Whether another deployment needs this one.
    fn is_called(&self, deployment_id: u64) -> bool {
        self.relating(EntityType::Deployment.key(deployment_id), RelationType::DependsOn)
            .any(|caller| !self.is_decommissioned(caller))
    }

    /// Whether rules for the same requests spread them over several proxies or copies of one app,
    /// rather than contradict each other.
    fn share_requests(&self, rules: &[&HopRule]) -> bool {
        let app_of = |rule: &&HopRule| {
            let workload = self.find::<Workload>(rule.target_workload_id?)?;

            Some(self.find::<Deployment>(workload.deployment_id)?.app_id)
        };
        let targets: HashSet<_> = rules
            .iter()
            .map(|rule| (rule.target_hop_id, rule.target_workload_id, rule.target_port))
            .collect();
        let app = app_of(&rules[0]);
        // That is what a load balancer is there for, whatever runs on the servers behind it...
        let is_balanced = self
            .find::<HopListener>(rules[0].listener_id)
            .and_then(|listener| self.find::<Hop>(listener.hop_id))
            .is_some_and(Hop::is_load_balancer);

        is_balanced
            || targets.len() == rules.len()
                && (rules.iter().all(|rule| rule.target_hop_id.is_some())
                    || app.is_some() && rules.iter().all(|rule| app_of(rule) == app))
    }

    /// Whether real work stops together with a deployment, unlike where a tier-1 app is only tried out.
    pub(super) fn is_critical(&self, deployment: &Deployment) -> bool {
        self.class_of(deployment.into()) == Some(EnvironmentClass::Prod)
            && self.find::<App>(deployment.app_id).and_then(|app| app.tier) == Some(1)
    }

    fn is_below_own_domain(&self, host: &str) -> bool {
        let host = host.to_lowercase();

        self.domains.iter().any(|domain| {
            host.strip_suffix(&domain.name.to_lowercase())
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    }

    /// Whether the requests of a rule never leave the server or cluster that its hop runs on. Two servers on
    /// the same machine still have a network between them, and so do the servers of a cluster.
    fn stays_on_server(&self, hop: &Hop, rule: &HopRule) -> bool {
        let workload = rule.target_workload_id.map(|id| EntityType::Workload.key(id));
        let target = workload.or(rule.target_hop_id.map(|id| EntityType::Hop.key(id)));
        let from = self.hosts_of(hop);
        let to = target.map(|target| self.hosts_of(target)).unwrap_or_default();

        // What is spread over several servers isn't on any one of them...
        let is_on = |guest: &ComputeNode, host: &ComputeNode| {
            let above = self.servers_of(guest);
            let below = iter::once(&guest).chain(&above);

            above
                .iter()
                .zip(below)
                .take_while(|(_, below)| self.hosts_of(**below).len() == 1)
                .any(|(server, _)| server.id == host.id)
        };
        let is_same = |a: &ComputeNode, b: &ComputeNode| a.id == b.id || is_on(a, b) || is_on(b, a);
        let are_among = |some: &[&ComputeNode], others: &[&ComputeNode]| {
            !some.is_empty() && some.iter().all(|a| others.iter().any(|b| is_same(a, b)))
        };

        are_among(&from, &to) && are_among(&to, &from)
    }

    pub(super) fn class_of(&self, key: EntityKey) -> Option<EnvironmentClass> {
        let environment = match key.entity_type {
            EntityType::Workload => self.environment_of(key.id),
            EntityType::Deployment => self.find(self.find::<Deployment>(key.id)?.environment_id),
            _ => None,
        };

        environment.map(|environment: &Environment| environment.class)
    }

    /// Whether production has something in a store that is lost without a backup, unlike a cache or a queue.
    fn keeps_production_data(&self, store: &DataStore) -> bool {
        if matches!(store.kind.as_str(), "memcached" | "rabbitmq" | "kafka") {
            return false;
        }

        self.data_resources
            .iter()
            .filter(|resource: &&DataResource| resource.store_id == store.id)
            .filter(|resource| !matches!(resource.kind.as_str(), "cache" | "queue"))
            .flat_map(|resource| self.relating(resource, RelationType::BindsTo))
            .any(|user| self.class_of(user) == Some(EnvironmentClass::Prod))
    }
}

fn needs_project(entity_type: EntityType) -> bool {
    matches!(
        entity_type,
        EntityType::Domain
            | EntityType::Subdomain
            | EntityType::ComputeNode
            | EntityType::App
            | EntityType::Deployment
            | EntityType::Workload
            | EntityType::Subscription
            | EntityType::Provider
            | EntityType::DataStore
            | EntityType::Certificate
            | EntityType::Network
            | EntityType::ExternalService
    )
}

/// What tells which certificates are the same one at several listeners, which is only bought once.
fn purchase_of(certificate: &Certificate) -> Option<(BTreeSet<String>, Option<String>)> {
    let names: BTreeSet<_> = split_list(&certificate.hostnames).into_iter().collect();

    (!names.is_empty()).then(|| (names, certificate.issuer.as_deref().map(str::to_lowercase)))
}

/// Groups the items that have the same key, leaving out the ones without a duplicate.
/// The hostname that a path is for.
fn host(graph: &Graph, path: &Path) -> Said {
    Said::label(graph, EntityType::Subdomain.key(path.subdomain_id))
}

fn duplicates<'a, T, K: Eq + Hash + Ord>(
    items: impl Iterator<Item = &'a T>,
    key: impl Fn(&'a T) -> Option<K>,
) -> Vec<Vec<&'a T>> {
    let mut groups: BTreeMap<K, Vec<&T>> = BTreeMap::new();

    for item in items {
        if let Some(key) = key(item) {
            groups.entry(key).or_default().push(item);
        }
    }

    groups.into_values().filter(|group| group.len() > 1).collect()
}
