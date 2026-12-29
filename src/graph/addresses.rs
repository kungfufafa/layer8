use std::collections::BTreeSet;

use crate::graph::Graph;
use crate::models::{ComputeNode, EntityKey, EntityType, HopListener, Ip, Project};
use crate::sources::is_public;

impl Graph {
    /// The recorded address that `near` means. One that is recorded once is that one, whoever it's for. Of
    /// several, the one in a network of `near` counts, or else the nearest one, and it stays open when that
    /// doesn't settle it.
    pub fn ip_at(&self, address: &str, near: impl Into<EntityKey>) -> Option<&Ip> {
        let near = near.into();
        let mut found: Vec<&Ip> = self.ips_at(address).collect();

        if found.len() > 1 {
            let networks = self.networks_near(near);
            narrow(&mut found, |ip| ip.network_id.is_some_and(|id| networks.contains(&id)));
        }

        self.nearest(found, near)
    }

    pub fn ips_at<'a>(&'a self, address: &str) -> impl Iterator<Item = &'a Ip> {
        self.addresses
            .get(address)
            .into_iter()
            .flatten()
            .filter_map(|&id| self.find::<Ip>(id))
    }

    /// The server that `near` means by an address: its own when it has that address, and otherwise the one
    /// that has it, or the nearest of several. Several with a public address are as they always were.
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

        let found = self
            .compute_nodes
            .iter()
            .filter(|server| self.has_address(server, address))
            .collect();

        self.nearest(found, near)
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

    /// The only one, or of several the one at the client of `near`, else one that isn't for another client,
    /// and one in use over one that was replaced.
    fn nearest<'a, T>(&self, found: Vec<&'a T>, near: EntityKey) -> Option<&'a T>
    where
        &'a T: Into<EntityKey>,
    {
        match found[..] {
            [] => return None,
            [one] => return Some(one),
            _ => {}
        }

        let clients = self.clients_of(near);
        let mut found: Vec<_> = found.into_iter().map(|item| (item, self.clients_of(item))).collect();
        narrow(&mut found, |(_, theirs)| !theirs.is_disjoint(&clients));
        narrow(&mut found, |(_, theirs)| !are_apart(&clients, theirs));
        narrow(&mut found, |(item, _)| !self.is_decommissioned((*item).into()));

        match found[..] {
            [(one, _)] => Some(one),
            _ => None,
        }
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

/// Whether both are known to be for clients, but not for the same one.
fn are_apart(one: &BTreeSet<u64>, other: &BTreeSet<u64>) -> bool {
    !one.is_empty() && !other.is_empty() && one.is_disjoint(other)
}

/// Keeps what matches, unless nothing does.
fn narrow<T>(found: &mut Vec<T>, keep: impl Fn(&T) -> bool) {
    if found.iter().any(&keep) {
        found.retain(keep);
    }
}
