//! What a provider such as Cloudflare has in front of servers, and what runs there instead of on one.

use crate::graph::Graph;
use crate::models::{
    ComputeCategory, ComputeNode, DataStore, DnsRecord, Domain, EntityType, Hop, Lifecycle, Provider, RelationType,
    Subdomain, Workload,
};
use crate::sources::{EdgePart, ObservedTunnel, TUNNEL_SUFFIX};

/// The names of Pages and Workers themselves, which lead nowhere outside of Cloudflare.
const PROGRAM_SUFFIXES: [&str; 2] = [".pages.dev", ".workers.dev"];

const BUCKET_SUFFIX: &str = ".r2.dev";

/// The address in records of websites that don't have a server.
pub(super) const NO_SERVER: &str = "100::";

/// What the target of a record means at Cloudflare.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum EdgeTarget<'a> {
    /// The ID of a tunnel.
    Tunnel(&'a str),
    Program,
    Bucket,
}

impl EdgeTarget<'_> {
    pub(super) fn of(target: &str) -> Option<EdgeTarget<'_>> {
        let target = target.trim_end_matches('.');

        if let Some(id) = target.strip_suffix(TUNNEL_SUFFIX) {
            Some(EdgeTarget::Tunnel(id))
        } else if PROGRAM_SUFFIXES.iter().any(|suffix| target.ends_with(suffix)) {
            Some(EdgeTarget::Program)
        } else {
            target.ends_with(BUCKET_SUFFIX).then_some(EdgeTarget::Bucket)
        }
    }
}

impl Graph {
    /// Where the programs and data at a provider itself are recorded.
    pub(super) fn platform_of(&self, provider: &Provider) -> Option<&ComputeNode> {
        self.compute_nodes.iter().find(|node| {
            node.category == ComputeCategory::ManagedPlatform
                && node.provider_id == Some(provider.id)
                && node.lifecycle != Lifecycle::Decommissioned
        })
    }

    /// Whether something stands for a provider as a whole, wherever its machines are.
    pub fn is_edge_platform(&self, server: &ComputeNode) -> bool {
        server.category == ComputeCategory::ManagedPlatform
            && self
                .relating(server, RelationType::RunsOn)
                .any(|tenant| match tenant.entity_type {
                    EntityType::Hop => self.find::<Hop>(tenant.id).is_some_and(Hop::is_edge),
                    EntityType::Workload => self.find::<Workload>(tenant.id).is_some_and(Workload::is_at_edge),
                    EntityType::DataStore => self
                        .find::<DataStore>(tenant.id)
                        .is_some_and(DataStore::is_kept_by_provider),
                    _ => false,
                })
    }

    /// The hop that visitors come in at when a provider passes their requests on.
    pub(super) fn edge_at(&self, provider: &Provider) -> Option<&Hop> {
        let name = provider.name.to_lowercase();
        let mut hops = self
            .hops
            .iter()
            .filter(|hop| hop.is_edge() && hop.lifecycle != Lifecycle::Decommissioned);

        hops.clone()
            .find(|hop| hop.attributes["provider_id"] == provider.id)
            .or_else(|| {
                hops.find(|hop| hop.attributes["provider_id"].is_null() && hop.name.to_lowercase().contains(&name))
            })
    }

    /// The hop at the provider that takes the requests for a record, before they get to its target.
    pub fn edge_of(&self, record: &DnsRecord, host: &str) -> Option<&Hop> {
        if record.proxied == Some(true) {
            let provider = self.dns_provider_of(record)?;

            return self.edge_at(provider);
        }

        // These only work at Cloudflare, also when the DNS is hosted elsewhere...
        if EdgeTarget::of(&record.target) != Some(EdgeTarget::Program) {
            return None;
        }

        self.hops
            .iter()
            .filter(|hop| hop.is_edge() && hop.lifecycle == Lifecycle::Active)
            .find(|hop| self.answer_at(hop, host).is_some())
    }

    /// What answers every request for a host at the edge itself, so that none gets to a server.
    pub fn answer_at(&self, edge: &Hop, host: &str) -> Option<&Workload> {
        let listeners = self.active_listeners_of(edge.into());

        self.matching_rule(&listeners, host)
            .filter(|rule| rule.match_path.is_none())
            .and_then(|rule| self.find(rule.target_workload_id?))
    }

    pub(super) fn tunnel(&self, id: &str) -> Option<&Hop> {
        self.hops
            .iter()
            .find(|hop| hop.lifecycle != Lifecycle::Decommissioned && hop.tunnel_id() == Some(id))
    }

    /// What Cloudflare last said about a tunnel.
    pub fn observed_tunnel(&self, hop: &Hop) -> Option<&ObservedTunnel> {
        let id = hop.tunnel_id()?;

        self.accounts
            .iter()
            .filter_map(|account| account.observation.edge.as_ref())
            .flat_map(|edge| &edge.tunnels)
            .find(|tunnel| tunnel.id == id)
    }

    /// Whether every tunnel that could have a certain ID is known.
    pub(super) fn knows_all_tunnels(&self, record: &DnsRecord) -> bool {
        let subdomain = self.find::<Subdomain>(record.subdomain_id);
        if subdomain.is_some_and(|subdomain| self.is_handed_on(&subdomain.hostname)) {
            return false;
        }

        let provider = self.dns_provider_of(record).map(|provider| provider.id);

        self.accounts
            .iter()
            .filter(|account| account.provider_id.is_some() && account.provider_id == provider)
            .filter_map(|account| account.observation.edge.as_ref())
            .any(|edge| edge.has_read(EdgePart::Tunnels))
    }

    /// Where the records of a name are kept: at the account with its zone, which can be another one than its
    /// domain has, or else where its domain says.
    fn dns_provider_of(&self, record: &DnsRecord) -> Option<&Provider> {
        let subdomain = self.find::<Subdomain>(record.subdomain_id)?;

        self.dns_host_of(&subdomain.hostname)
            .and_then(|account| self.provider_of(account))
            .or_else(|| {
                let domain = self.find::<Domain>(subdomain.domain_id?)?;

                self.related(domain, RelationType::DnsHostedAt)
                    .find_map(|key| self.find::<Provider>(key.id))
            })
    }
}
