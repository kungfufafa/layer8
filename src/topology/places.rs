use std::collections::{BTreeSet, HashSet};
use std::net::{IpAddr, Ipv4Addr};

use crate::graph::Graph;
use crate::models::{
    ComputeNode, EntityKey, EntityType, Exposure, HostType, Ip, Network, Ownership, Provider, RelationType, Workload,
};
use crate::support::cidr::Cidr;
use crate::topology::{CLOUD_GROUP, LAN_GROUP, TopologyKind};

/// Where servers are: in a region of a provider, at a site of their own, or in a network.
#[derive(Clone)]
pub(super) struct Place {
    pub id: String,
    pub kind: TopologyKind,
    pub title: String,
    /// The region, or the range of addresses if the servers share one.
    pub detail: Option<String>,
    pub is_range: bool,
    pub entity: Option<EntityKey>,
}

pub(super) struct Places<'a> {
    graph: &'a Graph,
    /// The networks that aren't public.
    networks: Vec<(&'a Network, Option<Cidr>)>,
}

impl<'a> Places<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        let is_public = |network: &Network| {
            let mut ips = graph
                .ips
                .iter()
                .filter(|ip| ip.network_id == Some(network.id))
                .peekable();

            ips.peek().is_some() && ips.all(|ip| ip.exposure == Some(Exposure::Public))
        };
        let networks = graph
            .networks
            .iter()
            .filter(|network| !graph.is_decommissioned((*network).into()) && !is_public(network))
            .map(|network| (network, network.cidr.as_deref().and_then(|cidr| cidr.parse().ok())))
            .collect();

        Self { graph, networks }
    }

    /// Where a server is that isn't hosted by another one.
    pub fn place_of(&self, server: &ComputeNode) -> Place {
        let provider = server.provider_id.and_then(|id| self.graph.find::<Provider>(id));
        let location = filled(server.location.as_deref());

        if is_rented(server) {
            let region = location.map(without_zone);

            return provider.map_or_else(|| cloud(region), |provider| region_of(provider, region));
        }

        if let Some(site) = filled(server.site.as_deref()).or(location) {
            return Place {
                id: format!("group-site-{}", slug(site)),
                kind: TopologyKind::Site,
                title: site.to_owned(),
                detail: None,
                is_range: false,
                entity: None,
            };
        }

        self.shared_network(&self.networks_of(server))
            .or_else(|| self.only_network())
            .map_or_else(|| self.unknown_network(), network_of)
    }

    /// The range that all the servers at a place have their addresses in.
    pub fn range_of(&self, servers: &[&ComputeNode]) -> Option<String> {
        let networks = servers.iter().flat_map(|server| self.networks_of(server)).collect();

        self.shared_network(&networks)?.cidr.clone()
    }

    fn shared_network(&self, networks: &BTreeSet<u64>) -> Option<&'a Network> {
        let [network] = networks.iter().collect::<Vec<_>>()[..] else {
            return None;
        };

        self.graph.find(*network)
    }

    fn only_network(&self) -> Option<&'a Network> {
        match self.networks[..] {
            [(network, _)] => Some(network),
            _ => None,
        }
    }

    fn unknown_network(&self) -> Place {
        let range = internal_range(self.graph).filter(|_| self.networks.is_empty());

        Place {
            id: LAN_GROUP.to_owned(),
            kind: TopologyKind::Lan,
            title: "LAN".to_owned(),
            is_range: range.is_some(),
            detail: range,
            entity: None,
        }
    }

    /// The networks that a server has an address in, itself or through what runs on it.
    fn networks_of(&self, server: &ComputeNode) -> BTreeSet<u64> {
        let mut networks = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut waiting = vec![EntityKey::from(server)];

        while let Some(key) = waiting.pop() {
            if !seen.insert(key) || self.graph.is_decommissioned(key) {
                continue;
            }

            networks.extend(
                self.addresses_of(key)
                    .iter()
                    .filter_map(|address| self.network_at(address)),
            );
            waiting.extend(self.graph.relating(key, RelationType::RunsOn));
        }

        networks
    }

    fn addresses_of(&self, key: EntityKey) -> Vec<&'a str> {
        let graph = self.graph;

        match key.entity_type {
            EntityType::Hop => graph
                .listeners
                .iter()
                .filter(|listener| listener.hop_id == key.id)
                .filter_map(|listener| graph.find::<Ip>(listener.ip_id?))
                .map(|ip| ip.address.as_str())
                .collect(),
            EntityType::Workload => graph
                .find::<Workload>(key.id)
                .and_then(|workload| workload.listen_address.as_deref())
                .into_iter()
                .collect(),
            EntityType::ComputeNode => graph
                .find::<ComputeNode>(key.id)
                .and_then(|server| graph.specs(server))
                .map(|known| known.specs.addresses.iter().map(String::as_str).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The network an address is recorded in, or else the only one with a range that contains it.
    fn network_at(&self, address: &str) -> Option<u64> {
        let recorded = self
            .graph
            .ips
            .iter()
            .find(|ip| ip.address == address)
            .and_then(|ip| ip.network_id);

        if recorded.is_some() {
            return recorded.filter(|id| self.networks.iter().any(|(network, _)| network.id == *id));
        }

        let address: IpAddr = address.parse().ok()?;
        let mut around = self
            .networks
            .iter()
            .filter(|(_, range)| range.is_some_and(|range| range.contains(address)))
            .map(|(network, _)| network.id);
        let network = around.next();

        network.filter(|_| around.next().is_none())
    }
}

/// Whether a server is at a provider rather than at a place of one's own.
fn is_rented(server: &ComputeNode) -> bool {
    if matches!(server.host_type, Some(HostType::Vps | HostType::CloudInstance)) {
        return true;
    }

    let is_at_provider = !server.is_machine()
        || server.ownership == Some(Ownership::Paid)
        || filled(server.location.as_deref()).is_some();

    server.provider_id.is_some()
        && server.ownership != Some(Ownership::SelfOwned)
        && filled(server.site.as_deref()).is_none()
        && is_at_provider
}

fn region_of(provider: &Provider, region: Option<&str>) -> Place {
    Place {
        id: region.map_or_else(
            || format!("group-provider-{}", provider.id),
            |region| format!("group-provider-{}-{}", provider.id, slug(region)),
        ),
        kind: TopologyKind::Cloud,
        title: provider.name.clone(),
        detail: region.map(str::to_owned),
        is_range: false,
        entity: Some(provider.into()),
    }
}

fn cloud(region: Option<&str>) -> Place {
    Place {
        id: region.map_or_else(
            || CLOUD_GROUP.to_owned(),
            |region| format!("{CLOUD_GROUP}-{}", slug(region)),
        ),
        kind: TopologyKind::Cloud,
        title: "Cloud / VPS".to_owned(),
        detail: region.map(str::to_owned),
        is_range: false,
        entity: None,
    }
}

fn network_of(network: &Network) -> Place {
    Place {
        id: format!("group-network-{}", network.id),
        kind: TopologyKind::Lan,
        title: network.name.clone(),
        detail: network.cidr.clone(),
        is_range: true,
        entity: Some(network.into()),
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

fn filled(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// The region that a zone such as `ap-southeast-1a` or `asia-southeast2-a` is part of.
fn without_zone(location: &str) -> &str {
    let region = location
        .strip_suffix(|zone: char| zone.is_ascii_lowercase())
        .map(|rest| rest.strip_suffix('-').unwrap_or(rest))
        .filter(|rest| rest.contains('-') && !rest.contains(' ') && rest.ends_with(|last: char| last.is_ascii_digit()));

    region.unwrap_or(location)
}

/// The same name for places that were only written down differently, such as "DC 1" and "dc-1".
fn slug(name: &str) -> String {
    let words: Vec<_> = name
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();

    words.join("-")
}
