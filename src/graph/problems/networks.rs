use std::collections::BTreeSet;

use super::{Findings, ProblemCode, Severity};
use crate::models::{EntityKey, Lifecycle, Network, Project};
use crate::sources::is_public;
use crate::support::cidr::Cidr;

impl Findings<'_> {
    /// Networks with the same range, where an address can't tell which of them it's in. That matters for a
    /// public range, which exists once on the internet, and for the private ranges of one client. The same
    /// private range at two clients is no conflict, and a smaller network inside a larger one is how a range
    /// is usually split up...
    pub(super) fn check_overlaps(&mut self) {
        let graph = self.graph;
        let networks: Vec<(&Network, Cidr)> = graph
            .networks
            .iter()
            .filter(|network| network.lifecycle != Lifecycle::Decommissioned)
            .filter_map(|network| Some((network, network.cidr.as_deref()?.parse().ok()?)))
            .collect();

        for (index, &(network, range)) in networks.iter().enumerate() {
            let Some(&(other, _)) = networks[..index]
                .iter()
                .find(|&&(other, other_range)| range.is_same_range(other_range) && self.clash(network, other))
            else {
                continue;
            };
            let other = graph.label(other.into());

            self.add(Severity::Warning, ProblemCode::NetworkOverlap, network)
                .with("other", other)
                .with("cidr", network.cidr.clone());
        }
    }

    fn clash(&self, network: &Network, other: &Network) -> bool {
        let address = network.cidr.as_deref().and_then(|cidr| cidr.split('/').next());

        address.is_some_and(is_public) || !self.clients_of(network).is_disjoint(&self.clients_of(other))
    }

    fn clients_of(&self, network: &Network) -> BTreeSet<u64> {
        self.graph
            .effective_projects(EntityKey::from(network))
            .ids
            .iter()
            .filter_map(|&id| self.graph.find::<Project>(id))
            .map(|project| project.client_id)
            .collect()
    }
}
