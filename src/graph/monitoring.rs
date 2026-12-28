use std::net::Ipv6Addr;

use crate::graph::{Graph, Path, StepKind};
use crate::models::{
    BackupPlan, ComputeNode, DataStore, EntityKey, EntityType, Lifecycle, Monitor, ServerConnection, Subdomain,
};
use crate::sources::{ObservedHost, Probe};
use crate::support::urls;

/// A monitor, with what it takes to check it.
#[derive(Clone, Debug)]
pub struct Target<'a> {
    pub monitor: &'a Monitor,
    pub name: String,
    pub entity: Option<EntityKey>,
    /// The server that it runs on, or the address that leads there, which everything on it shares.
    pub place: Option<String>,
    pub probe: Probe,
}

impl Graph {
    /// The monitor of a part of the inventory, as long as there is something to check.
    pub fn monitor_of(&self, entity: EntityKey) -> Option<&Monitor> {
        self.monitors
            .iter()
            .find(|monitor| monitor.entity() == Some(entity))
            .filter(|_| self.probe(entity).is_some())
    }

    /// What a monitor is about: its part of the inventory, or for a check of an address of its own, the
    /// subdomain at that address. That subdomain keeps a monitor of its own too, which the job adds.
    pub fn watched_by(&self, monitor: &Monitor) -> Option<EntityKey> {
        monitor.entity().or_else(|| {
            let host = urls::host_of(monitor.address.as_deref()?)?;

            self.subdomains
                .iter()
                .find(|subdomain| subdomain.hostname.eq_ignore_ascii_case(&host))
                .map(EntityKey::from)
        })
    }

    /// Every monitor that there still is something to check for.
    pub fn targets(&self) -> Vec<Target<'_>> {
        self.monitors
            .iter()
            .filter_map(|monitor| self.target(monitor))
            .collect()
    }

    /// The parts of the inventory that can be checked, but don't have a monitor yet.
    pub fn unmonitored(&self) -> Vec<EntityKey> {
        let subdomains = self.subdomains.iter().map(EntityKey::from);
        let servers = self.compute_nodes.iter().map(EntityKey::from);
        let stores = self.data_stores.iter().map(EntityKey::from);

        subdomains
            .chain(servers)
            .chain(stores)
            .filter(|key| self.monitor_of(*key).is_none() && self.probe(*key).is_some())
            .collect()
    }

    fn target<'a>(&self, monitor: &'a Monitor) -> Option<Target<'a>> {
        let own_probe = monitor.address.as_deref().map(probe_at);
        let Some(entity) = monitor.entity() else {
            return Some(Target {
                monitor,
                name: monitor.name.clone().or_else(|| monitor.address.clone())?,
                entity: None,
                place: None,
                probe: own_probe?,
            });
        };
        let probe = match self.probe(entity)? {
            Probe::Host { name, .. } => Probe::Host {
                name,
                is_secure: monitor.certificate_expires_at.is_some(),
            },
            probe => probe,
        };

        Some(Target {
            monitor,
            name: self.label(entity),
            entity: Some(entity),
            place: self.place_of(entity),
            probe: own_probe.unwrap_or(probe),
        })
    }

    /// How to check a part of the inventory that is in use, if that's possible.
    fn probe(&self, key: EntityKey) -> Option<Probe> {
        let lifecycle = self.lifecycle(key)?;

        if matches!(lifecycle, "planned" | "decommissioned") {
            return None;
        }

        match key.entity_type {
            EntityType::Subdomain => {
                let subdomain = self.find::<Subdomain>(key.id)?;

                (is_visitable(&subdomain.hostname) && self.path(subdomain).has_dns()).then(|| Probe::Host {
                    name: subdomain.hostname.clone(),
                    is_secure: false,
                })
            }
            EntityType::ComputeNode => {
                let ServerConnection { host, port, .. } = self.connection(self.find::<ComputeNode>(key.id)?)?;

                Some(Probe::Port(if host.parse::<Ipv6Addr>().is_ok() {
                    format!("[{host}]:{port}")
                } else {
                    format!("{host}:{port}")
                }))
            }
            EntityType::DataStore => {
                let plan = self.plan_of(key.id)?;
                let place = plan.place()?.clone();
                let connection = self.connection(self.find::<ComputeNode>(plan.compute_node_id)?)?;

                Some(Probe::Database(Box::new(connection.login()), place))
            }
            _ => None,
        }
    }

    fn place_of(&self, key: EntityKey) -> Option<String> {
        match key.entity_type {
            EntityType::Subdomain => self.place_at_the_end_of(&self.path(self.find::<Subdomain>(key.id)?)),
            EntityType::ComputeNode => Some(self.label(key)),
            EntityType::DataStore => {
                self.find::<DataStore>(key.id)?;

                Some(self.label(EntityType::ComputeNode.key(self.plan_of(key.id)?.compute_node_id)))
            }
            _ => None,
        }
    }

    fn place_at_the_end_of(&self, path: &Path) -> Option<String> {
        let server = path.servers.first().and_then(|id| self.find::<ComputeNode>(*id));
        let subdomain = EntityType::Subdomain.key(path.subdomain_id);
        let server = server.or_else(|| self.server_near(path.address()?, subdomain));

        server
            .map(|server| server.name.clone())
            .or_else(|| path.address().map(str::to_owned))
            .or_else(|| {
                let mut steps = path.steps.iter().rev();

                Some(steps.find(|step| step.kind == StepKind::Dns)?.label.text.clone())
            })
    }

    /// The server that is known to have an address, by what was recorded or by what it reported.
    pub fn server_at(&self, address: &str) -> Option<&ComputeNode> {
        self.compute_nodes
            .iter()
            .filter(|server| self.has_address(server, address))
            // Another one may have got the address of a server that was turned off...
            .min_by_key(|server| server.lifecycle == Lifecycle::Decommissioned)
    }

    pub(super) fn has_address(&self, server: &ComputeNode, address: &str) -> bool {
        server.recorded_public_ip() == Some(address)
            || self.connection(server).is_some_and(|connection| {
                connection.host == address || connection.specs.addresses.iter().any(|own| own == address)
            })
            || self.reported_addresses(server).any(|own| own == address)
    }

    /// Every address that a server is known at: the one recorded on it, the one that Layer8 reaches it
    /// at, and the ones that it, its provider, and its panel report.
    pub fn known_addresses<'a>(&'a self, server: &'a ComputeNode) -> Vec<&'a str> {
        let connection = self.connection(server);
        let told = server
            .recorded_public_ip()
            .into_iter()
            .chain(connection.map(|connection| connection.host.as_str()))
            .chain(
                connection
                    .into_iter()
                    .flat_map(|connection| connection.specs.addresses.iter().map(String::as_str)),
            )
            .chain(self.reported_addresses(server).map(String::as_str));

        let mut addresses = Vec::new();
        for address in told.map(str::trim) {
            if !address.is_empty() && !addresses.contains(&address) {
                addresses.push(address);
            }
        }

        addresses
    }

    /// The addresses that a provider, hypervisor, or panel gave for a server, also the ones in a private
    /// network.
    fn reported_addresses(&self, server: &ComputeNode) -> impl Iterator<Item = &String> {
        let of_panel = self.panel_hosts_of(server).filter_map(|host| host.address.as_ref());

        self.accounts
            .iter()
            .filter(|account| account.provider_id.is_some() && account.provider_id == server.provider_id)
            .flat_map(|account| &account.observation.servers)
            .filter(|observed| observed.reference.is_some() && observed.reference == server.provider_ref)
            .flat_map(|observed| &observed.specs.addresses)
            .chain(of_panel)
    }

    /// What the panel that added a server says about it.
    pub(super) fn panel_hosts_of(&self, server: &ComputeNode) -> impl Iterator<Item = &ObservedHost> {
        self.accounts
            .iter()
            .filter(|account| server.attributes["account_id"] == account.id)
            .flat_map(|account| &account.observation.hosts)
            .filter(|host| server.attributes["panel_ref"] == host.reference)
    }

    pub(super) fn plan_of(&self, data_store_id: u64) -> Option<&BackupPlan> {
        self.backup_plans
            .iter()
            .find(|plan| plan.data_store_id == data_store_id)
    }
}

fn probe_at(address: &str) -> Probe {
    if address.contains("://") {
        Probe::Site(address.to_owned())
    } else {
        Probe::Port(address.to_owned())
    }
}

/// Whether a hostname stands for one address, rather than any of them or a setting for programs.
fn is_visitable(hostname: &str) -> bool {
    !hostname.contains('*') && !hostname.split('.').any(|label| label.starts_with('_'))
}
