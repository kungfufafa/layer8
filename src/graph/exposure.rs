//! Finds the databases that anyone on the internet can reach.

use crate::graph::Graph;
use crate::graph::differences::is_same_store;
use crate::models::{
    ComputeNode, DataStore, Exposure, Hop, HopCategory, HopListener, HopRule, Ip, Lifecycle, ServerConnection,
};
use crate::sources::{Destination, is_public};
use crate::support::ssh::SSH_PORT;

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
        // A router behind another one doesn't know at which address its ports are open, if they are...
        let (Some(hop), Some(ip)) = (
            self.find::<Hop>(listener.hop_id),
            listener.ip_id.and_then(|id| self.find::<Ip>(id)),
        ) else {
            return false;
        };
        // A server doesn't know what is in front of it, unlike a router...
        let is_only_inside = listener.attributes["discovered"] == true && hop.category != HopCategory::Forwarding;

        if hop.lifecycle == Lifecycle::Decommissioned
            || listener.protocol.eq_ignore_ascii_case("udp")
            || hop.is_edge()
            || hop.is_tunnel()
            || is_only_inside
        {
            return false;
        }

        let is_outside = ip
            .exposure
            .map_or_else(|| is_public(&ip.address), |exposure| exposure == Exposure::Public);

        is_outside && !self.is_kept_for_some(hop, listener, ip)
    }

    /// Whether the router itself says that it only lets some addresses in at a port.
    fn is_kept_for_some(&self, hop: &Hop, listener: &HopListener, ip: &Ip) -> bool {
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
            .filter(|forward| forward.address.as_ref().is_none_or(|address| *address == ip.address))
            .peekable();

        forwards.peek().is_some() && !forwards.any(|forward| gateway.lets_anyone_in(forward))
    }

    /// The port at which a server lets anyone in to a data store, as the server or its panel found it.
    pub(super) fn open_port_of(&self, store: &DataStore) -> Option<(&ComputeNode, u16)> {
        self.hosts_of_store(store).into_iter().find_map(|server| {
            let of_server = self
                .connection(server)
                .filter(|connection| self.is_alone_at_its_address(connection))
                .map(|connection| &connection.discovery);
            let of_panel = self.panel_hosts_of(server).map(|host| &host.found);
            let mut found = of_server.into_iter().chain(of_panel).flat_map(|found| &found.stores);

            found
                .find_map(|found| found.open_port.filter(|_| is_same_store(store, found)))
                .map(|port| (server, port))
        })
    }

    /// Whether what answers at the address that a server is entered at surely is that server. Several can be
    /// behind one address, and then SSH has another port for most of them.
    fn is_alone_at_its_address(&self, connection: &ServerConnection) -> bool {
        let has_same_host = |other: &&ServerConnection| other.host.eq_ignore_ascii_case(&connection.host);

        connection.specs.addresses.iter().any(|address| is_public(address))
            || connection.port == SSH_PORT && self.connections.iter().filter(has_same_host).count() == 1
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
