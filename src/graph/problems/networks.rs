use std::collections::BTreeSet;

use super::{Findings, ProblemCode, Severity};
use crate::graph::Said;
use crate::models::{EntityKey, Lifecycle, Network, Project, address_scope};
use crate::sources::is_public;
use crate::support::cidr::Cidr;

/// A network with its range and the clients it's for.
type Owned<'a> = (&'a Network, Cidr, BTreeSet<u64>);

impl Findings<'_> {
    /// Networks whose ranges collide. A public range exists once on the internet, so two clients can't both
    /// have a part of it. Otherwise only the same range at one owner collides, where an address can't tell
    /// which network it's in, and having no client counts as one owner. A smaller network inside a larger one
    /// of the same owner is how a range is usually split up...
    pub(super) fn check_overlaps(&mut self) {
        let graph = self.graph;
        let networks: Vec<Owned> = graph
            .networks
            .iter()
            .filter(|network| network.lifecycle != Lifecycle::Decommissioned)
            .filter_map(|network| {
                let range = network.cidr.as_deref()?.parse().ok()?;

                Some((network, range, graph.clients_of(network)))
            })
            .collect();

        for (index, one) in networks.iter().enumerate() {
            let Some((other, ..)) = networks[..index].iter().find(|other| clash(one, other)) else {
                continue;
            };
            let network = one.0;

            self.add(Severity::Warning, ProblemCode::NetworkOverlap, network)
                .with("other", Said::label(graph, *other))
                .own("cidr", network.cidr.clone())
                .naming([(*other).into()]);
        }
    }
}

impl Findings<'_> {
    /// Addresses that are open because another one of the same value is already where they belong, which is the
    /// one that a record or a router means. Nothing tells the two apart until one gets another network or client.
    pub(super) fn check_open_addresses(&mut self) {
        let graph = self.graph;

        for ip in graph.ips.iter().filter(|ip| ip.client_scope.is_none()) {
            let client = graph
                .direct_projects(ip)
                .iter()
                .filter_map(|&id| graph.find::<Project>(id))
                .map(|project| project.client_id)
                .min();
            let place = address_scope(&ip.address, ip.network_id, client);
            let holder = graph.ips.iter().find(|other| {
                other.address == ip.address && (other.network_scope, other.client_scope) == (place.0, Some(place.1))
            });

            self.add(Severity::Warning, ProblemCode::IpUsedTwice, ip)
                .with("other", Said::name(graph, holder.map(EntityKey::from)))
                .naming(holder.map(EntityKey::from));
        }
    }
}

fn clash((network, range, clients): &Owned, (_, other_range, others): &Owned) -> bool {
    let is_same = range.is_same_range(*other_range);
    let address = network.cidr.as_deref().and_then(|cidr| cidr.split('/').next());

    if address.is_some_and(is_public) {
        let are_different_clients = !clients.is_empty() && !others.is_empty() && clients.is_disjoint(others);

        return is_same || are_different_clients && range.overlaps(*other_range);
    }

    let is_same_owner = !clients.is_disjoint(others) || clients.is_empty() && others.is_empty();

    is_same && is_same_owner
}
