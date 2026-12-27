//! Compares the apps that a panel runs, on every server that it does so.

use serde_json::json;

use super::edge::is_in_use;
use super::{Comparing, ComparingServer, DifferenceOrigin, Fix, is_same_store, same_optional_host};
use crate::graph::{Graph, Said};
use crate::models::{
    ComputeCategory, ComputeNode, EntityType, HopListener, Lifecycle, LinkedAccount, RelationType, Source,
};
use crate::sources::{ObservedHost, ObservedNode, ServerDiscovery, is_public};

impl<'a> Comparing<'a> {
    pub(super) fn compare_hosts(&mut self, hosts: &[ObservedHost]) {
        for host in hosts {
            match self.graph.server_of_panel(self.account, host) {
                Some(server) => self.compare_panel_server(host, server, hosts),
                None => {
                    let name = name_of(self.account, host);
                    let address = host.public_address().or(host.address.as_ref());

                    self.missing(
                        EntityType::ComputeNode,
                        &name,
                        Said::read(json!(address)),
                        Fix::AddPanelServer {
                            reference: host.reference.clone(),
                            name: name.clone(),
                            address: address.cloned(),
                            is_cluster: host.nodes.is_some(),
                        },
                    );
                }
            }
        }
    }

    fn compare_panel_server(&mut self, host: &ObservedHost, server: &'a ComputeNode, hosts: &[ObservedHost]) {
        self.recognized.insert(server.into());
        self.compare_nodes(host.nodes.iter().flatten(), server);

        let origin = DifferenceOrigin::Account(self.account.id);
        let mut comparing = ComparingServer::new(self.graph, server, Some(self.account), origin);
        let entrances = if host.entrances.is_empty() {
            let known = server.recorded_public_ip().map(str::to_owned);

            known.or(host.address.clone()).into_iter().collect()
        } else {
            host.entrances.clone()
        };
        comparing.compare(&self.untold_on(server, &host.found), &entrances);

        // A panel can have the same server twice, such as with and without an agent...
        let mut found = ServerDiscovery::default();
        for other in hosts {
            let is_same = self.graph.server_of_panel(self.account, other).map(|other| other.id) == Some(server.id);

            if is_same {
                found.workloads.extend(other.found.workloads.iter().cloned());
                found.stores.extend(other.found.stores.iter().cloned());
                found.proxies.extend(other.found.proxies.iter().cloned());
            }
        }
        comparing.find_gone_workloads(&found.workloads);
        comparing.find_gone_in_panel(&found);

        self.differences.extend(comparing.differences);
        self.recognized.extend(comparing.recognized);
        self.reports.extend(comparing.reports);
    }

    /// Compares which servers a cluster consists of, as far as those are in the inventory.
    fn compare_nodes<'b>(&mut self, nodes: impl Iterator<Item = &'b ObservedNode>, cluster: &ComputeNode) {
        for node in nodes {
            let known = self.graph.compute_nodes.iter().find(|known| {
                known.lifecycle != Lifecycle::Decommissioned
                    && known.id != cluster.id
                    && (node
                        .addresses
                        .iter()
                        .any(|address| self.graph.has_address(known, address))
                        || known.name.eq_ignore_ascii_case(&node.name))
            });

            if let Some(known) = known
                && !self
                    .graph
                    .related(cluster, RelationType::RunsOn)
                    .any(|on| on == known.into())
            {
                self.field(
                    cluster,
                    RelationType::RunsOn.name(),
                    Said::nothing(),
                    Said::label(self.graph, known),
                    Fix::AddHost(known.into()),
                );
            }
        }
    }

    /// Leaves out what something else already tells about a server. Two sources that see things a little
    /// differently would keep correcting each other.
    fn untold_on(&self, server: &ComputeNode, found: &ServerDiscovery) -> ServerDiscovery {
        if self.is_told_by_other_panel(server) {
            return ServerDiscovery::default();
        }

        let mut untold = found.clone();
        let Some(connection) = self.graph.connection(server) else {
            return untold;
        };
        let told = &connection.discovery;

        // The server itself knows better which port leads where...
        if !told.proxies.is_empty() {
            untold.proxies.clear();
            untold.workloads.retain(|workload| {
                let mut rules = found.proxies.iter().flat_map(|proxy| &proxy.rules);

                !rules.any(|rule| rule.target_service.as_ref() == Some(&workload.service_name))
            });
        }
        if !told.stores.is_empty() {
            untold.stores.clear();
        }

        untold
    }

    /// Portainer comes after the others, because it also sees the containers that those made.
    fn is_told_by_other_panel(&self, server: &ComputeNode) -> bool {
        let rank = |account: &LinkedAccount| (account.source == Source::Portainer, account.id);
        let before = self
            .graph
            .accounts
            .iter()
            .filter(|other| rank(other) < rank(self.account));

        before
            .flat_map(|other| other.observation.hosts.iter().map(move |host| (other, host)))
            .filter(|(_, host)| !host.found.workloads.is_empty() || !host.found.stores.is_empty())
            .filter_map(|(other, host)| self.graph.server_of_panel(other, host))
            .any(|told| told.id == server.id)
    }
}

impl ComparingServer<'_> {
    fn find_gone_in_panel(&mut self, found: &ServerDiscovery) {
        let graph = self.graph;

        for store in &graph.data_stores {
            let is_there = found.stores.iter().any(|observed| is_same_store(store, observed));

            if is_in_use(store.lifecycle)
                && graph.was_added_by(self.panel, &store.attributes)
                && self.is_on_server(store)
                && !is_there
            {
                self.gone(store, Said::of(store, store.name.as_str()), Fix::Decommission);
            }
        }

        for rule in &graph.rules {
            let Some(listener) = graph.find::<HopListener>(rule.listener_id) else {
                continue;
            };
            let mut hosts = graph.related(EntityType::Hop.key(listener.hop_id), RelationType::RunsOn);
            let mut rules = found.proxies.iter().flat_map(|proxy| &proxy.rules);

            if is_in_use(rule.lifecycle)
                && graph.was_added_by(self.panel, &rule.attributes)
                && hosts.any(|host| host == self.server.into())
                && !rules.any(|observed| {
                    listener.port == Some(observed.listener_port)
                        && rule.match_path == observed.match_path
                        && same_optional_host(rule.match_host.as_deref(), observed.match_host.as_deref())
                })
            {
                self.gone(rule, Said::of(rule, json!(rule.target_port)), Fix::Decommission);
            }
        }
    }
}

impl Graph {
    /// Finds the server that a panel runs apps on, preferably by its address, because names are easily
    /// the same.
    fn server_of_panel(&self, account: &LinkedAccount, host: &ObservedHost) -> Option<&ComputeNode> {
        let is_cluster = host.nodes.is_some();
        let name = name_of(account, host);
        let mut servers = self.compute_nodes.iter().filter(|server| {
            server.lifecycle != Lifecycle::Decommissioned
                && server.category != ComputeCategory::ManagedPlatform
                && (server.category == ComputeCategory::Cluster) == is_cluster
        });
        // The addresses of a cluster can also be the ones of what is in front of it...
        let mut addresses = host.address.iter().chain(&host.entrances).filter(|_| !is_cluster);

        servers
            .clone()
            .find(|server| {
                server.attributes["account_id"] == account.id && server.attributes["panel_ref"] == host.reference
            })
            .or_else(|| addresses.find_map(|address| servers.clone().find(|server| self.has_address(server, address))))
            .or_else(|| {
                let is_elsewhere = |server: &ComputeNode| {
                    let address = host.public_address();

                    address.is_some() && server.recorded_public_ip().is_some_and(is_public)
                };

                servers.find(|server| server.name.eq_ignore_ascii_case(&name) && !is_elsewhere(server))
            })
    }
}

impl ObservedHost {
    fn public_address(&self) -> Option<&String> {
        let is_cluster = self.nodes.is_some();

        self.address
            .iter()
            .chain(self.entrances.iter().filter(|_| !is_cluster))
            .find(|address| is_public(address))
    }
}

/// A cluster doesn't know what it's called, unlike the person who linked it.
fn name_of(account: &LinkedAccount, host: &ObservedHost) -> String {
    if host.nodes.is_some() {
        account.name.clone()
    } else {
        host.name.to_lowercase()
    }
}
