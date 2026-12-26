//! Finds what stops or is lost together, because it shares one machine or one way in.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::graph::{Graph, Path, StepNote};
use crate::models::{
    App, ComputeNode, DataResource, DataStore, Deployment, EntityKey, EntityType, EnvironmentClass, Hop, HopCategory,
    Lifecycle, RelationType, Workload,
};
use crate::sources::Destination;
use crate::support::ssh::SSH_PORT;

/// Words that only say where on a server something is, in Indonesian and English.
const FILLER_WORDS: [&str; 26] = [
    "di",
    "ke",
    "pada",
    "dalam",
    "yang",
    "server",
    "folder",
    "direktori",
    "disk",
    "partisi",
    "backup",
    "backups",
    "cadangan",
    "file",
    "files",
    "berkas",
    "on",
    "in",
    "at",
    "to",
    "the",
    "of",
    "directory",
    "partition",
    "hdd",
    "ssd",
];

/// Words that mean the server that the data store runs on.
const SAME_SERVER_WORDS: [&str; 9] = [
    "lokal",
    "local",
    "localhost",
    "127.0.0.1",
    "sama",
    "sendiri",
    "ini",
    "same",
    "this",
];

/// Parts of a path where another machine is often mounted, such as the last letters in Windows.
const MOUNT_PARTS: [&str; 13] = [
    "mnt", "media", "nas", "nfs", "net", "volumes", "s3", "remote", "smb", "cifs", "x", "y", "z",
];

impl Graph {
    /// The nearest machine that all of these servers stop with, if there is one.
    pub(super) fn machine_under<'a>(&'a self, servers: &[&'a ComputeNode]) -> Option<&'a ComputeNode> {
        let (first, others) = servers.split_first()?;
        let chains: Vec<_> = others.iter().map(|server| self.chain_of(server)).collect();

        self.chain_of(first)
            .into_iter()
            .find(|machine| chains.iter().all(|chain| chain.iter().any(|it| it.id == machine.id)))
    }

    /// The machines that a server stops with: itself, then the one that it runs on, as long as each is one
    /// machine on a single host.
    fn chain_of<'a>(&'a self, server: &'a ComputeNode) -> Vec<&'a ComputeNode> {
        let mut chain: Vec<&ComputeNode> = Vec::new();
        let mut current = Some(server);

        while let Some(server) =
            current.filter(|server| server.is_machine() && !chain.iter().any(|seen| seen.id == server.id))
        {
            chain.push(server);
            current = match self.live_hosts_of(server)[..] {
                [host] => Some(host),
                _ => None,
            };
        }

        chain
    }

    /// How many of these servers don't also have another one of them running on them.
    pub(super) fn count_apart(&self, servers: &[&ComputeNode]) -> usize {
        let is_below = |server: &&&ComputeNode| {
            servers
                .iter()
                .any(|other| other.id != server.id && self.chain_of(other).iter().any(|below| below.id == server.id))
        };

        servers.iter().filter(|server| !is_below(server)).count()
    }

    /// The servers that something runs on itself, without the ones that are turned off.
    pub(super) fn live_hosts_of(&self, entity: impl Into<EntityKey>) -> Vec<&ComputeNode> {
        let mut hosts = self.hosts_of(entity);
        hosts.retain(|host| host.lifecycle != Lifecycle::Decommissioned);

        hosts
    }

    /// Whether a cluster somewhere below a machine starts it elsewhere when the one below it stops.
    pub(super) fn is_restarted_elsewhere(&self, machine: &ComputeNode) -> bool {
        let mut seen = HashSet::new();
        let mut waiting = vec![machine];

        while let Some(server) = waiting.pop() {
            if seen.insert(server.id) {
                for host in self.live_hosts_of(server) {
                    if !host.is_machine() {
                        return true;
                    }
                    waiting.push(host);
                }
            }
        }

        false
    }

    /// The routers and proxies that are the only way to critical apps that wouldn't stop together
    /// otherwise, with those apps.
    pub(super) fn single_ways(&self, paths: &[Path]) -> Vec<(&Hop, Vec<&App>)> {
        let critical: HashSet<EntityKey> = self
            .deployments
            .iter()
            .filter(|deployment| self.is_critical(deployment))
            .flat_map(|deployment| self.workloads_of(deployment))
            .filter(|workload| workload.lifecycle == Lifecycle::Active || workload.lifecycle == Lifecycle::Deprecated)
            .map(EntityKey::from)
            .collect();
        let alone: HashSet<EntityKey> = self
            .hops
            .iter()
            .filter(|hop| self.stands_alone(hop))
            .map(EntityKey::from)
            .collect();
        // The hops that every way to a workload goes through...
        let mut needed: HashMap<EntityKey, HashSet<u64>> = HashMap::new();

        for path in paths {
            let reached: Vec<EntityKey> = path
                .reached
                .iter()
                .copied()
                .filter(|key| critical.contains(key))
                .collect();

            if reached.is_empty() {
                continue;
            }

            let is_known = !path.has(StepNote::RouteUnknown) && !self.has_unknown_way(path);
            let hops = path.reached.iter().filter(|key| is_known && alone.contains(key));
            let without: Vec<_> = hops
                .filter_map(|key| self.find::<Hop>(key.id))
                .filter(|hop| !self.has_unknown_twin(hop, path))
                .map(|hop| (hop.id, self.reached_around(hop, path)))
                .collect();

            for workload in reached {
                let on_this_way: HashSet<u64> = without
                    .iter()
                    .filter(|(_, still)| !still.contains(&workload))
                    .map(|(hop, _)| *hop)
                    .collect();

                needed
                    .entry(workload)
                    .and_modify(|hops| hops.retain(|hop| on_this_way.contains(hop)))
                    .or_insert(on_this_way);
            }
        }

        let mut lost: BTreeMap<u64, Vec<&Workload>> = BTreeMap::new();

        for workload in &self.workloads {
            for hop in needed.get(&workload.into()).into_iter().flatten() {
                lost.entry(*hop).or_default().push(workload);
            }
        }

        lost.into_iter()
            .filter(|(_, workloads)| !self.stop_together(workloads))
            .filter_map(|(hop, workloads)| {
                let mut apps: Vec<&App> = workloads.iter().filter_map(|workload| self.app_of(workload)).collect();
                apps.sort_by(|a, b| (&a.service_name, a.id).cmp(&(&b.service_name, b.id)));
                apps.dedup_by_key(|app| app.id);

                Some((self.find::<Hop>(hop)?, apps))
            })
            .collect()
    }

    /// What the requests of a path still get to without a hop.
    fn reached_around(&self, hop: &Hop, path: &Path) -> BTreeSet<EntityKey> {
        let listeners = self.active_listeners_of(hop.into()).into_iter().map(EntityKey::from);
        let without: HashSet<EntityKey> = listeners.chain([hop.into()]).collect();

        self.reached_without(EntityType::Subdomain.key(path.subdomain_id), &path.host, &without)
    }

    /// Whether every request through a hop would have to go through another one if it stopped, because it
    /// runs on one machine. A firewall is one by itself when nothing else is known.
    fn stands_alone(&self, hop: &Hop) -> bool {
        let hosts = self.live_hosts_of(hop);
        let is_machine = if hosts.is_empty() {
            matches!(hop.kind.as_str(), "nat" | "firewall")
        } else {
            self.machine_under(&hosts).is_some()
        };

        hop.lifecycle == Lifecycle::Active && !hop.is_edge() && !hop.is_tunnel() && is_machine
    }

    /// Whether requests of a path may get somewhere else too: an address record that leads to no hop
    /// that is known.
    fn has_unknown_way(&self, path: &Path) -> bool {
        path.reached
            .iter()
            .filter(|key| key.entity_type == EntityType::DnsRecord)
            .any(|record| {
                !self
                    .reached_from(*record, &path.host)
                    .iter()
                    .any(|key| key.entity_type == EntityType::Hop)
            })
    }

    /// Whether another hop of the same kind listens where this one does on a path, and it isn't known where
    /// it sends requests, such as the other one of a pair that shares an address.
    fn has_unknown_twin(&self, hop: &Hop, path: &Path) -> bool {
        let own = self.active_listeners_of(hop.into());

        own.iter().any(|listener| {
            let Some(ip) = listener.ip_id.map(|id| EntityType::Ip.key(id)) else {
                return false;
            };

            path.reached.contains(&ip)
                && self.active_listeners_of(ip).iter().any(|other| {
                    let twin = self.find::<Hop>(other.hop_id);

                    other.hop_id != hop.id
                        && (other.port == listener.port || other.port.is_none() || listener.port.is_none())
                        && twin.is_some_and(|twin| twin.category == hop.category && twin.lifecycle == Lifecycle::Active)
                        && self.active_rules_at((*other).into()).next().is_none()
                })
        })
    }

    /// Whether workloads stop together anyway, or it isn't known where they all run.
    fn stop_together(&self, workloads: &[&Workload]) -> bool {
        let hosts: Vec<Vec<&ComputeNode>> = workloads.iter().map(|workload| self.live_hosts_of(*workload)).collect();

        hosts.iter().any(Vec::is_empty) || self.machine_under(&hosts.concat()).is_some()
    }

    fn app_of(&self, workload: &Workload) -> Option<&App> {
        self.find(self.find::<Deployment>(workload.deployment_id)?.app_id)
    }

    /// The machine that a data store is lost together with its backup on, if that's known.
    pub(super) fn machine_under_backup(&self, store: &DataStore) -> Option<&ComputeNode> {
        if self.is_only_tried_out(store) {
            return None;
        }

        let own = self.live_hosts_of_store(store);
        let mut servers = own.clone();
        let mut written = store.backup_target.as_deref();

        if own.is_empty() {
            return None;
        }

        if let Some(plan) = self.plan_of(store.id) {
            let (name, settings) = self.backup_destinations.get(&plan.backup_destination_id)?;
            servers.push(self.server_with(settings)?);
            // A plan writes its destination down, but a person may add where else a copy is kept...
            written = written.filter(|target| target != name);
        } else if written.is_none() {
            return None;
        }

        if let Some(target) = written {
            servers.extend(self.servers_named_in(target, &own)?);
        }

        // The data is still there as long as a copy of it runs elsewhere...
        for replica in self.replicas_of(store) {
            let hosts = self.live_hosts_of_store(replica);

            if hosts.is_empty() {
                return None;
            }
            servers.extend(hosts);
        }

        // What a cluster starts elsewhere has its disks elsewhere too...
        self.machine_under(&servers)
            .filter(|machine| own.iter().any(|server| server.id == machine.id) || !self.is_restarted_elsewhere(machine))
    }

    fn live_hosts_of_store(&self, store: &DataStore) -> Vec<&ComputeNode> {
        let mut hosts = self.hosts_of_store(store);
        hosts.retain(|host| host.lifecycle != Lifecycle::Decommissioned);

        hosts
    }

    /// Whether everyone known to use a store only tries something out, unlike production.
    fn is_only_tried_out(&self, store: &DataStore) -> bool {
        let classes: Vec<_> = self
            .data_resources
            .iter()
            .filter(|resource: &&DataResource| resource.store_id == store.id)
            .flat_map(|resource| self.relating(resource, RelationType::BindsTo))
            .filter(|user| !self.is_decommissioned(*user))
            .map(|user| self.class_of(user))
            .collect();

        !classes.is_empty() && classes.iter().all(|class| *class == Some(EnvironmentClass::Nonprod))
    }

    /// The other stores that keep a copy of the data of a store, or that it keeps a copy of.
    fn replicas_of(&self, store: &DataStore) -> impl Iterator<Item = &DataStore> {
        self.related(store, RelationType::ReplicaOf)
            .chain(self.relating(store, RelationType::ReplicaOf))
            .filter_map(|key| self.find::<DataStore>(key.id))
            .filter(|replica| replica.lifecycle != Lifecycle::Decommissioned)
    }

    /// The server that a backup destination with these settings is on, by its address or by a hostname of it.
    fn server_with(&self, settings: &Value) -> Option<&ComputeNode> {
        let port = settings["port"].as_u64().and_then(|port| u16::try_from(port).ok());
        let (host, port) = match (settings["host"].as_str(), settings["endpoint"].as_str()) {
            (Some(host), _) => (host.trim().to_lowercase(), port),
            (None, Some(endpoint)) => match Destination::of(endpoint) {
                Destination::Web { host, port, .. } => (host, Some(port)),
                Destination::Other { host, port } => (host, port),
                Destination::Socket(_) | Destination::Itself => return None,
            },
            (None, None) => return None,
        };
        let address = match self.subdomain_named(&host) {
            Some(subdomain) => self.path(subdomain).address?,
            None => host,
        };

        self.only_server_at(&address, port)
    }

    /// The server that certainly answers at an address. A router can lead every port to another one.
    fn only_server_at(&self, address: &str, port: Option<u16>) -> Option<&ComputeNode> {
        let is_live = |server: &&ComputeNode| server.lifecycle != Lifecycle::Decommissioned;
        let has_address = |server: &&ComputeNode| self.has_address(server, address);
        let servers: Vec<_> = self.compute_nodes.iter().filter(is_live).filter(has_address).collect();
        let is_entered_there = |server: &&&ComputeNode| {
            self.connection(server)
                .is_some_and(|connection| connection.host == address && connection.port == port.unwrap_or(SSH_PORT))
        };

        if let Some(server) = servers.iter().find(is_entered_there) {
            return Some(server);
        }

        let [server] = servers[..] else {
            return None;
        };
        let is_elsewhere = self.connection(server).is_some_and(|connection| {
            let own = &connection.specs.addresses;

            !own.is_empty() && own.iter().all(|own| own != address)
        });
        let is_of_router = self
            .ips
            .iter()
            .filter(|ip| ip.address == address)
            .flat_map(|ip| self.active_listeners_of(ip.into()))
            .filter_map(|listener| self.find::<Hop>(listener.hop_id))
            .any(|hop| hop.category == HopCategory::Forwarding);

        (!is_elsewhere && !is_of_router).then_some(server)
    }

    /// The servers that a person wrote a backup is kept on, as long as nothing else is in the text. A path
    /// or a word such as "lokal" means the servers of the store itself.
    fn servers_named_in<'a>(&'a self, text: &str, own: &[&'a ComputeNode]) -> Option<Vec<&'a ComputeNode>> {
        let mut text = text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        let mut named: Vec<&ComputeNode> = Vec::new();
        let mut is_own = false;
        let mut servers: Vec<&ComputeNode> = self
            .compute_nodes
            .iter()
            .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
            .collect();
        // A longer name such as "vps-1 lama" is taken before "vps-1"...
        servers.sort_by_key(|server| Reverse(server.name.len()));

        for server in servers {
            let name = server
                .name
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");

            // One that is called "server" isn't meant by "backup server"...
            let is_word = FILLER_WORDS.contains(&name.as_str()) || SAME_SERVER_WORDS.contains(&name.as_str());

            if !is_word && take_out(&mut text, &name) {
                named.push(server);
            }
        }

        for word in text.split([' ', ',', ';']) {
            let word = word.trim_matches(['(', ')', '"', '\'', '.', ':']);
            let word = word.split_once("://").map_or(word, |(_, rest)| rest);
            let word = word.split_once('@').map_or(word, |(_, rest)| rest);
            let (host, path) = split_place(word);

            if !host.is_empty() {
                let (address, port) = match host.rsplit_once(':') {
                    Some((address, port)) => (address, port.parse().ok()),
                    None => (host, None),
                };
                let server = self.only_server_at(host, None);

                if let Some(server) = server.or_else(|| self.only_server_at(address, port)) {
                    named.push(server);
                } else if SAME_SERVER_WORDS.contains(&host) {
                    is_own = true;
                } else if !FILLER_WORDS.contains(&host) {
                    return None;
                }
            }

            if !path.is_empty() {
                if path
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|part| MOUNT_PARTS.contains(&part))
                {
                    return None;
                }
                is_own |= host.is_empty();
            }
        }

        if is_own {
            named.extend(own);
        }

        (!named.is_empty()).then_some(named)
    }
}

/// Replaces every place where a name stands as a whole in a text with a space, and tells whether there was
/// one.
fn take_out(text: &mut String, name: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut found = false;
    let mut from = 0;

    while let Some(start) = (!name.is_empty()).then(|| text[from..].find(name)).flatten() {
        let start = from + start;
        let end = start + name.len();
        let is_whole =
            !text[..start].chars().next_back().is_some_and(is_word) && !text[end..].chars().next().is_some_and(is_word);

        if is_whole {
            text.replace_range(start..end, " ");
            found = true;
            from = start + 1;
        } else {
            from = start + name.chars().next().map_or(1, char::len_utf8);
        }
    }

    found
}

/// Splits a place such as `host:/path`, `host/path`, `/path`, or `D:\path` into its host and its path.
fn split_place(word: &str) -> (&str, &str) {
    let mut chars = word.chars();
    let is_windows_path = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        && matches!(chars.next(), Some('\\' | '/'));

    if is_windows_path {
        ("", word)
    } else if let Some(at) = word.find(":/") {
        (&word[..at], &word[at + 1..])
    } else if let Some(at) = word.find('/') {
        word.split_at(at)
    } else {
        (word, "")
    }
}
