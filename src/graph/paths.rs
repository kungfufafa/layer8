use std::collections::{BTreeSet, HashSet};

use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::graph::Graph;
use crate::graph::edge::{EdgeTarget, NO_SERVER};
use crate::models::{
    ComputeCategory, ComputeNode, DataStore, DnsRecord, EntityKey, EntityType, Environment, EnvironmentClass, Hop,
    HopCategory, HopListener, HopRule, Lifecycle, Provider, RelationType, Subdomain, Workload,
};
use crate::sources::Destination;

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
    pub address: Option<Words>,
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
    pub label: Words,
    pub detail: Option<Words>,
    pub entity: Option<EntityKey>,
    pub note: Option<StepNote>,
}

/// What a step says, with the items that it is taken from, so that it's told only to whoever sees them.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub text: String,
    pub from: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The label of an item, which is built from its parents too. A part says it in its own words.
    Label(EntityKey),
    /// What these items hold, which only whoever sees all of them may read.
    Items(Vec<EntityKey>),
    /// Words that no item holds, which anyone may read.
    Nobody,
}

impl Words {
    pub fn label(graph: &Graph, key: impl Into<EntityKey>) -> Self {
        let key = key.into();

        Self {
            text: graph.label(key),
            from: Source::Label(key),
        }
    }

    pub fn of(item: impl Into<EntityKey>, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            from: Source::Items(vec![item.into()]),
        }
    }

    pub fn fixed(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            from: Source::Nobody,
        }
    }
}

impl Serialize for Words {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.text.serialize(serializer)
    }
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
    IpUnclear,
    NoListener,
    NoMatchingRule,
    RuleWithoutTarget,
    HopLoop,
    RouteUnknown,
    ServerUnknown,
    /// The tunnel that DNS leads to isn't in the inventory.
    TunnelUnknown,
    /// The rules of a tunnel are only known on the server that it runs on.
    TunnelRulesUnknown,
    /// It isn't known on which server a tunnel runs.
    TunnelHostUnknown,
    /// The server that a router passes requests on to isn't in the inventory.
    ForwardTargetUnknown,
}

/// Where requests go once DNS and the edge of a provider are behind them.
enum Lead<'a> {
    /// The address that a record points at.
    Address(&'a DnsRecord),
    Tunnel(&'a Hop),
    /// There is nowhere to go on to, whether or not something answered.
    End,
}

impl Path {
    /// Whether the route itself leads to a workload, rather than one that only shares its name.
    pub fn reaches_workload(&self) -> bool {
        self.workload_id.is_some() && !self.has(StepNote::RouteUnknown)
    }

    /// The address that the record of the hostname points at, if it points at one.
    pub fn address(&self) -> Option<&str> {
        self.address.as_ref().map(|address| address.text.as_str())
    }

    pub fn has_dns(&self) -> bool {
        self.status != PathStatus::NoDns
    }

    pub fn has(&self, note: StepNote) -> bool {
        self.steps.iter().any(|step| step.note == Some(note))
    }

    fn found(&mut self, kind: StepKind, entity: impl Into<EntityKey>, label: Words, detail: Option<Words>) {
        self.steps.push(Step {
            kind,
            status: StepStatus::Ok,
            label,
            detail,
            entity: Some(entity.into()),
            note: None,
        });
    }

    fn stuck(&mut self, kind: StepKind, status: StepStatus, note: StepNote, label: Words) {
        self.steps.push(Step {
            kind,
            status,
            label,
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
        self.paths_seen()
            .unwrap_or_else(|| self.subdomains.iter().map(|subdomain| self.path(subdomain)).collect())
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
            reached: self.reached_from(subdomain.into(), &subdomain.hostname),
        };

        match self.follow_dns(subdomain, &mut path) {
            Lead::Address(record) => {
                let address = record.target.trim_end_matches('.');
                path.address = Some(Words::of(record, address));
                self.follow_address(record, address, &mut path);
            }
            Lead::Tunnel(tunnel) => {
                let listeners = self.active_listeners_of(tunnel.into());
                self.follow_hops(tunnel.id, listeners, &mut path);
            }
            Lead::End => {}
        }

        if path.workload_id.is_none()
            && let Some(workload) = self.recorded_workload(&path.host)
        {
            path.workload_id = Some(workload.id);
            path.reached.insert(workload.into());
            path.found(
                StepKind::Workload,
                workload,
                Words::label(self, workload),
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

    /// Whether requests only get to a workload at a port that is recorded. A platform finds its apps itself.
    pub fn needs_port(&self, workload: &Workload) -> bool {
        let is_on_platform = self
            .hosts_of(workload)
            .iter()
            .any(|host| host.category == ComputeCategory::ManagedPlatform);

        workload.socket.is_none() && workload.runtime_kind != "static" && !workload.is_at_edge() && !is_on_platform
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

    /// What requests pass at the rules that none of the paths leads to: those for a name whose DNS isn't
    /// here or leads out of the inventory, and those that take every request.
    pub fn nameless_ways(&self, paths: &[Path]) -> BTreeSet<BTreeSet<EntityKey>> {
        let named: BTreeSet<_> = paths.iter().flat_map(|path| self.names_found_by(path)).collect();
        let mut ways = BTreeSet::new();

        for listener in self.listeners.iter().filter(|it| it.lifecycle == Lifecycle::Active) {
            for host in self.hosts_behind(listener).difference(&named) {
                let mut way = self.reached_from(listener.into(), host);
                way.extend(listener.ip_id.map(|id| EntityType::Ip.key(id)));
                ways.insert(way);
            }
        }

        ways
    }

    /// The names in the rules at a listener, and in those of the hops behind it.
    fn hosts_behind(&self, listener: &HopListener) -> BTreeSet<String> {
        let mut hosts = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut waiting = vec![EntityKey::from(listener)];

        while let Some(key) = waiting.pop() {
            if key.entity_type == EntityType::HopListener && seen.insert(key) {
                for rule in self.active_rules_at(key) {
                    hosts.insert(host_in(rule));
                    waiting.extend(self.targets_of(rule));
                }
            }
        }

        hosts
    }

    /// The names that the requests of a path find a rule for, which can be a wildcard that covers them.
    fn names_found_by<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = String> + 'a {
        path.reached
            .iter()
            .filter(|key| key.entity_type == EntityType::HopListener)
            .flat_map(|listener| self.active_rules_at(*listener))
            .filter_map(|rule| {
                let is_covered = covers_host(rule.match_host.as_deref()?, &path.host);

                if is_covered {
                    Some(path.host.to_lowercase())
                } else {
                    self.is_for(rule, &path.host).then(|| host_in(rule))
                }
            })
    }

    /// Whether a rule names a host, or one below it when it's a wildcard.
    pub(super) fn is_for(&self, rule: &HopRule, host: &str) -> bool {
        rule.match_host
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(host) || self.comes_in_at(name, host))
    }

    pub(super) fn reached_from(&self, start: EntityKey, host: &str) -> BTreeSet<EntityKey> {
        self.reached_without(start, host, &HashSet::new())
    }

    /// What requests for a host get to from somewhere, when the parts in `without` are gone.
    pub(super) fn reached_without(
        &self,
        start: EntityKey,
        host: &str,
        without: &HashSet<EntityKey>,
    ) -> BTreeSet<EntityKey> {
        let mut reached = BTreeSet::new();
        let mut waiting = vec![start];

        while let Some(key) = waiting.pop() {
            if !without.contains(&key) && reached.insert(key) {
                waiting.extend(self.next_after(key, host));
            }
        }

        reached
    }

    fn next_after(&self, key: EntityKey, host: &str) -> Vec<EntityKey> {
        match key.entity_type {
            EntityType::Subdomain => self.address_records(key.id).map(EntityKey::from).collect(),
            EntityType::DnsRecord => {
                let Some(record) = self.find::<DnsRecord>(key.id) else {
                    return Vec::new();
                };
                let edge = self.edge_of(record, host);
                let mut hops: Vec<&Hop> = edge.into_iter().collect();
                let mut next = Vec::new();

                if edge.is_none_or(|edge| self.answer_at(edge, host).is_none()) {
                    let alias = Some(record)
                        .filter(|record| record.record_type == "CNAME")
                        .and_then(|record| self.subdomain_named(record.target.trim_end_matches('.')));
                    let addresses = self.edges_from(key).filter(|edge| edge.via == "target");

                    next.extend(addresses.map(|edge| edge.to).chain(alias.map(EntityKey::from)));

                    if let Some(EdgeTarget::Tunnel(id)) = EdgeTarget::of(&record.target) {
                        hops.extend(self.tunnel(id));
                    }
                }

                for hop in hops {
                    next.push(hop.into());
                    next.extend(self.active_listeners_of(hop.into()).into_iter().map(EntityKey::from));
                }

                next
            }
            EntityType::Ip => self.entrances_at(key, host).into_iter().map(EntityKey::from).collect(),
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
    /// names the host most closely, or several that share the requests. A wildcard also has those of the
    /// names below it.
    fn rules_for(&self, listener: EntityKey, host: &str) -> Vec<&HopRule> {
        let below = self.active_rules_at(listener).filter(|rule| self.is_below(rule, host));
        let ranked: Vec<_> = self
            .active_rules_at(listener)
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
            .chain(below)
            .collect()
    }

    pub(super) fn active_rules_at(&self, listener: EntityKey) -> impl Iterator<Item = &HopRule> {
        self.edges_to(listener)
            .filter_map(|edge| {
                self.find::<HopRule>(edge.from.id)
                    .filter(|rule| edge.from == (*rule).into())
            })
            .filter(|rule| rule.lifecycle == Lifecycle::Active)
    }

    fn targets_of(&self, rule: &HopRule) -> Vec<EntityKey> {
        let workload = rule.target_workload_id.map(|id| EntityType::Workload.key(id));
        let hop = rule.target_hop_id.map(|id| EntityType::Hop.key(id));
        let mut listeners: Vec<_> = hop.into_iter().flat_map(|hop| self.active_listeners_of(hop)).collect();

        if listeners.iter().any(|listener| listener.port == rule.target_port) {
            listeners.retain(|listener| listener.port == rule.target_port);
        }

        let listeners = listeners.into_iter().map(EntityKey::from);
        // A router or load balancer that only knows where it passes requests to still reaches that server...
        let server = self
            .server_passed_to(rule)
            .filter(|_| workload.is_none() && hop.is_none());

        workload
            .into_iter()
            .chain(hop)
            .chain(listeners)
            .chain(server.map(EntityKey::from))
            .collect()
    }

    fn server_passed_to(&self, rule: &HopRule) -> Option<&ComputeNode> {
        let listener = self.find::<HopListener>(rule.listener_id)?;
        let hop = self
            .find::<Hop>(listener.hop_id)
            .filter(|hop| hop.category == HopCategory::Forwarding)?;

        match Destination::of(rule.service()?) {
            Destination::Web { host, .. } | Destination::Other { host, .. } => self.server_near(&host, hop),
            Destination::Socket(_) | Destination::Itself => None,
        }
    }

    /// The active listeners at an IP or of a hop.
    pub(super) fn active_listeners_of(&self, key: EntityKey) -> Vec<&HopListener> {
        self.edges_to(key)
            .filter(|edge| edge.from.entity_type == EntityType::HopListener)
            .filter_map(|edge| self.find::<HopListener>(edge.from.id))
            .filter(|listener| listener.lifecycle == Lifecycle::Active)
            .collect()
    }

    /// The listeners that the requests for a host come in at, from the likeliest one on.
    fn entrances_at(&self, ip: EntityKey, host: &str) -> Vec<&HopListener> {
        let listeners = self.active_listeners_of(ip);
        // Servers behind a router share its address, but it decides itself which one gets the requests...
        let routed: Vec<_> = listeners
            .iter()
            .copied()
            .filter(|listener| {
                matches!(listener.port, None | Some(80 | 443))
                    && !listener.protocol.eq_ignore_ascii_case("udp")
                    && self.is_passed_on(listener, host)
            })
            .collect();

        entry_points(if routed.is_empty() { listeners } else { routed })
    }

    /// Whether a router is known to pass the requests that come in here on to something.
    fn is_passed_on(&self, listener: &HopListener, host: &str) -> bool {
        let is_router = self
            .find::<Hop>(listener.hop_id)
            .is_some_and(|hop| hop.category == HopCategory::Forwarding);

        is_router
            && self.matching_rule(&[listener], host).is_some_and(|rule| {
                rule.target_hop_id.is_some() || rule.target_workload_id.is_some() || rule.service().is_some()
            })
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

    fn follow_dns<'a>(&'a self, subdomain: &'a Subdomain, path: &mut Path) -> Lead<'a> {
        let mut subdomain = subdomain;
        let mut seen = HashSet::from([subdomain.id]);
        // Whoever takes the requests for the first name also does for the ones that it's an alias of...
        let mut edge = None;

        for _ in 0..MAX_CNAMES {
            let Some(record) = self.address_records(subdomain.id).next() else {
                let note = if path.steps.is_empty() {
                    StepNote::DnsUnknown
                } else {
                    StepNote::CnameOutsideInventory
                };
                self.pass(edge, path);
                path.stuck(
                    StepKind::Dns,
                    StepStatus::Unknown,
                    note,
                    Words::of(subdomain, &subdomain.hostname),
                );

                return Lead::End;
            };

            path.found(
                StepKind::Dns,
                record,
                Words::of(record, &record.target),
                Some(Words::of(record, &record.record_type)),
            );
            edge = edge.or_else(|| self.edge_of(record, &path.host));

            if let Some(workload) = edge.and_then(|edge| self.answer_at(edge, &path.host)) {
                self.pass(edge, path);
                path.workload_id = Some(workload.id);
                path.found(
                    StepKind::Workload,
                    workload,
                    Words::label(self, workload),
                    Some(Words::of(
                        workload,
                        self.name_of_kind("runtime", &workload.runtime_kind),
                    )),
                );

                return Lead::End;
            }

            let target = record.target.trim_end_matches('.');

            if record.record_type != "CNAME" {
                self.pass(edge, path);

                let Some(edge) = edge.filter(|_| target == NO_SERVER) else {
                    return Lead::Address(record);
                };
                path.stuck(
                    StepKind::Hop,
                    StepStatus::Unknown,
                    StepNote::NoMatchingRule,
                    Words::label(self, edge),
                );

                return Lead::End;
            }

            if let Some(EdgeTarget::Tunnel(id)) = EdgeTarget::of(target) {
                self.pass(edge, path);

                let Some(tunnel) = self.tunnel(id) else {
                    path.stuck(
                        StepKind::Hop,
                        StepStatus::Unknown,
                        StepNote::TunnelUnknown,
                        Words::of(record, id),
                    );
                    return Lead::End;
                };

                return Lead::Tunnel(tunnel);
            }

            let Some(next) = self.subdomain_named(target) else {
                self.pass(edge, path);

                match edge.filter(|_| EdgeTarget::of(target) == Some(EdgeTarget::Bucket)) {
                    Some(edge) => {
                        let provider = edge.attributes["provider_id"].as_u64().and_then(|id| self.find(id));
                        let provider: Option<&Provider> = provider;
                        let entity = provider.map_or(edge.into(), EntityKey::from);
                        // That it's a bucket at R2 is what the record's target says...
                        let bucket = Words::of(record, "R2");
                        path.found(StepKind::Hosting, entity, Words::label(self, entity), Some(bucket));
                    }
                    None => path.stuck(
                        StepKind::Dns,
                        StepStatus::Unknown,
                        StepNote::CnameOutsideInventory,
                        Words::of(record, target),
                    ),
                }

                return Lead::End;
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
            Words::of(subdomain, &subdomain.hostname),
        );

        Lead::End
    }

    /// Goes through the edge of a provider, if there is one on the way.
    fn pass(&self, edge: Option<&Hop>, path: &mut Path) {
        if let Some(edge) = edge {
            path.found(StepKind::Hop, edge, Words::label(self, edge), None);
        }
    }

    pub fn subdomain_named(&self, hostname: &str) -> Option<&Subdomain> {
        self.subdomains
            .iter()
            .find(|subdomain| subdomain.hostname.eq_ignore_ascii_case(hostname))
    }

    fn follow_address(&self, record: &DnsRecord, address: &str, path: &mut Path) {
        let subdomain = EntityType::Subdomain.key(path.subdomain_id);
        let Some(ip) = self.ip_at(address, subdomain) else {
            let note = if self.ips_at(address).next().is_some() {
                StepNote::IpUnclear
            } else {
                StepNote::IpNotInInventory
            };

            return path.stuck(StepKind::Ip, StepStatus::Problem, note, Words::of(record, address));
        };

        let network = ip.network_id.map(|id| Words::label(self, EntityType::Network.key(id)));
        path.found(StepKind::Ip, ip, Words::of(ip, &ip.address), network);

        let mut listeners = self.entrances_at(ip.into(), &path.host);

        // Several hops can share a public address behind one router. Then it's the one that knows the host...
        let knowing = self
            .first_rule(&listeners, &path.host)
            .and_then(|rule| listeners.iter().find(|listener| listener.id == rule.listener_id));

        let Some(hop_id) = knowing.or(listeners.first()).map(|listener| listener.hop_id) else {
            if let Some(server) = self.server_near(address, ip) {
                let server_has_hop = self.hops.iter().any(|hop| {
                    hop.lifecycle == Lifecycle::Active
                        && self.servers_of(hop).first().is_some_and(|host| host.id == server.id)
                });

                if !server_has_hop {
                    return self.end_at(server, path);
                }
            } else if let Some(provider) = self.hosting_of(&path.host) {
                return path.found(StepKind::Hosting, provider, Words::label(self, provider), None);
            }

            return path.stuck(
                StepKind::Hop,
                StepStatus::Unknown,
                StepNote::NoListener,
                Words::of(record, address),
            );
        };

        listeners.retain(|listener| listener.hop_id == hop_id);
        self.follow_hops(hop_id, listeners, path);
    }

    fn follow_hops(&self, hop_id: u64, listeners: Vec<&HopListener>, path: &mut Path) {
        let mut seen = HashSet::new();
        let mut next = Some((hop_id, listeners));

        while let Some((hop_id, listeners)) = next.take() {
            let label = Words::label(self, EntityType::Hop.key(hop_id));

            if !seen.insert(hop_id) {
                return path.stuck(StepKind::Hop, StepStatus::Problem, StepNote::HopLoop, label);
            }

            let rule = self.first_rule(&listeners, &path.host);
            let listener = match rule {
                Some(rule) => self.find::<HopListener>(rule.listener_id),
                None => listeners.first().copied(),
            };
            let port = listener.and_then(|listener| Some(Words::of(listener, format!(":{}", listener.port?))));
            let service = rule.and_then(|rule| Some(Words::of(rule, rule.service()?)));

            path.found(
                StepKind::Hop,
                EntityType::Hop.key(hop_id),
                label.clone(),
                port.or(service),
            );
            path.listeners.extend(listener.map(|listener| listener.id));

            let hop = self.find::<Hop>(hop_id);
            let tunnel = hop.filter(|hop| hop.is_tunnel());
            let is_router = hop.is_some_and(|hop| hop.category == HopCategory::Forwarding);

            let Some(rule) = rule else {
                let has_rules = self
                    .rules
                    .iter()
                    .any(|rule| listeners.iter().any(|listener| listener.id == rule.listener_id));
                let note = if tunnel.is_some() && !has_rules {
                    StepNote::TunnelRulesUnknown
                } else {
                    StepNote::NoMatchingRule
                };

                return path.stuck(StepKind::Hop, StepStatus::Unknown, note, label);
            };

            if let Some(workload) = rule.target_workload_id.and_then(|id| self.find::<Workload>(id)) {
                path.workload_id = Some(workload.id);

                return path.found(
                    StepKind::Workload,
                    workload,
                    Words::label(self, workload),
                    workload_detail(workload),
                );
            }

            let Some(target) = rule.target_hop_id.and_then(|id| self.find::<Hop>(id)) else {
                if let (Some(tunnel), Some(service)) = (tunnel, rule.service()) {
                    return self.follow_service(tunnel, rule, service, path);
                }
                if let Some(service) = rule.service().filter(|_| is_router) {
                    return self.follow_forward(rule, service, path);
                }

                return path.stuck(StepKind::Hop, StepStatus::Unknown, StepNote::RuleWithoutTarget, label);
            };

            let mut listeners = self.active_listeners_of(target.into());
            listeners.sort_by_key(|listener| likeliness(listener.port));

            if listeners.iter().any(|listener| listener.port == rule.target_port) {
                listeners.retain(|listener| listener.port == rule.target_port);
            }

            next = Some((target.id, listeners));
        }
    }

    /// Ends at the server when a tunnel leads to something that isn't a website, such as SSH.
    fn follow_service(&self, tunnel: &Hop, rule: &HopRule, service: &str, path: &mut Path) {
        let server = self.hosts_of(tunnel).first().copied();

        match (Destination::of(service), server) {
            (_, None) => path.stuck(
                StepKind::Server,
                StepStatus::Unknown,
                StepNote::TunnelHostUnknown,
                Words::of(rule, service),
            ),
            (Destination::Web { .. }, Some(_)) => path.stuck(
                StepKind::Workload,
                StepStatus::Unknown,
                StepNote::RuleWithoutTarget,
                Words::of(rule, service),
            ),
            (_, Some(server)) => self.reach(server, path),
        }
    }

    /// Ends at the server that a router passes requests on to when it isn't known what listens there.
    fn follow_forward(&self, rule: &HopRule, service: &str, path: &mut Path) {
        let server = match Destination::of(service) {
            Destination::Web { host, .. } | Destination::Other { host, .. } => {
                self.server_near(&host, EntityType::Subdomain.key(path.subdomain_id))
            }
            _ => None,
        };

        match server {
            Some(server) => self.end_at(server, path),
            None => {
                let (_, address) = service.split_once("://").unwrap_or(("", service));
                path.stuck(
                    StepKind::Server,
                    StepStatus::Unknown,
                    StepNote::ForwardTargetUnknown,
                    Words::of(rule, address),
                );
            }
        }
    }

    /// Ends at a server itself, unless an app was recorded for the host. That one leads to its own servers.
    fn end_at(&self, server: &ComputeNode, path: &mut Path) {
        if self.recorded_workload(&path.host).is_some() {
            return;
        }

        for server in std::iter::once(server).chain(self.servers_of(server)) {
            self.reach(server, path);
        }
    }

    fn reach(&self, server: &ComputeNode, path: &mut Path) {
        let place = server.site.as_ref().or(server.location.as_ref());
        path.servers.push(server.id);
        path.found(
            StepKind::Server,
            server,
            Words::label(self, server),
            place.map(|place| Words::of(server, place)),
        );
    }

    /// Who hosts the website of a domain, which is what the domain itself and `www` in front of it open.
    fn hosting_of(&self, host: &str) -> Option<&Provider> {
        let name = host.strip_prefix("www.").unwrap_or(host);
        let domain = self.domains.iter().find(|domain| domain.name == name)?;

        self.related(domain, RelationType::HostedAt)
            .find_map(|key| self.find(key.id))
    }

    /// The most specific active rule for a host: its own name, then a wildcard, then any host. Between
    /// rules that are equally specific, the listener that comes first decides.
    pub(super) fn matching_rule(&self, listeners: &[&HopListener], host: &str) -> Option<&HopRule> {
        self.rules
            .iter()
            .filter(|rule| rule.lifecycle == Lifecycle::Active)
            .filter_map(|rule| {
                let place = listeners.iter().position(|listener| listener.id == rule.listener_id)?;

                Some((
                    (specificity(rule, host)?, rule.match_path.is_some(), place, rule.id),
                    rule,
                ))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, rule)| rule)
    }

    /// The rule that the steps of a path follow. A wildcard without a rule of its own goes where the first
    /// name below it does.
    fn first_rule(&self, listeners: &[&HopListener], host: &str) -> Option<&HopRule> {
        self.matching_rule(listeners, host).or_else(|| {
            self.rules
                .iter()
                .filter(|rule| rule.lifecycle == Lifecycle::Active && self.is_below(rule, host))
                .filter_map(|rule| {
                    let place = listeners.iter().position(|listener| listener.id == rule.listener_id)?;

                    Some(((place, rule.id), rule))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, rule)| rule)
        })
    }

    fn is_below(&self, rule: &HopRule, wildcard: &str) -> bool {
        rule.match_host
            .as_deref()
            .is_some_and(|host| self.comes_in_at(host, wildcard))
    }

    /// Whether requests for a host follow the DNS of a wildcard, because it has none of its own.
    fn comes_in_at(&self, host: &str, wildcard: &str) -> bool {
        let Some(parent) = wildcard.strip_prefix('*') else {
            return false;
        };

        !host.eq_ignore_ascii_case(wildcard)
            && host.to_lowercase().ends_with(&parent.to_lowercase())
            && self
                .subdomain_named(host)
                .is_none_or(|subdomain| self.address_records(subdomain.id).next().is_none())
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
                Words::label(self, workload),
            );
        }

        for server in servers {
            self.reach(server, path);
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

/// The name in a rule, which is empty when it takes every request.
fn host_in(rule: &HopRule) -> String {
    rule.match_host.as_deref().unwrap_or_default().to_lowercase()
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
    listeners.sort_by_key(|listener| likeliness(listener.port));

    listeners
}

/// Ranks the ports that visitors of a website end up at. That is the one for HTTPS when a hop also
/// listens on port 80, and one without a number can be any port.
fn likeliness(port: Option<u16>) -> u8 {
    match port {
        Some(443) => 0,
        None => 1,
        Some(_) => 2,
    }
}

fn workload_detail(workload: &Workload) -> Option<Words> {
    let detail = workload
        .listen_port
        .map(|port| format!(":{port}"))
        .or_else(|| workload.socket.clone());

    detail.map(|detail| Words::of(workload, detail))
}
