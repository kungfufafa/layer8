use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::Ipv4Addr;

use crate::graph::{Graph, Path, Problem, ProblemCode, Severity, StepKind, StepNote};
use crate::models::{
    App, ComputeNode, DataResource, DataStore, Deployment, EntityKey, EntityType, Exposure, Hop, HopCategory,
    HopListener, HopRule, HostType, Ip, Lifecycle, Network, Provider, RelationType, Subdomain, Workload,
};
use crate::topology::icons::icon_for;
use crate::topology::{
    CLOUD_GROUP, DNS_GROUP, INTERNET, LAN_GROUP, TopologyEdgeKind, TopologyItem, TopologyKind, TopologyLayer,
    TopologyModel,
};

const NO_PROJECT: &str = "—";

/// How many addresses of a proxy are named.
const SHOWN_LISTENERS: usize = 2;

/// Draws the map of everything, or of what belongs to one client or project. What a request of that
/// project passes on its way is part of it too, even when it's shared with others.
pub fn build_topology(graph: &Graph, paths: &[Path], problems: &[Problem], scope: Option<EntityKey>) -> TopologyModel {
    let mut builder = Builder::new(graph, paths, problems, scope);

    builder.add_dns();
    builder.add_internet_lines();
    builder.add_addresses();
    builder.add_servers();
    builder.add_hops();
    builder.add_certificates();
    builder.add_apps();
    builder.add_requests();
    builder.add_routes();
    builder.add_unknown_routes();

    builder.finish()
}

/// The paths of the hostnames that belong to a client or project.
pub fn paths_in<'a>(graph: &Graph, paths: &'a [Path], scope: Option<EntityKey>) -> Vec<&'a Path> {
    let is_in_scope = scope_of(graph, scope);

    paths
        .iter()
        .filter(|path| {
            let subdomain = EntityType::Subdomain.key(path.subdomain_id);

            !graph.is_decommissioned(subdomain) && is_in_scope(subdomain)
        })
        .collect()
}

pub fn dns_id(record: u64) -> String {
    format!("dns-{record}")
}

pub fn ip_id(ip: u64) -> String {
    format!("ip-{ip}")
}

pub fn hop_id(hop: u64) -> String {
    format!("hop-{hop}")
}

pub fn host_id(server: u64) -> String {
    format!("group-host-{server}")
}

pub fn deploy_id(deployment: u64) -> String {
    format!("deploy-{deployment}")
}

/// A deployment that runs on several servers has a node on each.
pub fn deploy_id_on(deployment: u64, server: u64) -> String {
    format!("deploy-{deployment}-{server}")
}

fn isp_id(provider: u64) -> String {
    format!("group-isp-{provider}")
}

fn scope_of(graph: &Graph, scope: Option<EntityKey>) -> impl Fn(EntityKey) -> bool {
    let projects = scope.map(|scope| graph.effective_projects(scope).ids);

    move |key| {
        projects
            .as_ref()
            .is_none_or(|projects| !graph.effective_projects(key).ids.is_disjoint(projects))
    }
}

struct Builder<'a> {
    graph: &'a Graph,
    paths: Vec<&'a Path>,
    /// Where the DNS records of each subdomain lead in the end.
    addresses: HashMap<u64, &'a str>,
    shown: HashSet<EntityKey>,
    troubled: HashSet<EntityKey>,
    troubled_hosts: HashSet<&'a str>,
    /// The hops that a hostname gets stuck at.
    dead_ends: HashSet<u64>,
    /// The node that stands for each workload.
    workload_nodes: HashMap<u64, String>,
    model: TopologyModel,
}

impl<'a> Builder<'a> {
    fn new(graph: &'a Graph, paths: &'a [Path], problems: &'a [Problem], scope: Option<EntityKey>) -> Self {
        let addresses = paths
            .iter()
            .filter_map(|path| Some((path.subdomain_id, path.address.as_deref()?)))
            .collect();
        let paths = paths_in(graph, paths, scope);
        let serious = || problems.iter().filter(|problem| problem.severity != Severity::Info);
        let stuck: HashSet<_> = serious()
            .filter(|problem| problem.code == ProblemCode::PathIncomplete)
            .map(|problem| problem.entity)
            .collect();

        Self {
            graph,
            shown: shown(graph, &paths, scope),
            troubled: serious().map(|problem| problem.entity).collect(),
            troubled_hosts: serious().filter_map(|problem| problem.host.as_deref()).collect(),
            dead_ends: paths
                .iter()
                .filter(|path| stuck.contains(&EntityType::Subdomain.key(path.subdomain_id)))
                .flat_map(|path| entities_of(path, StepKind::Hop))
                .collect(),
            paths,
            addresses,
            workload_nodes: HashMap::new(),
            model: TopologyModel::default(),
        }
    }

    fn shows(&self, key: impl Into<EntityKey>) -> bool {
        self.shown.contains(&key.into())
    }

    fn has_problem(&self, key: impl Into<EntityKey>) -> bool {
        self.troubled.contains(&key.into())
    }

    fn project_of(&self, key: EntityKey) -> String {
        let names: Vec<_> = self
            .graph
            .effective_projects(key)
            .ids
            .into_iter()
            .filter_map(|id| self.graph.find::<crate::models::Project>(id))
            .map(|project| project.name.as_str())
            .collect();

        if names.is_empty() {
            NO_PROJECT.to_owned()
        } else {
            names.join(", ")
        }
    }

    /// A node for an entity, which still needs its texts and its place.
    fn node(&self, id: String, layer: TopologyLayer, kind: TopologyKind, entity: EntityKey) -> TopologyItem {
        TopologyItem {
            project: self.project_of(entity),
            problem: self.has_problem(entity),
            entity_type: Some(entity.entity_type),
            entity_id: Some(entity.id),
            ..plain(id, layer, kind)
        }
    }

    fn add(&mut self, item: TopologyItem) {
        if self.model.item(&item.id).is_none() {
            self.model.items.push(item);
        }
    }

    fn request(&mut self, source: &str, target: &str, label: &str, problem: bool) {
        self.model
            .connect(source, target, label, TopologyEdgeKind::Request, problem);
    }

    fn add_dns(&mut self) {
        self.add(TopologyItem {
            title: "Internet".to_owned(),
            subtitle: "Pengunjung".to_owned(),
            ..plain(INTERNET.to_owned(), TopologyLayer::Internet, TopologyKind::Internet)
        });

        let mut records: Vec<_> = self
            .graph
            .dns_records
            .iter()
            .filter(|record| self.shows(*record))
            .filter_map(|record| Some((self.graph.find::<Subdomain>(record.subdomain_id)?, record)))
            .collect();
        records.sort_by_key(|(subdomain, record)| (&subdomain.hostname, record.id));

        if records.is_empty() {
            return;
        }

        self.add(TopologyItem {
            group: true,
            title: "DNS".to_owned(),
            subtitle: format!("{} record", records.len()),
            ..plain(DNS_GROUP.to_owned(), TopologyLayer::Dns, TopologyKind::Dns)
        });

        for (subdomain, record) in records {
            let id = dns_id(record.id);
            let node = self.node(id.clone(), TopologyLayer::Dns, TopologyKind::Dns, record.into());

            self.add(TopologyItem {
                parent_id: Some(DNS_GROUP.to_owned()),
                title: subdomain.hostname.clone(),
                subtitle: format!("{} {}", record.record_type, record.target),
                mono: true,
                problem: node.problem
                    || self.has_problem(subdomain)
                    || self.troubled_hosts.contains(subdomain.hostname.as_str()),
                ..node
            });
            self.request(INTERNET, &id, "", false);
        }
    }

    /// The addresses and hops on the lines of each internet provider.
    fn add_internet_lines(&mut self) {
        for provider in self.graph.providers.iter().filter(|provider| provider.is_isp()) {
            let ips = self.ips_on(provider);
            let hops: Vec<_> = self
                .graph
                .hops
                .iter()
                .filter(|hop| self.shows(*hop) && self.is_on_line(hop, provider, &ips))
                .collect();

            if (ips.is_empty() && hops.is_empty()) || self.graph.is_decommissioned(provider.into()) {
                continue;
            }

            let id = isp_id(provider.id);
            let node = self.node(id.clone(), TopologyLayer::Nat, TopologyKind::Isp, provider.into());

            self.add(TopologyItem {
                group: true,
                title: provider.name.clone(),
                subtitle: "Provider / ISP".to_owned(),
                icon: icon_for(TopologyKind::Isp, &provider.name),
                ..node
            });

            for ip in ips {
                self.add_ip(ip, Some(id.clone()));
            }

            for hop in hops {
                self.add_hop(hop, Some(id.clone()));
            }
        }
    }

    /// The public addresses in use that come with a provider's line, or that its hop listens on.
    fn ips_on(&self, provider: &Provider) -> Vec<&'a Ip> {
        let graph = self.graph;

        graph
            .ips
            .iter()
            .filter(|ip| ip.exposure == Some(Exposure::Public) && self.is_used(ip))
            .filter(|ip| match graph.internet_subscription(&ip.address) {
                Some(subscription) => subscription.provider_id == Some(provider.id),
                None => self.hops_at(ip).any(|hop| hop.name == provider.name),
            })
            .collect()
    }

    /// Whether a hop that isn't on a server belongs to a provider's line.
    fn is_on_line(&self, hop: &Hop, provider: &Provider, ips: &[&Ip]) -> bool {
        self.graph.servers_of(hop).is_empty()
            && (hop.name == provider.name
                || self
                    .listeners_of(hop)
                    .any(|listener| ips.iter().any(|ip| listener.ip_id == Some(ip.id))))
    }

    /// The other addresses that lead somewhere, such as the one of a VPS.
    fn add_addresses(&mut self) {
        for ip in &self.graph.ips {
            if self.graph.is_decommissioned(ip.into()) {
                continue;
            }

            let is_target = self
                .graph
                .dns_records
                .iter()
                .any(|record| self.shows(record) && record.target == ip.address);

            if (ip.exposure == Some(Exposure::Public) && self.is_used(ip)) || is_target {
                self.add_ip(ip, None);
            }
        }
    }

    fn is_used(&self, ip: &Ip) -> bool {
        !self.graph.is_decommissioned(ip.into()) && self.hops_at(ip).next().is_some()
    }

    fn hops_at(&self, ip: &Ip) -> impl Iterator<Item = &'a Hop> {
        let graph = self.graph;

        graph
            .listeners
            .iter()
            .filter(move |listener| listener.lifecycle == Lifecycle::Active && listener.ip_id == Some(ip.id))
            .filter_map(|listener| graph.find::<Hop>(listener.hop_id))
            .filter(|hop| self.shows(*hop))
    }

    fn listeners_of(&self, hop: &Hop) -> impl Iterator<Item = &'a HopListener> {
        self.graph
            .listeners
            .iter()
            .filter(move |listener| listener.lifecycle == Lifecycle::Active && listener.hop_id == hop.id)
    }

    fn rules_of(&self, hop: &Hop) -> impl Iterator<Item = (&'a HopListener, &'a HopRule)> {
        self.listeners_of(hop).flat_map(|listener| {
            self.graph
                .rules
                .iter()
                .filter(|rule| rule.lifecycle == Lifecycle::Active && rule.listener_id == listener.id)
                .map(move |rule| (listener, rule))
        })
    }

    fn add_ip(&mut self, ip: &Ip, parent_id: Option<String>) {
        let node = self.node(ip_id(ip.id), TopologyLayer::Ip, TopologyKind::Ip, ip.into());

        self.add(TopologyItem {
            parent_id,
            title: ip.address.clone(),
            subtitle: match ip.exposure {
                Some(Exposure::Internal) => "IP internal",
                Some(Exposure::Partner) => "IP partner",
                _ => "IP publik",
            }
            .to_owned(),
            mono: true,
            ..node
        });
    }

    fn add_servers(&mut self) {
        let servers: Vec<_> = self
            .graph
            .compute_nodes
            .iter()
            .filter(|server| self.shows(*server))
            .map(|server| (server, self.place_of(server)))
            .collect();
        let servers_in = |group: &str| servers.iter().filter(|(_, place)| place == group).count();

        self.add_lan(servers_in(LAN_GROUP));
        self.add_cloud(servers_in(CLOUD_GROUP));

        for (server, place) in servers {
            let guests = self
                .graph
                .relating(server, RelationType::RunsOn)
                .filter(|key| self.shows(*key));
            let (guests, tenants): (Vec<_>, Vec<_>) =
                guests.partition(|key| key.entity_type == EntityType::ComputeNode);
            let apps: HashSet<_> = tenants
                .iter()
                .filter_map(|key| self.graph.find::<Workload>(key.id).filter(|_| is_workload(key)))
                .map(|workload| workload.deployment_id)
                .collect();
            let kind = kind_of(server, !guests.is_empty(), !apps.is_empty());
            let node = self.node(host_id(server.id), TopologyLayer::Compute, kind, server.into());

            self.add(TopologyItem {
                parent_id: Some(place),
                group: true,
                title: server.name.clone(),
                subtitle: name_of(kind, server).to_owned(),
                icon: icon_for(kind, &self.hint_of(server)),
                count: Some(guests.len() + apps.len()),
                ..node
            });
        }
    }

    fn add_lan(&mut self, servers: usize) {
        if servers == 0 {
            return;
        }

        let graph = self.graph;
        let ips_in = |network: &Network| {
            let id = network.id;
            graph.ips.iter().filter(move |ip| ip.network_id == Some(id))
        };
        let network = graph.networks.iter().find(|network| {
            let mut ips = ips_in(network).peekable();
            let is_public = ips.peek().is_some() && ips.all(|ip| ip.exposure == Some(Exposure::Public));

            self.shows(*network) && !is_public
        });
        let range = network
            .and_then(|network| network.cidr.clone())
            .or_else(|| internal_range(graph));
        let lan = plain(LAN_GROUP.to_owned(), TopologyLayer::Compute, TopologyKind::Lan);

        self.add(TopologyItem {
            group: true,
            title: network.map_or("LAN", |network| &network.name).to_owned(),
            mono: range.is_some(),
            subtitle: range.unwrap_or_else(|| format!("{servers} server")),
            problem: network.is_some_and(|network| self.has_problem(network)),
            entity_type: network.map(|_| EntityType::Network),
            entity_id: network.map(|network| network.id),
            ..lan
        });
    }

    fn add_cloud(&mut self, servers: usize) {
        if servers == 0 {
            return;
        }

        self.add(TopologyItem {
            group: true,
            title: "Cloud / VPS".to_owned(),
            subtitle: format!("{servers} server"),
            ..plain(CLOUD_GROUP.to_owned(), TopologyLayer::Compute, TopologyKind::External)
        });
    }

    /// The group a server is in: the machine that hosts it, or else the cloud or the own network.
    fn place_of(&self, server: &ComputeNode) -> String {
        match (self.host_of(server), server.host_type) {
            (Some(host), _) if self.shows(host) => host_id(host.id),
            (_, Some(HostType::Vps | HostType::CloudInstance)) => CLOUD_GROUP.to_owned(),
            _ => LAN_GROUP.to_owned(),
        }
    }

    /// The machine that hosts a server, unless they were recorded as hosting each other.
    fn host_of(&self, server: &ComputeNode) -> Option<&'a ComputeNode> {
        let host = *self.graph.servers_of(server).first()?;
        let is_circular = self.graph.servers_of(host).iter().any(|parent| parent.id == server.id);

        (!is_circular).then_some(host)
    }

    fn hint_of(&self, server: &ComputeNode) -> String {
        let system = self
            .graph
            .specs(server)
            .and_then(|known| known.specs.system.as_deref())
            .unwrap_or_default();
        let provider = server
            .provider_id
            .and_then(|id| self.graph.find::<Provider>(id))
            .map_or("", |provider| &provider.name);

        [&server.name, &server.kind, system, provider].join(" ")
    }

    fn add_hops(&mut self) {
        for hop in self
            .graph
            .hops
            .iter()
            .filter(|hop| self.shows(*hop))
            .collect::<Vec<_>>()
        {
            let host = self.graph.servers_of(hop).first().map(|server| host_id(server.id));
            self.add_hop(hop, host);
        }
    }

    fn add_hop(&mut self, hop: &Hop, parent_id: Option<String>) {
        let (layer, kind) = match hop.category {
            HopCategory::Forwarding => (TopologyLayer::Nat, TopologyKind::Nat),
            HopCategory::Proxy => (TopologyLayer::Proxy, TopologyKind::Proxy),
        };
        let subtitle = match hop.category {
            HopCategory::Forwarding => self.forwarded_ports(hop),
            HopCategory::Proxy => self.addresses_of(hop),
        };
        let hint = [
            hop.name.as_str(),
            hop.managed_by.as_deref().unwrap_or_default(),
            hop.config_location.as_deref().unwrap_or_default(),
            &hop.kind,
        ]
        .join(" ");
        let node = self.node(hop_id(hop.id), layer, kind, hop.into());

        self.add(TopologyItem {
            parent_id,
            title: hop.name.clone(),
            mono: subtitle.is_some(),
            subtitle: subtitle.unwrap_or_else(|| {
                match hop.category {
                    HopCategory::Forwarding => "NAT",
                    HopCategory::Proxy => "Reverse proxy",
                }
                .to_owned()
            }),
            icon: icon_for(kind, &hint),
            problem: node.problem || self.is_unknown_proxy(hop),
            ..node
        });
    }

    fn forwarded_ports(&self, hop: &Hop) -> Option<String> {
        let ports: BTreeSet<_> = self
            .listeners_of(hop)
            .filter_map(|listener| listener.port)
            .filter(|port| matches!(port, 80 | 443))
            .collect();

        (!ports.is_empty()).then(|| format!("NAT {}", list(ports)))
    }

    fn addresses_of(&self, hop: &Hop) -> Option<String> {
        let addresses: Vec<_> = self
            .listeners_of(hop)
            .filter_map(|listener| self.address_of(listener))
            .take(SHOWN_LISTENERS)
            .collect();

        (!addresses.is_empty()).then(|| addresses.join(", "))
    }

    fn address_of(&self, listener: &HopListener) -> Option<String> {
        let ip = listener.ip_id.and_then(|id| self.graph.find::<Ip>(id));

        address(ip.map(|ip| ip.address.as_str()), listener.port)
    }

    /// Whether hostnames get stuck at a proxy that no hostname was recorded for.
    fn is_unknown_proxy(&self, hop: &Hop) -> bool {
        hop.category == HopCategory::Proxy
            && self.dead_ends.contains(&hop.id)
            && self.rules_of(hop).all(|(_, rule)| rule.match_host.is_none())
    }

    fn add_certificates(&mut self) {
        for certificate in &self.graph.certificates {
            let Some(hop) = self
                .graph
                .find::<HopListener>(certificate.listener_id)
                .and_then(|listener| self.model.item(&hop_id(listener.hop_id)))
                .filter(|_| certificate.lifecycle == Lifecycle::Active)
            else {
                continue;
            };
            let parent_id = hop.parent_id.clone();
            let node = self.node(
                format!("cert-{}", certificate.id),
                TopologyLayer::Proxy,
                TopologyKind::Certificate,
                certificate.into(),
            );

            self.add(TopologyItem {
                parent_id,
                title: self.graph.label(certificate.into()),
                subtitle: certificate.issuer.clone().unwrap_or_else(|| "Sertifikat".to_owned()),
                ..node
            });
        }
    }

    fn add_apps(&mut self) {
        let mut workloads: Vec<_> = self
            .graph
            .workloads
            .iter()
            .filter(|workload| self.shows(*workload))
            .collect();
        // The part that answers requests describes the app best...
        workloads.sort_by_key(|workload| {
            (
                workload.deployment_id,
                !workload.serves_requests(),
                workload.listen_port.is_none(),
                workload.id,
            )
        });

        for workload in workloads {
            let Some((deployment, app)) = self
                .graph
                .find::<Deployment>(workload.deployment_id)
                .and_then(|deployment| Some((deployment, self.graph.find::<App>(deployment.app_id)?)))
            else {
                continue;
            };
            let server = self.graph.servers_of(workload).first().map(|server| server.id);
            let parent_id = server.map(host_id);
            let mut id = deploy_id(deployment.id);

            if let Some(server) = server
                && self.model.item(&id).is_some_and(|item| item.parent_id != parent_id)
            {
                id = deploy_id_on(deployment.id, server);
            }

            self.workload_nodes.insert(workload.id, id.clone());
            self.add_app(id.clone(), parent_id, workload, deployment, app);
            self.add_data(&id, workload);
        }
    }

    fn add_app(
        &mut self,
        id: String,
        parent_id: Option<String>,
        workload: &Workload,
        deployment: &Deployment,
        app: &App,
    ) {
        let address = address(workload.listen_address.as_deref(), workload.listen_port);
        let hint = [
            app.framework_kind.as_deref().unwrap_or_default(),
            &workload.runtime_kind,
        ]
        .join(" ");
        let problem = self.has_problem(app)
            || self.troubled_hosts.contains(app.service_name.as_str())
            || self.graph.workloads_of(deployment).any(|part| self.has_problem(part));
        let node = self.node(id, TopologyLayer::App, TopologyKind::App, deployment.into());

        self.add(TopologyItem {
            parent_id,
            title: if app.service_name.is_empty() {
                app.slug.clone()
            } else {
                app.service_name.clone()
            },
            mono: address.is_some(),
            subtitle: address.unwrap_or_else(|| workload.runtime_kind.clone()),
            icon: icon_for(TopologyKind::App, &hint),
            problem: node.problem || problem,
            ..node
        });
    }

    fn add_data(&mut self, app: &str, workload: &Workload) {
        for key in self.graph.data_of(workload) {
            let Some((resource, store)) = self
                .graph
                .find::<DataResource>(key.id)
                .filter(|_| !self.graph.is_decommissioned(key))
                .and_then(|resource| Some((resource, self.graph.find::<DataStore>(resource.store_id)?)))
            else {
                continue;
            };
            let kind = match store.kind.as_str() {
                "redis" => TopologyKind::Cache,
                "object_storage" => TopologyKind::Storage,
                _ => TopologyKind::Database,
            };
            let id = format!("data-{}-{}", key.entity_type.name(), key.id);
            let node = self.node(id.clone(), TopologyLayer::Data, kind, key);

            self.add(TopologyItem {
                title: resource.name.clone(),
                subtitle: store.name.clone(),
                icon: icon_for(kind, &store.kind),
                problem: node.problem || self.has_problem(store),
                ..node
            });
            self.model
                .connect(app, &id, "memakai data", TopologyEdgeKind::Dependency, false);
        }
    }

    /// The lines from the DNS records to the addresses, and on to what answers there.
    fn add_requests(&mut self) {
        for record in self
            .graph
            .dns_records
            .iter()
            .filter(|record| self.shows(*record))
            .collect::<Vec<_>>()
        {
            let address = match record.record_type.as_str() {
                "CNAME" => self.addresses.get(&record.subdomain_id).copied(),
                _ => Some(record.target.as_str()),
            };

            if let Some(ip) = self.graph.ips.iter().find(|ip| Some(ip.address.as_str()) == address) {
                self.request(&dns_id(record.id), &ip_id(ip.id), &record.record_type, false);
            }
        }

        for ip in self.graph.ips.iter().filter(|ip| !self.is_used(ip)).collect::<Vec<_>>() {
            if let Some(server) = self.graph.server_at(&ip.address) {
                self.request(&ip_id(ip.id), &host_id(server.id), "", false);
            }
        }

        for listener in &self.graph.listeners {
            if let Some(ip) = listener.ip_id.filter(|_| listener.lifecycle == Lifecycle::Active) {
                self.request(&ip_id(ip), &hop_id(listener.hop_id), "", false);
            }
        }
    }

    /// The lines that the rules of the hops draw to other hops and to the apps.
    fn add_routes(&mut self) {
        let mut forwards: BTreeMap<(u64, u64), (BTreeSet<u16>, bool)> = BTreeMap::new();

        for hop in &self.graph.hops {
            for (listener, rule) in self.rules_of(hop) {
                let is_wrong = rule.target_port.is_none() || self.has_problem(rule);

                if let Some(target) = rule.target_hop_id.and_then(|id| self.graph.find::<Hop>(id)) {
                    let (ports, problem) = forwards.entry((hop.id, target.id)).or_default();
                    ports.extend(rule.target_port.or(listener.port));
                    *problem |= is_wrong || self.is_unknown_proxy(target);
                }
            }
        }

        for ((from, to), (ports, problem)) in forwards {
            self.request(&hop_id(from), &hop_id(to), &list(ports), problem);
        }

        for hop in &self.graph.hops {
            for (listener, rule) in self.rules_of(hop).collect::<Vec<_>>() {
                let Some(workload) = rule.target_workload_id.and_then(|id| self.graph.find::<Workload>(id)) else {
                    continue;
                };
                let Some(target) = self.workload_nodes.get(&workload.id).cloned() else {
                    continue;
                };
                let from = self.address_of(listener);
                let to = rule
                    .target_port
                    .or(workload.listen_port)
                    .map(|port| port.to_string())
                    .or_else(|| workload.socket.clone());
                let label: Vec<_> = from.into_iter().chain(to).collect();
                let is_wrong =
                    (rule.target_port.is_none() && workload.socket.is_none() && workload.runtime_kind != "static")
                        || self.has_problem(rule);

                self.request(&hop_id(hop.id), &target, &label.join(" → "), is_wrong);
            }
        }
    }

    /// Dashed lines to the apps that a hostname should reach, although no rule leads there.
    fn add_unknown_routes(&mut self) {
        for path in self.paths.clone() {
            let Some(target) = path
                .workload_id
                .filter(|_| path.has(StepNote::RouteUnknown))
                .and_then(|id| self.workload_nodes.get(&id).cloned())
            else {
                continue;
            };
            let Some(hop) = entities_of(path, StepKind::Hop).last() else {
                continue;
            };
            let source = hop_id(hop);
            let is_known = self
                .model
                .edges
                .iter()
                .any(|edge| edge.source == source && edge.target == target);

            if !is_known {
                self.model
                    .connect(&source, &target, "rute ?", TopologyEdgeKind::Dependency, true);
            }
        }
    }

    fn finish(self) -> TopologyModel {
        let mut model = self.model;
        let ids: HashSet<String> = model.items.iter().map(|item| item.id.clone()).collect();
        let lan = ids.contains(LAN_GROUP).then(|| LAN_GROUP.to_owned());

        for item in &mut model.items {
            if item.parent_id.as_ref().is_some_and(|parent| !ids.contains(parent)) {
                item.parent_id.clone_from(&lan);
            }
        }

        model
            .edges
            .retain(|edge| ids.contains(&edge.source) && ids.contains(&edge.target));

        let mut counts: HashMap<String, usize> = HashMap::new();

        for parent in model.items.iter().filter_map(|item| item.parent_id.clone()) {
            *counts.entry(parent).or_default() += 1;
        }

        for item in model.items.iter_mut().filter(|item| item.group && item.count.is_none()) {
            item.count = Some(counts.get(&item.id).copied().unwrap_or_default());
        }

        model
    }
}

fn plain(id: String, layer: TopologyLayer, kind: TopologyKind) -> TopologyItem {
    TopologyItem {
        id,
        parent_id: None,
        group: false,
        layer,
        kind,
        title: String::new(),
        subtitle: String::new(),
        icon: icon_for(kind, ""),
        mono: false,
        count: None,
        problem: false,
        project: NO_PROJECT.to_owned(),
        entity_type: None,
        entity_id: None,
    }
}

/// What is in scope, what the requests to it pass on their way, and the servers all of that runs on.
fn shown(graph: &Graph, paths: &[&Path], scope: Option<EntityKey>) -> HashSet<EntityKey> {
    let is_in_scope = scope_of(graph, scope);

    let mut shown: HashSet<_> = graph.keys().filter(|key| is_in_scope(*key)).collect();

    for path in paths {
        shown.extend(path.steps.iter().filter_map(|step| step.entity));
        shown.extend(
            path.address
                .as_deref()
                .and_then(|address| graph.server_at(address))
                .map(EntityKey::from),
        );
    }

    let servers: Vec<_> = shown
        .iter()
        .filter(|key| {
            matches!(
                key.entity_type,
                EntityType::Hop | EntityType::Workload | EntityType::ComputeNode
            )
        })
        .flat_map(|key| graph.servers_of(*key))
        .map(EntityKey::from)
        .collect();

    shown.extend(servers);
    shown.retain(|key| !graph.is_decommissioned(*key));

    shown
}

pub fn entities_of(path: &Path, kind: StepKind) -> impl Iterator<Item = u64> {
    path.steps
        .iter()
        .filter(move |step| step.kind == kind)
        .filter_map(|step| Some(step.entity?.id))
}

fn is_workload(key: &EntityKey) -> bool {
    key.entity_type == EntityType::Workload
}

fn kind_of(server: &ComputeNode, has_guests: bool, has_apps: bool) -> TopologyKind {
    if server.kind == "hypervisor" || has_guests {
        TopologyKind::Hypervisor
    } else if has_apps || server.kind == "app" {
        TopologyKind::Vm
    } else if server.host_type == Some(HostType::ContainerHost) {
        TopologyKind::Container
    } else {
        TopologyKind::Host
    }
}

fn name_of(kind: TopologyKind, server: &ComputeNode) -> &'static str {
    match (kind, server.host_type) {
        (TopologyKind::Hypervisor, _) => "Hypervisor",
        (_, Some(HostType::ContainerHost)) => "Host container",
        (_, Some(HostType::Vps)) => "VPS",
        (_, Some(HostType::CloudInstance)) => "Server cloud",
        (_, Some(HostType::BareMetal)) => "Server fisik",
        (TopologyKind::Vm, _) | (_, Some(HostType::Vm)) => "VM",
        _ => "Host",
    }
}

/// The range that all internal addresses share, such as `10.0.0.0/24`.
fn internal_range(graph: &Graph) -> Option<String> {
    let mut ranges = graph
        .ips
        .iter()
        .filter(|ip| ip.exposure == Some(Exposure::Internal))
        .map(|ip| {
            let [a, b, c, _] = ip.address.parse::<Ipv4Addr>().ok()?.octets();

            Some(Ipv4Addr::new(a, b, c, 0))
        });
    let first = ranges.next()??;

    ranges.all(|range| range == Some(first)).then(|| format!("{first}/24"))
}

fn address(ip: Option<&str>, port: Option<u16>) -> Option<String> {
    match (ip.filter(|ip| !ip.is_empty()), port) {
        (Some(ip), Some(port)) => Some(format!("{ip}:{port}")),
        (Some(ip), None) => Some(ip.to_owned()),
        (None, Some(port)) => Some(format!(":{port}")),
        (None, None) => None,
    }
}

fn list(ports: BTreeSet<u16>) -> String {
    let ports: Vec<_> = ports.iter().map(u16::to_string).collect();

    ports.join("/")
}
