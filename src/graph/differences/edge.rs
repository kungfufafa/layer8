//! Compares what an account runs at the provider itself: the edge that visitors come in at, tunnels,
//! programs, and the data of those.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::{Comparing, Fix, RuleTarget, same_optional_host, store_name};
use crate::graph::Said;
use crate::graph::edge::NO_SERVER;
use crate::models::{
    App, ComputeNode, DataResource, DataStore, Deployment, EntityKey, EntityType, Environment, Hop, HopCategory,
    HopListener, HopRule, Lifecycle, RelationType, Workload,
};
use crate::sources::{
    Destination, EdgePart, ObservedDomain, ObservedEdge, ObservedIngress, ObservedProgram, ObservedRecord,
    ObservedTunnel, ObservedWorkload, ProgramKind, TunnelStatus, is_local_host,
};

/// What script names end with for an environment, besides its own name.
const SHORT_ENVIRONMENTS: [(&str, &str); 4] = [
    ("dev", "development"),
    ("prod", "production"),
    ("stage", "staging"),
    ("stg", "staging"),
];

type Programs = HashMap<(ProgramKind, String), u64>;

/// What a tunnel sends requests to, as far as the inventory knows.
enum Behind<'a> {
    Hop(&'a Hop),
    Workload(&'a Workload),
    /// An app that isn't recorded yet, on this server.
    NewApp(u64, ObservedWorkload),
    Unknown,
}

impl<'a> Comparing<'a> {
    pub(super) fn compare_edge(&mut self, edge: &ObservedEdge, domains: &[ObservedDomain]) {
        let platform = self.compare_platform(edge);
        let mut programs = Programs::new();

        if let Some(platform) = platform {
            self.compare_edge_stores(edge, platform);
            programs = self.compare_programs(edge, platform);
        }

        let is_proxied = domains
            .iter()
            .flat_map(|domain| domain.records.iter().flatten())
            .any(|record| record.proxied == Some(true));

        if is_proxied || !edge.routes.is_empty() {
            self.compare_routes(edge, platform, &programs);
        }

        self.compare_tunnels(edge);
    }

    /// Whether no request for a record gets to its address, because a program answers all of them.
    pub(super) fn is_answered_at_edge(&self, record: &ObservedRecord) -> bool {
        let edge = self.account.observation.edge.as_ref();

        record.target == NO_SERVER
            || record.proxied == Some(true) && edge.is_some_and(|edge| edge.answers(&record.hostname))
    }

    fn compare_platform(&mut self, edge: &ObservedEdge) -> Option<&'a ComputeNode> {
        let platform = self.provider.and_then(|provider| self.graph.platform_of(provider));

        if let Some(platform) = platform {
            self.recognized.insert(platform.into());
        } else if !edge.programs.is_empty() || !edge.stores.is_empty() {
            let name = self.platform_name();
            self.missing(
                EntityType::ComputeNode,
                &name,
                Said::read(Value::Null),
                Fix::AddPlatform(name.clone()),
            );
        }

        platform
    }

    /// Several accounts are told apart by what they are called here.
    fn platform_name(&self) -> String {
        let name = self.provider.map_or(&self.account.name, |provider| &provider.name);
        let source = self.account.source.name();

        if name.to_lowercase().contains(&source.to_lowercase()) {
            name.clone()
        } else {
            format!("{source} ({name})")
        }
    }

    fn compare_edge_stores(&mut self, edge: &ObservedEdge, platform: &'a ComputeNode) {
        for observed in &edge.stores {
            let Some(store) = self.edge_store(platform, &observed.kind) else {
                let name = store_name(&platform.name, &observed.kind, None);
                self.missing_in(
                    Some(platform.into()),
                    EntityType::DataStore,
                    &name,
                    Said::fixed(self.graph.name_of_kind("data_store", &observed.kind)),
                    Fix::AddDataStore {
                        server_id: platform.id,
                        name: name.clone(),
                        kind: observed.kind.clone(),
                        container: None,
                    },
                );
                continue;
            };
            self.recognized.insert(store.into());

            for resource in &observed.resources {
                match self.graph.resource_in(store, &resource.name) {
                    Some(resource) => {
                        self.recognized.insert(resource.into());
                    }
                    None => self.missing_in(
                        Some(store.into()),
                        EntityType::DataResource,
                        &format!("{} / {}", store.name, resource.name),
                        Said::fixed(self.graph.name_of_kind("data_resource", &resource.kind)),
                        Fix::AddDataResource {
                            store_id: store.id,
                            name: resource.name.clone(),
                            kind: resource.kind.clone(),
                        },
                    ),
                }
            }
        }

        let uses_are_known = edge.has_read(EdgePart::Workers) && edge.has_read(EdgePart::Pages);

        for (kind, is_known) in [
            ("r2", edge.has_read(EdgePart::Buckets)),
            ("d1", edge.has_read(EdgePart::Databases)),
            ("workers_kv", edge.has_read(EdgePart::Namespaces) && uses_are_known),
            ("queues", uses_are_known),
        ] {
            let Some(store) = self.edge_store(platform, kind).filter(|_| is_known) else {
                continue;
            };
            let observed = edge.stores.iter().filter(|observed| observed.kind == kind);
            let names: HashSet<String> = observed
                .flat_map(|observed| &observed.resources)
                .map(|resource| resource.name.to_lowercase())
                .collect();

            for resource in &self.graph.data_resources {
                if resource.store_id == store.id
                    && is_in_use(resource.lifecycle)
                    && resource.attributes["discovered"] == true
                    && !names.contains(&resource.name.to_lowercase())
                {
                    self.gone(resource, Said::of(resource, json!(resource.name)), Fix::Decommission);
                }
            }
        }
    }

    fn edge_store(&self, platform: &ComputeNode, kind: &str) -> Option<&'a DataStore> {
        self.graph.data_stores.iter().find(|store| {
            store.kind == kind
                && store.lifecycle != Lifecycle::Decommissioned
                && self
                    .graph
                    .related(*store, RelationType::RunsOn)
                    .any(|host| host == platform.into())
        })
    }

    fn compare_programs(&mut self, edge: &ObservedEdge, platform: &'a ComputeNode) -> Programs {
        let mut found = Programs::new();
        let mut deployments: HashMap<&str, &Deployment> = HashMap::new();

        for program in &edge.programs {
            let (app, environment) = self.app_of_program(program, &edge.programs);

            let Some(workload) = self.find_program(program, app, environment) else {
                self.missing_in(
                    Some(platform.into()),
                    EntityType::Workload,
                    &program.name,
                    Said::fixed(self.graph.name_of_kind("runtime", program.kind.runtime())),
                    Fix::AddProgram {
                        platform_id: platform.id,
                        app: app.to_owned(),
                        environment_id: environment.map(|environment| environment.id),
                        program: Box::new(program.clone()),
                    },
                );
                continue;
            };

            self.recognized.insert(workload.into());
            found.insert((program.kind, program.name.clone()), workload.id);

            let runs_here = self
                .graph
                .related(workload, RelationType::RunsOn)
                .any(|host| host == platform.into());
            if !runs_here {
                self.compare_host(workload.into(), platform.into());
            }

            if let Some(deployment) = self.graph.find::<Deployment>(workload.deployment_id) {
                self.recognized.insert(deployment.into());
                self.compare_used_data(program, deployment, platform);

                if program.kind == ProgramKind::Worker {
                    deployments.insert(&program.name, deployment);
                }
            }
        }

        for program in &edge.programs {
            let caller = found.get(&(program.kind, program.name.clone()));
            let caller = caller
                .and_then(|id| self.graph.find::<Workload>(*id))
                .and_then(|workload| self.graph.find::<Deployment>(workload.deployment_id));
            let Some(caller) = caller else { continue };

            for called in program.calls.iter().filter_map(|name| deployments.get(name.as_str())) {
                let called = EntityKey::from(*called);

                if called != caller.into() {
                    self.compare_relation(caller, RelationType::DependsOn, called, Fix::DependOn(called));
                }
            }
        }

        for workload in &self.graph.workloads {
            let part = match workload.runtime_kind.as_str() {
                "cloudflare_worker" => EdgePart::Workers,
                "cloudflare_pages" => EdgePart::Pages,
                _ => continue,
            };
            let is_here = self
                .graph
                .related(workload, RelationType::RunsOn)
                .any(|host| host == platform.into());

            if let Some(name) = workload.attributes["program"].as_str()
                && is_here
                && is_in_use(workload.lifecycle)
                && edge.has_read(part)
                && !found.values().any(|id| *id == workload.id)
            {
                self.gone(workload, Said::of(workload, name), Fix::Decommission);
            }
        }

        found
    }

    /// Which app a program is, when each environment has a copy of its own such as `api-staging`.
    fn app_of_program<'b>(
        &self,
        program: &'b ObservedProgram,
        all: &[ObservedProgram],
    ) -> (&'b str, Option<&'a Environment>) {
        let Some((app, suffix)) = program.name.rsplit_once('-') else {
            return (&program.name, None);
        };
        let suffix = suffix.to_lowercase();
        let environment = SHORT_ENVIRONMENTS
            .iter()
            .find(|(short, _)| *short == suffix)
            .map_or(suffix.as_str(), |(_, name)| name);
        let environment = self
            .graph
            .environments
            .iter()
            .find(|known| known.slug == environment && known.lifecycle != Lifecycle::Decommissioned);

        if environment.is_some() && all.iter().any(|other| other.kind == program.kind && other.name == app) {
            (app, environment)
        } else {
            (&program.name, environment)
        }
    }

    fn find_program(
        &self,
        program: &ObservedProgram,
        app: &str,
        environment: Option<&Environment>,
    ) -> Option<&'a Workload> {
        let mut workloads = self.graph.workloads.iter().filter(|workload| {
            workload.runtime_kind == program.kind.runtime() && workload.lifecycle != Lifecycle::Decommissioned
        });

        workloads
            .clone()
            .find(|workload| workload.attributes["program"] == program.name)
            .or_else(|| {
                workloads.find(|workload| {
                    let deployment = self.graph.find::<Deployment>(workload.deployment_id);

                    workload.attributes["program"].is_null()
                        && deployment.is_some_and(|deployment| {
                            let is_app = self
                                .graph
                                .find::<App>(deployment.app_id)
                                .is_some_and(|known| known.service_name.eq_ignore_ascii_case(app));

                            is_app && environment.is_none_or(|known| known.id == deployment.environment_id)
                        })
                })
            })
    }

    fn compare_used_data(&mut self, program: &ObservedProgram, deployment: &Deployment, platform: &ComputeNode) {
        for used in &program.data {
            let resource = self
                .edge_store(platform, &used.store)
                .and_then(|store| self.graph.resource_in(store, &used.name));

            if let Some(resource) = resource {
                let key = EntityKey::from(resource);
                let is_used = self
                    .graph
                    .workloads_of(deployment)
                    .any(|workload| self.graph.data_of(workload).contains(&key));

                if !is_used {
                    self.compare_relation(deployment, RelationType::BindsTo, key, Fix::BindData(key));
                }
            }
        }
    }

    fn compare_relation(&mut self, entity: &Deployment, rel_type: RelationType, to: EntityKey, fix: Fix) {
        if !self.graph.related(entity, rel_type).any(|related| related == to) {
            let observed = Said::label(self.graph, to);
            self.field(entity, rel_type.name(), Said::nothing(), observed, fix);
        }
    }

    /// Compares which requests a program answers, before they get to a server.
    fn compare_routes(&mut self, edge: &ObservedEdge, platform: Option<&'a ComputeNode>, programs: &Programs) {
        let Some(hop) = self.provider.and_then(|provider| self.graph.edge_at(provider)) else {
            let name = format!("Proxy {}", self.platform_name());
            return self.missing(
                EntityType::Hop,
                &name,
                Said::fixed(self.graph.name_of_kind("hop", "cdn")),
                Fix::AddEdge(name.clone()),
            );
        };
        self.recognized.insert(hop.into());

        if let Some(platform) = platform
            && self.graph.related(hop, RelationType::RunsOn).next().is_none()
        {
            self.compare_host(hop.into(), platform.into());
        }

        let Some(listener) = self.entrance_of(hop, Some(443)) else {
            return;
        };
        let mut matched = HashSet::new();

        for route in &edge.routes {
            // A program that isn't recorded yet gets its rule as soon as it is...
            let workload_id = match &route.program {
                Some(program) => match programs.get(program) {
                    Some(id) => Some(*id),
                    None => {
                        matched.extend(
                            self.rule_for(listener, Some(&route.host), route.path.as_deref())
                                .map(|r| r.id),
                        );
                        continue;
                    }
                },
                None => None,
            };
            let target = RuleTarget {
                workload_id,
                ..RuleTarget::default()
            };
            let answers = Said::name(self.graph, workload_id.map(|id| EntityType::Workload.key(id)));

            match self.rule_for(listener, Some(&route.host), route.path.as_deref()) {
                Some(rule) => {
                    matched.insert(rule.id);
                    let recorded = rule.target_workload_id.map(|id| EntityType::Workload.key(id));
                    self.field(
                        rule,
                        "target_workload_id",
                        Said::name(self.graph, recorded),
                        answers,
                        Fix::SetRuleTarget(target),
                    );
                }
                None => {
                    let parent = workload_id.map_or(listener.into(), |id| EntityType::Workload.key(id));
                    self.missing_in(
                        Some(parent),
                        EntityType::HopRule,
                        &format!("{}{}", route.host, route.path.as_deref().unwrap_or_default()),
                        answers,
                        Fix::AddHopRule {
                            listener_id: listener.id,
                            match_host: Some(route.host.clone()),
                            match_path: route.path.clone(),
                            target,
                        },
                    );
                }
            }
        }

        if [EdgePart::Routes, EdgePart::Workers, EdgePart::Pages]
            .iter()
            .all(|part| edge.has_read(*part))
        {
            self.find_gone_rules(listener, &matched);
        }
    }

    /// The place at a hop that its rules belong to.
    fn entrance_of(&mut self, hop: &Hop, port: Option<u16>) -> Option<&'a HopListener> {
        let listener = self
            .graph
            .listeners
            .iter()
            .find(|listener| listener.hop_id == hop.id && listener.lifecycle == Lifecycle::Active);

        if listener.is_none() {
            self.missing_in(
                Some(hop.into()),
                EntityType::HopListener,
                &hop.name,
                Said::fixed(json!(port)),
                Fix::AddHopListener {
                    hop_id: hop.id,
                    ip_id: None,
                    port,
                    protocol: "tcp".to_owned(),
                    notes: String::new(),
                },
            );
        }

        listener
    }

    pub(super) fn rule_for(
        &self,
        listener: &HopListener,
        host: Option<&str>,
        path: Option<&str>,
    ) -> Option<&'a HopRule> {
        self.graph.rules.iter().find(|rule| {
            rule.listener_id == listener.id
                && rule.lifecycle == Lifecycle::Active
                && same_optional_host(rule.match_host.as_deref(), host)
                && rule.match_path.as_deref() == path
        })
    }

    pub(super) fn find_gone_rules(&mut self, listener: &HopListener, matched: &HashSet<u64>) {
        for rule in &self.graph.rules {
            if rule.listener_id == listener.id
                && is_in_use(rule.lifecycle)
                && rule.attributes["discovered"] == true
                && !matched.contains(&rule.id)
            {
                self.gone(rule, Said::of(rule, json!(rule.service())), Fix::Decommission);
            }
        }
    }

    fn compare_tunnels(&mut self, edge: &ObservedEdge) {
        for tunnel in &edge.tunnels {
            if let Some(hop) = self.find_tunnel(tunnel) {
                self.compare_tunnel(tunnel, hop);
            } else if self.is_used(tunnel) {
                self.missing(
                    EntityType::Hop,
                    &tunnel.name,
                    Said::fixed(self.graph.name_of_kind("hop", "tunnel")),
                    Fix::AddTunnel {
                        id: tunnel.id.clone(),
                        name: tunnel.name.clone(),
                    },
                );
            }
        }

        let Some(provider) = self.provider.filter(|_| edge.has_read(EdgePart::Tunnels)) else {
            return;
        };

        for hop in &self.graph.hops {
            if let Some(id) = hop.tunnel_id()
                && hop.attributes["provider_id"] == provider.id
                && is_in_use(hop.lifecycle)
                && !edge.tunnels.iter().any(|tunnel| tunnel.id == id)
            {
                self.gone(hop, Said::of(hop, id), Fix::Decommission);
            }
        }
    }

    /// Whether a tunnel was ever put to use, rather than only made.
    fn is_used(&self, tunnel: &ObservedTunnel) -> bool {
        tunnel.status != TunnelStatus::Inactive || tunnel.ingress.iter().flatten().any(|rule| rule.hostname.is_some())
    }

    fn find_tunnel(&self, tunnel: &ObservedTunnel) -> Option<&'a Hop> {
        self.graph.tunnel(&tunnel.id).or_else(|| {
            self.graph.hops.iter().find(|hop| {
                hop.is_tunnel()
                    && hop.tunnel_id().is_none()
                    && hop.lifecycle != Lifecycle::Decommissioned
                    && hop.name.eq_ignore_ascii_case(&tunnel.name)
            })
        })
    }

    fn compare_tunnel(&mut self, tunnel: &ObservedTunnel, hop: &'a Hop) {
        let id = Fix::SetTunnel(tunnel.id.clone());
        let recorded = Said::of(hop, json!(hop.tunnel_id()));
        self.field(hop, "tunnel_id", recorded, Said::read(tunnel.id.as_str()), id);
        self.compare_tunnel_servers(tunnel, hop);

        let servers = self.graph.hosts_of(hop);
        let on_server = self.graph.connections.iter().find_map(|connection| {
            let mut daemons = connection.discovery.tunnels.iter();

            daemons
                .find(|daemon| is_same_tunnel(tunnel, &daemon.tunnel))?
                .ingress
                .as_ref()
        });

        let (Some(rules), Some(listener)) = (tunnel.ingress.as_ref().or(on_server), self.entrance_of(hop, None)) else {
            return;
        };
        let mut matched = HashSet::new();

        for observed in rules {
            let destination = Destination::of(&observed.service);

            if destination != Destination::Itself {
                let path = observed.path.as_deref().map(plain_path);
                let rule = self.rule_for(listener, observed.hostname.as_deref(), path.as_deref());
                matched.extend(rule.map(|rule| rule.id));
                self.compare_ingress(observed, path, &destination, &servers, (hop, listener, rule));
            }
        }

        self.find_gone_rules(listener, &matched);
    }

    /// Compares where a tunnel starts. A server that says so itself is certain, and otherwise it's the
    /// one that has the address it connects from.
    fn compare_tunnel_servers(&mut self, tunnel: &ObservedTunnel, hop: &Hop) {
        let graph = self.graph;
        let recorded = graph.hosts_of(hop);
        // One that was looked at without finding the tunnel is ruled out...
        let is_scanned = |server: &ComputeNode| {
            graph
                .connection(server)
                .is_some_and(|connection| connection.discovery.scanned)
        };
        let reporting: Vec<&ComputeNode> = graph
            .connections
            .iter()
            .filter(|connection| {
                let mut daemons = connection.discovery.tunnels.iter();

                daemons.any(|daemon| is_same_tunnel(tunnel, &daemon.tunnel))
            })
            .filter_map(|connection| graph.find::<ComputeNode>(connection.compute_node_id))
            .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
            .collect();
        let is_recorded = |server: &ComputeNode| recorded.iter().any(|known| known.id == server.id);

        if !reporting.is_empty() {
            let is_moved = !recorded.is_empty()
                && recorded
                    .iter()
                    .all(|known| is_scanned(known) && !reporting.iter().any(|server| server.id == known.id));

            for (index, server) in reporting.into_iter().filter(|server| !is_recorded(server)).enumerate() {
                let fix = if is_moved && index == 0 {
                    Fix::SetHost(server.into())
                } else {
                    Fix::AddHost(server.into())
                };
                let before = recorded
                    .first()
                    .filter(|_| is_moved)
                    .map(|server| EntityKey::from(*server));
                let observed = Said::label(graph, server);
                self.field(
                    hop,
                    RelationType::RunsOn.name(),
                    Said::name(graph, before),
                    observed,
                    fix,
                );
            }

            return;
        }

        if !recorded.is_empty() {
            return;
        }

        let addresses = tunnel
            .connectors
            .iter()
            .filter_map(|connector| connector.address.as_deref());
        let mut seen = HashSet::new();

        for address in addresses {
            let mut servers = graph
                .compute_nodes
                .iter()
                .filter(|server| server.lifecycle == Lifecycle::Active && graph.has_address(server, address));

            // Several servers behind one router share its address...
            if let (Some(server), None) = (servers.next(), servers.next())
                && !is_scanned(server)
                && seen.insert(server.id)
            {
                self.field(
                    hop,
                    RelationType::RunsOn.name(),
                    Said::nothing(),
                    Said::label(graph, server),
                    Fix::AddHost(server.into()),
                );
            }
        }
    }

    pub(super) fn compare_ingress(
        &mut self,
        observed: &ObservedIngress,
        path: Option<String>,
        destination: &Destination,
        servers: &[&'a ComputeNode],
        (hop, listener, rule): (&'a Hop, &'a HopListener, Option<&'a HopRule>),
    ) {
        let host = observed.hostname.as_deref();
        let is_same = rule.is_some_and(|rule| rule.service() == Some(&observed.service));
        let has_target = rule.is_some_and(|rule| rule.target_hop_id.is_some() || rule.target_workload_id.is_some());
        let behind = self.behind(destination, host, servers, hop);
        let label = match host {
            // Every port of a router leads somewhere else, whatever the host is...
            None if hop.category == HopCategory::Forwarding => self.graph.label(listener.into()),
            host => format!("{}{}", host.unwrap_or("*"), path.as_deref().unwrap_or_default()),
        };

        if let Behind::NewApp(server_id, app) = &behind
            && !(is_same && has_target)
        {
            self.missing_in(
                Some(hop.into()),
                EntityType::Workload,
                &app.service_name,
                Said::read(observed.service.as_str()),
                Fix::AddWorkload {
                    server_id: *server_id,
                    workload: Box::new(app.clone()),
                    is_discovered: false,
                },
            );
        }

        let mut target = RuleTarget {
            port: match destination {
                Destination::Web { port, .. } => Some(*port),
                Destination::Other { port, .. } => *port,
                _ => None,
            },
            service: Some(observed.service.clone()),
            ..RuleTarget::default()
        };
        let mut name = None;

        match behind {
            Behind::Hop(proxy) => {
                target.hop_id = Some(proxy.id);
                name = Some(("target_hop_id", Said::label(self.graph, proxy)));
            }
            Behind::Workload(workload) => {
                target.workload_id = Some(workload.id);
                name = Some(("target_workload_id", Said::label(self.graph, workload)));
            }
            Behind::NewApp(..) | Behind::Unknown => {}
        }

        let Some(rule) = rule else {
            return self.missing_in(
                Some(listener.into()),
                EntityType::HopRule,
                &label,
                Said::read(observed.service.as_str()),
                Fix::AddHopRule {
                    listener_id: listener.id,
                    match_host: observed.hostname.clone(),
                    match_path: path,
                    target,
                },
            );
        };

        if !is_same {
            // What someone picked themselves says more than not knowing...
            if name.is_none() && rule.service().is_none() {
                target.hop_id = rule.target_hop_id;
                target.workload_id = rule.target_workload_id;
            }

            self.field(
                rule,
                "service",
                Said::of(rule, json!(rule.service())),
                Said::read(observed.service.as_str()),
                Fix::SetRuleTarget(target),
            );
        } else if let Some((field, name)) = name
            // A proxy that was found later is what really comes before the app...
            && (!has_target || target.hop_id.is_some() && target.hop_id != rule.target_hop_id)
        {
            self.field(rule, field, Said::nothing(), name, Fix::SetRuleTarget(target));
        } else {
            self.recognized.insert(rule.into());
        }
    }

    fn behind(
        &self,
        destination: &Destination,
        hostname: Option<&str>,
        servers: &[&'a ComputeNode],
        hop: &Hop,
    ) -> Behind<'a> {
        let (host, port) = match destination {
            Destination::Web { host, port } => (host.as_str(), *port),
            // A whole server can be opened up, of which visitors mostly see its website...
            Destination::Other { host, port } => (host.as_str(), port.unwrap_or(443)),
            _ => return Behind::Unknown,
        };
        let graph = self.graph;
        let endpoint_at = |server: &ComputeNode| graph.connection(server)?.discovery.endpoint(host, port);
        // The name of a container only means something on the server itself...
        let (server, is_container) = if is_local_host(host) {
            let answering = servers.iter().find(|server| endpoint_at(server).is_some());
            (answering.or(servers.first()).copied(), false)
        } else if let Some(server) = servers.iter().find(|server| endpoint_at(server).is_some()) {
            (Some(*server), true)
        } else if let Some(server) = graph.server_near(host, hop).or_else(|| graph.server_named(host)) {
            (Some(server), false)
        } else {
            (servers.first().copied().filter(|_| !host.contains(['.', ':'])), true)
        };
        let Some(server) = server else {
            return Behind::Unknown;
        };

        if let Some(proxy) = self.proxy_on(server, port, is_container.then_some(host)) {
            return Behind::Hop(proxy);
        }

        let app_of = |workload: &Workload| {
            let deployment = graph.find::<Deployment>(workload.deployment_id)?;

            graph.find::<App>(deployment.app_id)
        };
        let is_named = |workload: &Workload| {
            app_of(workload).is_some_and(|app| {
                hostname.is_some_and(|hostname| app.service_name.eq_ignore_ascii_case(hostname))
                    || is_container && app.service_name.eq_ignore_ascii_case(host)
            })
        };
        let mut apps: Vec<&Workload> = graph
            .workloads
            .iter()
            .filter(|workload| workload.lifecycle != Lifecycle::Decommissioned && workload.serves_requests())
            .filter(|workload| graph.hosts_of(*workload).iter().any(|own| own.id == server.id))
            .filter(|workload| is_named(workload) || !is_container && workload.listen_port == Some(port))
            .collect();
        apps.sort_by_key(|workload| (workload.listen_port != Some(port), !is_named(workload), workload.id));

        if let Some(workload) = apps.first() {
            return Behind::Workload(workload);
        }

        let is_web = matches!(destination, Destination::Web { .. });
        let Some(hostname) = hostname.filter(|hostname| is_web && !hostname.contains('*')) else {
            return Behind::Unknown;
        };
        let endpoint = endpoint_at(server);

        Behind::NewApp(
            server.id,
            ObservedWorkload {
                service_name: hostname.to_owned(),
                framework_kind: endpoint.and_then(|endpoint| endpoint.framework_kind.clone()),
                runtime_kind: endpoint
                    .map(|endpoint| endpoint.runtime_kind.clone())
                    .unwrap_or_default(),
                listen_address: None,
                listen_port: Some(port),
                socket: None,
                databases: Vec::new(),
            },
        )
    }

    /// The proxy on a server that listens on a port, or that runs in a certain container.
    fn proxy_on(&self, server: &ComputeNode, port: u16, container: Option<&str>) -> Option<&'a Hop> {
        self.graph.hops.iter().find(|hop| {
            let is_here = hop.lifecycle == Lifecycle::Active
                && !hop.is_tunnel()
                && !hop.is_edge()
                && self.graph.hosts_of(*hop).iter().any(|own| own.id == server.id);
            let listens = || {
                let mut listeners = self.graph.active_listeners_of(EntityKey::from(*hop)).into_iter();

                listeners.any(|listener| listener.port == Some(port))
            };
            let is_container = |name: &str| {
                let place = hop.config_location.as_deref().unwrap_or_default();

                place.strip_prefix("docker:") == Some(name) || hop.name.eq_ignore_ascii_case(name)
            };

            is_here && container.map_or_else(listens, is_container)
        })
    }
}

impl crate::graph::Graph {
    fn resource_in(&self, store: &DataStore, name: &str) -> Option<&DataResource> {
        self.data_resources.iter().find(|resource| {
            resource.store_id == store.id
                && resource.lifecycle != Lifecycle::Decommissioned
                && resource.name.eq_ignore_ascii_case(name)
        })
    }

    fn server_named(&self, name: &str) -> Option<&ComputeNode> {
        self.compute_nodes
            .iter()
            .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
            .find(|server| server.name.eq_ignore_ascii_case(name))
    }
}

fn is_same_tunnel(tunnel: &ObservedTunnel, id_or_name: &str) -> bool {
    tunnel.id.eq_ignore_ascii_case(id_or_name) || tunnel.name == id_or_name
}

pub(super) fn is_in_use(lifecycle: Lifecycle) -> bool {
    matches!(lifecycle, Lifecycle::Active | Lifecycle::Deprecated)
}

/// Writes the pattern of a path, such as `^/api/.*`, the way that other proxies do, as long as it only
/// says how a path starts.
fn plain_path(pattern: &str) -> String {
    let start = pattern.trim_start_matches('^');
    let start = start.strip_suffix('$').unwrap_or(start);
    let start = start.strip_suffix(".*").or(start.strip_suffix('*')).unwrap_or(start);
    let is_plain = !start.contains(['\\', '[', '(', '|', '?', '+', '*', '{', '^', '$']);

    match start.trim_end_matches('/') {
        _ if !is_plain => pattern.to_owned(),
        "" => "/".to_owned(),
        path if path.starts_with('/') => path.to_owned(),
        path => format!("/{path}"),
    }
}
