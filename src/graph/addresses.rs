use std::collections::BTreeSet;

use crate::graph::Graph;
use crate::models::{ComputeNode, EntityKey, EntityType, HopListener, Ip, Lifecycle, Project};
use crate::sources::is_public;

impl Graph {
    /// The recorded address that `near` means. A public address is the same everywhere. A private one
    /// that is recorded more than once is the one in a network of `near`, or else at its client, and stays
    /// open when that doesn't settle it. It's never the private address of another client.
    pub fn ip_at(&self, address: &str, near: impl Into<EntityKey>) -> Option<&Ip> {
        let near = near.into();
        let mut found: Vec<&Ip> = self.ips_at(address, near).collect();

        if found.len() > 1 {
            let networks = self.networks_near(near);
            narrow(&mut found, |ip| ip.network_id.is_some_and(|id| networks.contains(&id)));
        }

        if found.len() > 1 {
            let clients = self.clients_of(near);
            narrow(&mut found, |ip| !self.clients_of(*ip).is_disjoint(&clients));
        }

        match found[..] {
            [ip] => Some(ip),
            _ => None,
        }
    }

    /// The recorded addresses that `near` could mean, leaving out the private ones of other clients.
    pub fn ips_at(&self, address: &str, near: impl Into<EntityKey>) -> impl Iterator<Item = &Ip> {
        let near = near.into();

        self.ips
            .iter()
            .filter(move |ip| ip.address == address && (is_public(address) || !self.are_apart(near, (*ip).into())))
    }

    /// The server that `near` means by an address: its own when it has that address, the only one when the
    /// address is public, and otherwise the only one at its client.
    pub fn server_near(&self, address: &str, near: impl Into<EntityKey>) -> Option<&ComputeNode> {
        let near = near.into();
        let own = self
            .find::<ComputeNode>(near.id)
            .filter(|_| near.entity_type == EntityType::ComputeNode);

        if let Some(server) = own
            .into_iter()
            .chain(self.servers_of(near))
            .find(|server| self.has_address(server, address))
        {
            return Some(server);
        }

        if is_public(address) {
            return self.server_at(address);
        }

        let mut found: Vec<&ComputeNode> = self
            .compute_nodes
            .iter()
            .filter(|server| self.has_address(server, address) && !self.are_apart(near, (*server).into()))
            .collect();
        let clients = self.clients_of(near);
        narrow(&mut found, |server| !self.clients_of(*server).is_disjoint(&clients));
        narrow(&mut found, |server| server.lifecycle != Lifecycle::Decommissioned);

        match found[..] {
            [server] => Some(server),
            _ => None,
        }
    }

    /// The clients that an entity is for, through its projects.
    pub fn clients_of(&self, key: impl Into<EntityKey>) -> BTreeSet<u64> {
        self.effective_projects(key)
            .ids
            .iter()
            .filter_map(|&id| self.find::<Project>(id))
            .map(|project| project.client_id)
            .collect()
    }

    /// Whether both are known to be for clients, but not for the same one.
    fn are_apart(&self, one: EntityKey, other: EntityKey) -> bool {
        let (one, other) = (self.clients_of(one), self.clients_of(other));

        !one.is_empty() && !other.is_empty() && one.is_disjoint(&other)
    }

    /// The networks that an entity has an address in, itself or through what it runs or listens on.
    fn networks_near(&self, key: EntityKey) -> BTreeSet<u64> {
        let listeners: Vec<&HopListener> = match key.entity_type {
            EntityType::HopListener => self.find::<HopListener>(key.id).into_iter().collect(),
            EntityType::Hop => self
                .listeners
                .iter()
                .filter(|listener| listener.hop_id == key.id)
                .collect(),
            _ => Vec::new(),
        };
        let ips = listeners.iter().filter_map(|listener| listener.ip_id);

        ips.chain((key.entity_type == EntityType::Ip).then_some(key.id))
            .filter_map(|id| self.find::<Ip>(id)?.network_id)
            .collect()
    }
}

/// Keeps what matches, unless nothing does.
fn narrow<T>(found: &mut Vec<T>, keep: impl Fn(&T) -> bool) {
    if found.iter().any(&keep) {
        found.retain(keep);
    }
}
