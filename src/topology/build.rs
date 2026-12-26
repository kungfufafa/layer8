use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::graph::{Graph, Path, Problem, ProblemCode, Severity, StepKind, StepNote};
use crate::models::{
    App, ComputeCategory, ComputeNode, DataStore, Deployment, DnsRecord, EntityKey, EntityType, Exposure, Hop,
    HopCategory, HopListener, HopRule, HostType, Ip, Lifecycle, Provider, RelationType, Subdomain, Workload,
};
use crate::sources::{Destination, is_public};
use crate::topology::draft::Draft;
use crate::topology::icons::icon_for;
use crate::topology::places::{Place, Places};
use crate::topology::scope::{Shown, paths_in};
use crate::topology::{
    DATA_GROUP, DNS_GROUP, INTERNET, SERVICES_GROUP, TopologyEdge, TopologyEdgeKind, TopologyItem, TopologyKind,
    TopologyLayer, TopologyModel,
};

const NO_PROJECT: &str = "—";

const ISP_GROUP: &str = "group-isp-";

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
    builder.add_stores();
    builder.add_services();
    builder.add_requests();
    builder.add_routes();
    builder.add_unknown_routes();
    builder.add_calls();
    builder.add_replication();

    builder.finish()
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

pub fn store_id(store: u64) -> String {
    format!("data-store-{store}")
}

fn isp_id(provider: u64) -> String {
    format!("{ISP_GROUP}{provider}")
}

/// A rule that sends requests to a workload, with the hop and listener it's at.
type Route<'a> = (&'a Hop, &'a HopListener, &'a HopRule);

/// One of the nodes that stand for something, which has a node on every server that it runs on.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    node: String,
    server: Option<u64>,
    place: Option<String>,
}

struct Builder<'a> {
    graph: &'a Graph,
    paths: Vec<&'a Path>,
    /// The IPs and tunnels that the DNS records of each subdomain lead to in the end.
    leads: HashMap<u64, Vec<EntityKey>>,
    shown: Shown,
    troubled: HashSet<EntityKey>,
    troubled_hosts: HashSet<&'a str>,
    /// The hops that a hostname gets stuck at.
    dead_ends: HashSet<u64>,
    /// The group of the place that each server is at.
    places: HashMap<u64, String>,
    spots: HashMap<EntityKey, Vec<Spot>>,
    draft: Draft,
}

impl<'a> Builder<'a> {
    fn new(graph: &'a Graph, paths: &'a [Path], problems: &'a [Problem], scope: Option<EntityKey>) -> Self {
        let is_tunnel = |key: EntityKey| graph.find::<Hop>(key.id).is_some_and(Hop::is_tunnel);
        let leads = paths
            .iter()
            .map(|path| {
                let leads = path.reached.iter().copied().filter(|key| match key.entity_type {
                    EntityType::Ip => true,
                    EntityType::Hop => is_tunnel(*key),
                    _ => false,
                });

                (path.subdomain_id, leads.collect())
            })
            .collect();
        let paths = paths_in(graph, paths, scope);
        let serious = || problems.iter().filter(|problem| problem.severity != Severity::Info);
        let stuck: HashSet<_> = serious()
            .filter(|problem| problem.code == ProblemCode::PathIncomplete)
            .map(|problem| problem.entity)
            .collect();

        Self {
            graph,
            shown: Shown::new(graph, &paths, scope),
            troubled: serious().map(|problem| problem.entity).collect(),
            troubled_hosts: serious().filter_map(|problem| problem.host.as_deref()).collect(),
            dead_ends: paths
                .iter()
                .filter(|path| stuck.contains(&EntityType::Subdomain.key(path.subdomain_id)))
                .flat_map(|path| entities_of(path, StepKind::Hop))
                .collect(),
            paths,
            leads,
            places: HashMap::new(),
            spots: HashMap::new(),
            draft: Draft::default(),
        }
    }

    fn shows(&self, key: impl Into<EntityKey>) -> bool {
        self.shown.entities.contains(&key.into())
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

    fn request(&mut self, source: &str, target: &str, label: &str, problem: bool) {
        self.draft
            .connect(source, target, label, TopologyEdgeKind::Request, problem);
    }

    /// Draws a line between two things, from and to the nodes of each that belong together.
    fn connect(&mut self, source: EntityKey, target: EntityKey, label: &str, kind: TopologyEdgeKind, problem: bool) {
        let (sources, targets) = (self.spots_of(source).to_vec(), self.spots_of(target).to_vec());

        for (source, target) in pairs(&sources, &targets) {
            self.draft.connect(&source.node, &target.node, label, kind, problem);
        }
    }

    fn spots_of(&self, key: impl Into<EntityKey>) -> &[Spot] {
        self.spots.get(&key.into()).map_or(&[], Vec::as_slice)
    }

    fn add_dns(&mut self) {
        self.draft.add(TopologyItem {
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

        self.draft.add(TopologyItem {
            group: true,
            title: "DNS".to_owned(),
            subtitle: "Record".to_owned(),
            ..plain(DNS_GROUP.to_owned(), TopologyLayer::Dns, TopologyKind::Dns)
        });

        for (subdomain, record) in records {
            let id = dns_id(record.id);
            let node = self.node(id.clone(), TopologyLayer::Dns, TopologyKind::Dns, record.into());

            self.draft.add(TopologyItem {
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

            self.draft.add(TopologyItem {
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
                self.add_hop(hop, hop_id(hop.id), Some(id.clone()));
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
            .filter(|ip| match graph.internet_subscription(ip) {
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
                .edges_to(ip.into())
                .filter(|edge| edge.via == "target")
                .filter_map(|edge| self.graph.find::<DnsRecord>(edge.from.id))
                .any(|record| self.shows(record));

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

        self.draft.add(TopologyItem {
            parent_id,
            title: self.graph.label(ip.into()),
            subtitle: match ip.exposure {
                Some(Exposure::Internal) => "IP internal",
                Some(Exposure::Partner) => "IP partner",
                None if !is_public(&ip.address) => "IP internal",
                _ => "IP publik",
            }
            .to_owned(),
            mono: true,
            ..node
        });
    }

    fn add_servers(&mut self) {
        let graph = self.graph;
        let places = Places::new(graph);
        let servers: Vec<_> = graph
            .compute_nodes
            .iter()
            .filter(|server| self.shows(*server))
            .collect();
        let mut groups: BTreeMap<String, (Place, Vec<&ComputeNode>)> = BTreeMap::new();

        for server in &servers {
            let outermost = self.outermost(server);

            // This comes before every server, and isn't at a place of its own...
            if graph.is_edge_platform(outermost) {
                continue;
            }

            let place = match graph.hosts_of(outermost).first() {
                Some(node) if is_spread(graph, outermost) => places.place_of(self.outermost(node)),
                _ => places.place_of(outermost),
            };
            self.places.insert(server.id, place.id.clone());

            if outermost.id == server.id {
                let (_, members) = groups.entry(place.id.clone()).or_insert_with(|| (place, Vec::new()));
                members.push(server);
            }
        }

        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by(|(a, _), (b, _)| {
            (a.kind == TopologyKind::Cloud, &a.title, &a.detail).cmp(&(
                b.kind == TopologyKind::Cloud,
                &b.title,
                &b.detail,
            ))
        });

        for (place, members) in groups {
            let range = match place.kind {
                TopologyKind::Site => places.range_of(&members),
                _ => None,
            };
            self.add_place(place, range);
        }

        for server in servers {
            self.add_server(server);
        }
    }

    fn add_place(&mut self, place: Place, range: Option<String>) {
        let item = match place.entity {
            Some(entity) => self.node(place.id, TopologyLayer::Compute, place.kind, entity),
            None => plain(place.id, TopologyLayer::Compute, place.kind),
        };

        self.draft.add(TopologyItem {
            group: true,
            icon: icon_for(place.kind, &place.title),
            title: place.title,
            mono: range.is_some() || (place.is_range && place.detail.is_some()),
            subtitle: range.or(place.detail).unwrap_or_else(|| "Server".to_owned()),
            ..item
        });
    }

    fn add_server(&mut self, server: &ComputeNode) {
        let host = self.host_of(server).filter(|host| self.shows(*host));
        let tenants: Vec<EntityKey> = self
            .graph
            .relating(server, RelationType::RunsOn)
            .filter(|key| self.shows(*key))
            .collect();
        // To the machines that it runs on, a cluster is only a program...
        let has_guests = tenants
            .iter()
            .filter(|key| key.entity_type == EntityType::ComputeNode)
            .filter_map(|key| self.graph.find::<ComputeNode>(key.id))
            .any(|guest| guest.category != ComputeCategory::Cluster);
        let has_apps = tenants.iter().any(|key| key.entity_type == EntityType::Workload);
        let kind = kind_of(server, has_guests, has_apps);
        let layer = if self.graph.is_edge_platform(server) {
            TopologyLayer::Edge
        } else {
            TopologyLayer::Compute
        };
        let node = self.node(host_id(server.id), layer, kind, server.into());

        self.draft.add(TopologyItem {
            parent_id: host
                .map(|host| host_id(host.id))
                .or_else(|| self.places.get(&server.id).cloned()),
            group: true,
            title: server.name.clone(),
            subtitle: if is_spread(self.graph, server) {
                format!("Cluster di {} server", self.graph.hosts_of(server).len())
            } else {
                name_of(kind, server).to_owned()
            },
            icon: icon_for(kind, &self.hint_of(server)),
            ..node
        });
    }

    /// The machine that a server is on in the end, as far as it's on the map.
    fn outermost(&self, server: &'a ComputeNode) -> &'a ComputeNode {
        let hosts = std::iter::successors(Some(server), |server| {
            self.host_of(server).filter(|host| self.shows(*host))
        });

        hosts.last().unwrap_or(server)
    }

    /// The machine that hosts a server, unless they were recorded as hosting each other.
    fn host_of(&self, server: &ComputeNode) -> Option<&'a ComputeNode> {
        if is_spread(self.graph, server) {
            return None;
        }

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
            let mut servers: Vec<_> = self
                .shown_hosts(self.graph.hosts_of(hop))
                .into_iter()
                .map(Some)
                .collect();

            if servers.is_empty() {
                servers.push(None);
            }

            for server in servers {
                let spot = self.add_spot(hop.into(), &hop_id(hop.id), server);
                self.add_hop(hop, spot.node, server.map(|server| host_id(server.id)));
            }
        }
    }

    fn add_hop(&mut self, hop: &Hop, id: String, parent_id: Option<String>) {
        let (layer, kind) = match hop.category {
            HopCategory::Forwarding => (TopologyLayer::Nat, TopologyKind::Nat),
            HopCategory::Proxy if hop.is_edge() => (TopologyLayer::Edge, TopologyKind::Proxy),
            HopCategory::Proxy => (TopologyLayer::Proxy, TopologyKind::Proxy),
        };
        let subtitle = match hop.category {
            HopCategory::Forwarding => self.forwarded_ports(hop),
            HopCategory::Proxy if hop.is_edge() => None,
            HopCategory::Proxy => self.addresses_of(hop),
        };
        let hint = [
            hop.name.as_str(),
            hop.managed_by.as_deref().unwrap_or_default(),
            hop.config_location.as_deref().unwrap_or_default(),
            &hop.kind,
        ]
        .join(" ");
        let node = self.node(id, layer, kind, hop.into());

        self.draft.add(TopologyItem {
            parent_id,
            title: hop.name.clone(),
            mono: subtitle.is_some(),
            subtitle: subtitle.unwrap_or_else(|| {
                match hop.category {
                    HopCategory::Forwarding if hop.is_load_balancer() => "Load balancer",
                    HopCategory::Forwarding => "NAT",
                    HopCategory::Proxy if hop.is_edge() => "CDN & proxy",
                    HopCategory::Proxy if hop.is_tunnel() => "Tunnel",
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

        let name = if hop.is_load_balancer() { "Load balancer" } else { "NAT" };

        (!ports.is_empty()).then(|| format!("{name} {}", list(ports)))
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
            && !hop.is_edge()
            && self.dead_ends.contains(&hop.id)
            && self.rules_of(hop).all(|(_, rule)| rule.match_host.is_none())
    }

    fn add_certificates(&mut self) {
        let mut drawn = BTreeSet::new();

        for certificate in &self.graph.certificates {
            let Some(hop) = self
                .graph
                .find::<HopListener>(certificate.listener_id)
                .and_then(|listener| self.draft.item(&hop_id(listener.hop_id)))
                .filter(|_| certificate.lifecycle == Lifecycle::Active)
            else {
                continue;
            };
            let (hop, parent_id) = (hop.id.clone(), hop.parent_id.clone());
            let node = self.node(
                format!("cert-{}", certificate.id),
                TopologyLayer::Proxy,
                TopologyKind::Certificate,
                certificate.into(),
            );
            let title = self.graph.label(certificate.into());
            let subtitle = certificate.issuer.clone().unwrap_or_else(|| "Sertifikat".to_owned());

            // A hop often shows the same certificate at every address it listens on...
            if drawn.insert((hop, title.clone(), subtitle.clone(), node.problem)) {
                self.draft.add(TopologyItem {
                    parent_id,
                    title,
                    subtitle,
                    ..node
                });
            }
        }
    }

    fn add_apps(&mut self) {
        let graph = self.graph;
        let deployments: Vec<_> = graph.deployments.iter().filter(|it| self.shows(*it)).collect();

        for deployment in deployments {
            let Some(app) = graph.find::<App>(deployment.app_id) else {
                continue;
            };
            let mut workloads: Vec<_> = graph
                .workloads_of(deployment)
                .filter(|workload| self.shows(*workload))
                .collect();
            // The part that answers requests describes the app best...
            workloads
                .sort_by_key(|workload| (!workload.serves_requests(), workload.listen_port.is_none(), workload.id));

            if !workloads.is_empty() || self.has_calls(deployment) {
                self.add_app(app, deployment, &workloads);
            }
        }
    }

    fn has_calls(&self, deployment: &Deployment) -> bool {
        let mut calls = self
            .graph
            .related(deployment, RelationType::DependsOn)
            .chain(self.graph.relating(deployment, RelationType::DependsOn));

        calls.any(|key| self.shows(key) || self.shown.used.contains(&key))
    }

    /// Adds a node for a deployment on every server that a part of it runs on.
    fn add_app(&mut self, app: &App, deployment: &Deployment, workloads: &[&Workload]) {
        let mut parts: Vec<(Option<&ComputeNode>, &Workload)> = Vec::new();

        for workload in workloads {
            let hosts = self.shown_hosts(self.graph.hosts_of(*workload));

            if hosts.is_empty() {
                parts.push((None, workload));
            }

            parts.extend(hosts.into_iter().map(|host| (Some(host), *workload)));
        }

        let mut servers: Vec<_> = parts.iter().map(|(server, _)| *server).collect();
        let mut seen = HashSet::new();
        servers.retain(|server| seen.insert(server.map(|server| server.id)));

        let key = EntityKey::from(deployment);
        let scale = scale_of(workloads, &servers.iter().flatten().copied().collect::<Vec<_>>());
        let problem = self.has_problem(app)
            || self.troubled_hosts.contains(app.service_name.as_str())
            || self.graph.workloads_of(deployment).any(|part| self.has_problem(part));

        if servers.is_empty() {
            servers.push(None);
        }

        for server in servers {
            let spot = self.add_spot(key, &deploy_id(deployment.id), server);
            let is_here = |host: &Option<&ComputeNode>| host.map(|host| host.id) == server.map(|server| server.id);
            let here: Vec<_> = parts
                .iter()
                .filter(|(host, _)| is_here(host))
                .map(|(_, part)| *part)
                .collect();

            for workload in &here {
                self.spots.entry((*workload).into()).or_default().push(spot.clone());
            }

            let item = self.node(spot.node, TopologyLayer::App, TopologyKind::App, key);
            self.draft.add(TopologyItem {
                parent_id: server.map(|server| host_id(server.id)),
                scale: scale.clone(),
                problem: item.problem || problem,
                ..describe(app, here.first().copied(), item)
            });
        }
    }

    /// Registers another node of something. The first one has the plain ID, and others add their server to it.
    fn add_spot(&mut self, key: EntityKey, id: &str, server: Option<&ComputeNode>) -> Spot {
        let spots = self.spots.entry(key).or_default();
        let server = server.map(|server| server.id);
        let spot = Spot {
            node: match server {
                Some(server) if !spots.is_empty() => format!("{id}-{server}"),
                _ => id.to_owned(),
            },
            place: server.and_then(|server| self.places.get(&server).cloned()),
            server,
        };
        spots.push(spot.clone());

        spot
    }

    fn shown_hosts(&self, mut hosts: Vec<&'a ComputeNode>) -> Vec<&'a ComputeNode> {
        hosts.retain(|host| self.shows(*host));

        hosts
    }

    /// The data stores on their servers, with what is in them. Those that no server is known of are
    /// in a group of their own.
    fn add_stores(&mut self) {
        let graph = self.graph;
        let stores: Vec<_> = graph
            .data_stores
            .iter()
            .filter(|store| self.shown.used.contains(&(*store).into()))
            .map(|store| (store, self.shown_hosts(graph.hosts_of_store(store))))
            .collect();

        if stores.iter().any(|(_, hosts)| hosts.is_empty()) {
            self.draft.add(TopologyItem {
                group: true,
                title: "Data".to_owned(),
                subtitle: "Penyimpanan".to_owned(),
                ..plain(DATA_GROUP.to_owned(), TopologyLayer::Data, TopologyKind::Database)
            });
        }

        for (store, hosts) in stores {
            if hosts.is_empty() {
                self.add_store(store, None);
            }

            for host in hosts {
                self.add_store(store, Some(host));
            }
        }
    }

    fn add_store(&mut self, store: &DataStore, server: Option<&ComputeNode>) {
        let kind = match store.kind.as_str() {
            "redis" | "memcached" | "workers_kv" => TopologyKind::Cache,
            "object_storage" | "r2" => TopologyKind::Storage,
            _ => TopologyKind::Database,
        };
        let resources: Vec<_> = self
            .graph
            .data_resources
            .iter()
            .filter(|resource| resource.store_id == store.id && self.shown.used.contains(&(*resource).into()))
            .collect();
        let primary = self.graph.related(store, RelationType::ReplicaOf).next();
        let key = EntityKey::from(store);
        let spot = self.add_spot(key, &store_id(store.id), server);
        let id = spot.node.clone();

        self.draft.add(TopologyItem {
            parent_id: Some(server.map_or_else(|| DATA_GROUP.to_owned(), |server| host_id(server.id))),
            group: !resources.is_empty(),
            title: store.name.clone(),
            subtitle: primary.map_or_else(
                || self.graph.name_of_kind("data_store", &store.kind),
                |primary| format!("Replika {}", self.graph.label(primary)),
            ),
            icon: icon_for(kind, &store.kind),
            ..self.node(id.clone(), TopologyLayer::Data, kind, key)
        });

        for resource in resources {
            let key = EntityKey::from(resource);
            let spot = self.add_spot(key, &format!("data-{}-{}", key.entity_type.name(), key.id), server);
            let node = self.node(spot.node, TopologyLayer::Data, kind, key);

            self.draft.add(TopologyItem {
                parent_id: Some(id.clone()),
                title: resource.name.clone(),
                subtitle: self.graph.name_of_kind("data_resource", &resource.kind),
                icon: icon_for(kind, &store.kind),
                problem: node.problem || self.has_problem(store),
                ..node
            });
        }
    }

    fn add_services(&mut self) {
        let services: Vec<_> = self
            .graph
            .external_services
            .iter()
            .filter(|service| self.shown.used.contains(&(*service).into()))
            .collect();

        if services.is_empty() {
            return;
        }

        self.draft.add(TopologyItem {
            group: true,
            title: "Layanan luar".to_owned(),
            subtitle: "Layanan".to_owned(),
            ..plain(
                SERVICES_GROUP.to_owned(),
                TopologyLayer::External,
                TopologyKind::External,
            )
        });

        for service in services {
            let spot = self.add_spot(service.into(), &format!("external-{}", service.id), None);

            self.draft.add(TopologyItem {
                parent_id: Some(SERVICES_GROUP.to_owned()),
                title: service.name.clone(),
                subtitle: self.graph.name_of_kind("external_service", &service.kind),
                icon: icon_for(TopologyKind::External, &service.name),
                ..self.node(
                    spot.node,
                    TopologyLayer::External,
                    TopologyKind::External,
                    service.into(),
                )
            });
        }
    }

    /// The lines from the DNS records to the addresses, and on to what answers there. Requests that go
    /// through the edge of a provider get there first.
    fn add_requests(&mut self) {
        let graph = self.graph;

        for record in graph
            .dns_records
            .iter()
            .filter(|record| self.shows(*record))
            .collect::<Vec<_>>()
        {
            let host = graph.label(EntityType::Subdomain.key(record.subdomain_id));
            let edge = graph.edge_of(record, &host);
            let is_answered = edge.is_some_and(|edge| graph.answer_at(edge, &host).is_some());
            let leads: Vec<EntityKey> = match record.record_type.as_str() {
                _ if is_answered => Vec::new(),
                "CNAME" => self.leads.get(&record.subdomain_id).cloned().unwrap_or_default(),
                _ => graph
                    .edges_from(record.into())
                    .filter(|edge| edge.via == "target")
                    .map(|edge| edge.to)
                    .collect(),
            };
            let mut from = vec![dns_id(record.id)];
            let mut label = record.record_type.as_str();

            if let Some(edge) = edge {
                let spots = self
                    .spots_of(edge)
                    .iter()
                    .map(|spot| spot.node.clone())
                    .collect::<Vec<_>>();

                for spot in &spots {
                    self.request(&from[0], spot, label, false);
                }

                if !spots.is_empty() {
                    (from, label) = (spots, "");
                }
            }

            for lead in leads {
                let targets = match lead.entity_type {
                    EntityType::Ip => vec![ip_id(lead.id)],
                    _ => self.spots_of(lead).iter().map(|spot| spot.node.clone()).collect(),
                };

                for (from, target) in from
                    .iter()
                    .flat_map(|from| targets.iter().map(move |target| (from, target)))
                {
                    self.request(from, target, label, false);
                }
            }
        }

        for ip in self.graph.ips.iter().filter(|ip| !self.is_used(ip)).collect::<Vec<_>>() {
            if let Some(server) = self.graph.server_near(&ip.address, ip) {
                self.request(&ip_id(ip.id), &host_id(server.id), "", false);
            }
        }

        for listener in &self.graph.listeners {
            if let Some(ip) = listener.ip_id.filter(|_| listener.lifecycle == Lifecycle::Active) {
                for spot in self.spots_of(EntityType::Hop.key(listener.hop_id)).to_vec() {
                    self.request(&ip_id(ip), &spot.node, "", false);
                }
            }
        }
    }

    /// The lines that the rules of the hops draw to other hops and to the apps.
    fn add_routes(&mut self) {
        let mut forwards: BTreeMap<(u64, u64), (BTreeSet<u16>, bool)> = BTreeMap::new();
        let mut servers = forwards.clone();

        for hop in &self.graph.hops {
            for (listener, rule) in self.rules_of(hop) {
                let is_wrong = (rule.target_port.is_none() && rule.service().is_none()) || self.has_problem(rule);

                if let Some(target) = rule.target_hop_id.and_then(|id| self.graph.find::<Hop>(id)) {
                    let (ports, problem) = forwards.entry((hop.id, target.id)).or_default();
                    ports.extend(rule.target_port.or(listener.port));
                    *problem |= is_wrong || self.is_unknown_proxy(target);
                } else if let Some((server, port)) = self.server_behind(hop, rule) {
                    let (ports, problem) = servers.entry((hop.id, server.id)).or_default();
                    ports.extend(port.or(listener.port));
                    *problem |= self.has_problem(rule);
                }
            }
        }

        for ((from, to), (ports, problem)) in forwards {
            let (from, to) = (EntityType::Hop.key(from), EntityType::Hop.key(to));
            self.connect(from, to, &list(ports), TopologyEdgeKind::Request, problem);
        }

        for ((from, to), (ports, problem)) in servers {
            let ports = list(ports);

            for spot in self.spots_of(EntityType::Hop.key(from)).to_vec() {
                self.request(&spot.node, &host_id(to), &ports, problem);
            }
        }

        for (workload, routes) in self.routes_to_workloads() {
            let sources: Vec<_> = routes
                .iter()
                .flat_map(|(hop, ..)| self.spots_of(*hop).to_vec())
                .collect();
            let targets = self.spots_of(workload).to_vec();
            let pairs = pairs(&sources, &targets);

            for (hop, listener, rule) in routes {
                let from = self.address_of(listener);
                let to = rule
                    .target_port
                    .or(workload.listen_port)
                    .map(|port| port.to_string())
                    .or_else(|| workload.socket.clone());
                let label = if workload.is_at_edge() {
                    rule.match_path.clone().unwrap_or_default()
                } else {
                    from.into_iter().chain(to).collect::<Vec<_>>().join(" → ")
                };
                let is_wrong =
                    (rule.target_port.is_none() && self.graph.needs_port(workload)) || self.has_problem(rule);
                let own = self.spots_of(hop).to_vec();

                for (source, target) in pairs.iter().filter(|(source, _)| own.contains(source)) {
                    self.request(&source.node, &target.node, &label, is_wrong);
                }
            }
        }
    }

    /// The server that a router passes requests on to, as long as nothing on it is known to answer them.
    fn server_behind(&self, hop: &Hop, rule: &HopRule) -> Option<(&'a ComputeNode, Option<u16>)> {
        if hop.category != HopCategory::Forwarding || rule.target_workload_id.is_some() {
            return None;
        }

        let (host, port) = match Destination::of(rule.service()?) {
            Destination::Web { host, port } => (host, Some(port)),
            Destination::Other { host, port } => (host, port),
            Destination::Socket(_) | Destination::Itself => return None,
        };

        Some((self.graph.server_near(&host, hop)?, port))
    }

    fn routes_to_workloads(&self) -> Vec<(&'a Workload, Vec<Route<'a>>)> {
        let graph = self.graph;
        let mut routes: BTreeMap<u64, Vec<_>> = BTreeMap::new();

        for hop in &graph.hops {
            for (listener, rule) in self.rules_of(hop) {
                if let Some(workload) = rule.target_workload_id {
                    routes.entry(workload).or_default().push((hop, listener, rule));
                }
            }
        }

        routes
            .into_iter()
            .filter_map(|(workload, routes)| Some((graph.find(workload)?, routes)))
            .collect()
    }

    /// Dashed lines to the apps that a hostname should reach, although no rule leads there.
    fn add_unknown_routes(&mut self) {
        for path in self.paths.clone() {
            let Some(workload) = path.workload_id.filter(|_| path.has(StepNote::RouteUnknown)) else {
                continue;
            };
            let hop = entities_of(path, StepKind::Hop).last();
            // The server comes after the edge of a provider, even when nothing on it is known...
            let Some(hop) = hop.filter(|hop| !self.graph.find::<Hop>(*hop).is_some_and(Hop::is_edge)) else {
                continue;
            };
            let (hop, workload) = (EntityType::Hop.key(hop), EntityType::Workload.key(workload));
            let is_between = |edge: &TopologyEdge, sources: &[Spot], targets: &[Spot]| {
                sources.iter().any(|source| source.node == edge.source)
                    && targets.iter().any(|target| target.node == edge.target)
            };
            let is_known = self
                .draft
                .model
                .edges
                .iter()
                .any(|edge| is_between(edge, self.spots_of(hop), self.spots_of(workload)));

            if !is_known {
                self.connect(hop, workload, "rute ?", TopologyEdgeKind::Dependency, true);
            }
        }
    }

    /// The lines from the apps to the data they use, and to the apps and services they call.
    fn add_calls(&mut self) {
        let graph = self.graph;

        for workload in graph
            .workloads
            .iter()
            .filter(|workload| self.shows(*workload))
            .collect::<Vec<_>>()
        {
            for data in graph.data_of(workload) {
                self.connect(
                    workload.into(),
                    data,
                    "memakai data",
                    TopologyEdgeKind::Dependency,
                    false,
                );
            }
        }

        for deployment in graph
            .deployments
            .iter()
            .filter(|it| self.shows(*it))
            .collect::<Vec<_>>()
        {
            for target in graph.related(deployment, RelationType::DependsOn) {
                let (label, kind) = match target.entity_type {
                    EntityType::ExternalService => ("memakai layanan", TopologyEdgeKind::Dependency),
                    _ => ("memanggil", TopologyEdgeKind::Request),
                };

                self.connect(deployment.into(), target, label, kind, false);
            }
        }
    }

    fn add_replication(&mut self) {
        for store in &self.graph.data_stores {
            for primary in self.graph.related(store, RelationType::ReplicaOf) {
                self.connect(primary, store.into(), "replikasi", TopologyEdgeKind::Dependency, false);
            }
        }
    }

    fn finish(self) -> TopologyModel {
        let mut model = self.draft.model;
        let ids: HashSet<String> = model.items.iter().map(|item| item.id.clone()).collect();

        for item in &mut model.items {
            item.parent_id = item.parent_id.take().filter(|parent| ids.contains(parent));
        }

        model
            .edges
            .retain(|edge| ids.contains(&edge.source) && ids.contains(&edge.target));

        count_items(&mut model, |item| item.group);

        model
    }
}

/// Puts on some of the groups how many items they hold.
pub(super) fn count_items(model: &mut TopologyModel, is_meant: impl Fn(&TopologyItem) -> bool) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    // What a server has to do with requests on their way isn't counted, only what it runs...
    let is_counted = |item: &&TopologyItem| match item.kind {
        TopologyKind::Proxy | TopologyKind::Certificate => false,
        TopologyKind::Nat => item
            .parent_id
            .as_ref()
            .is_some_and(|parent| parent.starts_with(ISP_GROUP)),
        _ => true,
    };

    for parent in model
        .items
        .iter()
        .filter(is_counted)
        .filter_map(|item| item.parent_id.clone())
    {
        *counts.entry(parent).or_default() += 1;
    }

    for item in model.items.iter_mut().filter(|item| is_meant(item)) {
        item.count = Some(counts.get(&item.id).copied().unwrap_or_default());
    }
}

/// The nodes of two things to draw lines between. Copies on the same server belong together, then
/// those at the same place. No copy is left without a line.
fn pairs<'s>(sources: &'s [Spot], targets: &'s [Spot]) -> Vec<(&'s Spot, &'s Spot)> {
    let distance = |source: &Spot, target: &Spot| {
        if source.server.is_some() && source.server == target.server {
            0
        } else if source.place.is_some() && source.place == target.place {
            1
        } else {
            2
        }
    };
    let mut pairs: Vec<(&Spot, &Spot)> = Vec::new();

    for source in sources {
        let nearest = targets.iter().map(|target| distance(source, target)).min();
        let around = targets
            .iter()
            .filter(|target| Some(distance(source, target)) == nearest);
        pairs.extend(around.map(|target| (source, target)));
    }

    for target in targets {
        if pairs.iter().all(|(_, other)| other != &target) {
            let nearest = sources.iter().map(|source| distance(source, target)).min();
            let around = sources
                .iter()
                .filter(|source| Some(distance(source, target)) == nearest);
            pairs.extend(around.map(|source| (source, target)));
        }
    }

    pairs
}

fn describe(app: &App, workload: Option<&Workload>, node: TopologyItem) -> TopologyItem {
    let address = workload.and_then(|workload| address(workload.listen_address.as_deref(), workload.listen_port));
    let runtime = workload.map_or("", |workload| &workload.runtime_kind);
    let hint = [app.framework_kind.as_deref().unwrap_or_default(), runtime].join(" ");
    let runtime = match runtime {
        "cloudflare_worker" => "Worker",
        "cloudflare_pages" => "Pages",
        runtime => runtime,
    };

    TopologyItem {
        title: if app.service_name.is_empty() {
            app.slug.clone()
        } else {
            app.service_name.clone()
        },
        mono: address.is_some(),
        subtitle: address.unwrap_or_else(|| runtime.to_owned()),
        icon: icon_for(TopologyKind::App, &hint),
        ..node
    }
}

/// How many copies of an app run and where, such as `×60 (20–200) di 2 cluster`.
fn scale_of(workloads: &[&Workload], hosts: &[&ComputeNode]) -> Option<String> {
    let sum = |counts: Vec<u32>| (!counts.is_empty()).then(|| counts.iter().sum::<u32>());
    let is_scaled = |workload: &&&Workload| workload.min_instances.is_some() || workload.max_instances.is_some();
    let has_range = workloads.iter().any(|workload| is_scaled(&workload));

    let count = sum(workloads
        .iter()
        .filter_map(|workload| workload.instance_count)
        .collect());
    let fewest = sum(workloads
        .iter()
        .filter_map(|workload| workload.fewest_instances())
        .collect());
    let most = sum(workloads
        .iter()
        .filter_map(|workload| workload.max_instances.or(workload.instance_count))
        .collect());
    let range = match (fewest, most) {
        _ if !has_range => None,
        (Some(fewest), Some(most)) => Some(format!("{fewest}–{most}")),
        (Some(fewest), None) => Some(format!("min. {fewest}")),
        (None, Some(most)) => Some(format!("maks. {most}")),
        (None, None) => None,
    };
    let instances = match (count, range) {
        (Some(count), Some(range)) => Some(format!("×{count} ({range})")),
        (Some(count), None) => Some(format!("×{count}")),
        (None, range) => range.map(|range| format!("×{range}")),
    };
    let spread = (hosts.len() > 1).then(|| {
        let kind = match hosts.iter().filter(|host| host.is_machine()).count() {
            0 => "cluster",
            machines if machines == hosts.len() => "server",
            _ => "tempat",
        };

        format!("di {} {kind}", hosts.len())
    });

    let parts: Vec<_> = instances.into_iter().chain(spread).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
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
        scale: None,
        count: None,
        problem: false,
        project: NO_PROJECT.to_owned(),
        entity_type: None,
        entity_id: None,
    }
}

pub fn entities_of(path: &Path, kind: StepKind) -> impl Iterator<Item = u64> {
    path.steps
        .iter()
        .filter(move |step| step.kind == kind)
        .filter_map(|step| Some(step.entity?.id))
}

/// Whether a cluster runs on several machines, so that it isn't inside any of them.
fn is_spread(graph: &Graph, server: &ComputeNode) -> bool {
    server.category == ComputeCategory::Cluster && graph.hosts_of(server).len() > 1
}

fn kind_of(server: &ComputeNode, has_guests: bool, has_apps: bool) -> TopologyKind {
    match server.category {
        ComputeCategory::Cluster => return TopologyKind::Cluster,
        ComputeCategory::ManagedPlatform => return TopologyKind::Platform,
        ComputeCategory::Host => {}
    }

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
        (TopologyKind::Cluster, _) => "Cluster",
        (TopologyKind::Platform, _) => "Platform",
        (TopologyKind::Hypervisor, _) => "Hypervisor",
        (_, Some(HostType::ContainerHost)) => "Host container",
        (_, Some(HostType::Vps)) => "VPS",
        (_, Some(HostType::CloudInstance)) => "Server cloud",
        (_, Some(HostType::BareMetal)) => "Server fisik",
        (TopologyKind::Vm, _) | (_, Some(HostType::Vm)) => "VM",
        _ => "Host",
    }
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
