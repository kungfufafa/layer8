//! Finds the databases that anyone on the internet can reach.

use crate::graph::Graph;
use crate::graph::differences::is_same_store;
use crate::models::{ComputeNode, DataStore, Exposure, Hop, HopCategory, HopListener, HopRule, Ip, Lifecycle};
use crate::sources::{Destination, ObservedStore, is_public};

/// The ports that databases listen at unless someone changed it, as long as little else does.
const DATABASE_PORTS: [(u16, &str); 10] = [
    (1433, "SQL Server"),
    (1521, "Oracle"),
    (3306, "MySQL"),
    (5432, "PostgreSQL"),
    (5984, "CouchDB"),
    (6379, "Redis"),
    (9042, "Cassandra"),
    (9200, "Elasticsearch"),
    (11211, "Memcached"),
    (27017, "MongoDB"),
];

impl Graph {
    /// The database that requests to a port get to, which a router can pass on to another port.
    pub(super) fn database_behind(&self, listener: &HopListener) -> Option<&'static str> {
        let mut passed_to: Vec<u16> = Vec::new();

        if self.is_router(listener) {
            passed_to.extend(self.active_rules_at(listener.into()).filter_map(target_port));
        }

        if passed_to.is_empty() {
            database_at(listener.port?)
        } else {
            passed_to.into_iter().find_map(database_at)
        }
    }

    pub(super) fn is_open_to_anyone(&self, listener: &HopListener) -> bool {
        let Some(hop) = self.find::<Hop>(listener.hop_id) else {
            return false;
        };
        let is_router = hop.category == HopCategory::Forwarding;
        let is_found = listener.attributes["discovered"] == true;

        if hop.lifecycle == Lifecycle::Decommissioned
            || listener.protocol.eq_ignore_ascii_case("udp")
            || hop.is_edge()
            || hop.is_tunnel()
            // A server doesn't know what is in front of it...
            || is_found && !is_router
        {
            return false;
        }

        let ip = listener.ip_id.and_then(|id| self.find::<Ip>(id));
        let is_outside = match ip {
            Some(ip) => ip
                .exposure
                .map_or_else(|| is_public(&ip.address), |exposure| exposure == Exposure::Public),
            // A router behind another one doesn't know the address that its ports are open at...
            None => is_router && is_found,
        };

        is_outside && !self.is_kept_for_some(hop, listener, ip)
    }

    /// Whether the router itself says that it only lets some addresses in at a port.
    fn is_kept_for_some(&self, hop: &Hop, listener: &HopListener, ip: Option<&Ip>) -> bool {
        let account = self
            .accounts
            .iter()
            .find(|account| hop.attributes["account_id"] == account.id);
        let Some(gateway) = account.and_then(|account| account.observation.gateway.as_ref()) else {
            return false;
        };
        let mut forwards = gateway
            .forwards
            .iter()
            .filter(|forward| !forward.is_udp() && forward.port == listener.port)
            .filter(|forward| match (&forward.address, ip) {
                (Some(address), Some(ip)) => *address == ip.address,
                _ => true,
            })
            .peekable();

        forwards.peek().is_some() && !forwards.any(|forward| gateway.lets_anyone_in(forward))
    }

    /// The port at which a server lets anyone in to a data store, as far as the server or its panel says so.
    pub(super) fn open_port_of(&self, store: &DataStore) -> Option<(&ComputeNode, u16)> {
        self.hosts_of_store(store).into_iter().find_map(|server| {
            let mut found = self.stores_open_on(server).filter(|found| is_same_store(store, found));

            found.find_map(|found| found.open_port).map(|port| (server, port))
        })
    }

    /// What was found on a server that has a public address itself, so that no router is in front of it.
    fn stores_open_on(&self, server: &ComputeNode) -> impl Iterator<Item = &ObservedStore> {
        let by_itself = self
            .connection(server)
            .filter(|connection| connection.specs.addresses.iter().any(|address| is_public(address)))
            .map(|connection| &connection.discovery);
        let by_panel = self
            .panel_hosts_of(server)
            .filter(|host| {
                host.address
                    .iter()
                    .chain(&host.entrances)
                    .any(|address| is_public(address))
            })
            .map(|host| &host.found);

        by_itself.into_iter().chain(by_panel).flat_map(|found| &found.stores)
    }

    fn is_router(&self, listener: &HopListener) -> bool {
        self.find::<Hop>(listener.hop_id)
            .is_some_and(|hop| hop.category == HopCategory::Forwarding)
    }
}

fn database_at(port: u16) -> Option<&'static str> {
    let known = DATABASE_PORTS.iter().find(|(number, _)| *number == port);

    known.map(|(_, name)| *name)
}

fn target_port(rule: &HopRule) -> Option<u16> {
    rule.target_port.or_else(|| match Destination::of(rule.service()?) {
        Destination::Web { port, .. } => Some(port),
        Destination::Other { port, .. } => port,
        Destination::Socket(_) | Destination::Itself => None,
    })
}
