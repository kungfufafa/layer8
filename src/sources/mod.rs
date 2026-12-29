//! Asks providers and servers what they know about the infrastructure, in one shape for all of them,
//! and changes DNS records at providers.

mod cloudflare;
mod clouds;
mod cpanel;
mod databases;
mod discovery;
mod dns;
mod edge;
mod files;
mod health;
mod hostinger;
mod mail;
mod own_server;
mod panels;
mod proxmox;
mod publish;
mod registrars;
mod registry;
mod routers;
mod server;
mod traefik;
mod website;
mod zone;
mod zone_file;

use std::collections::BTreeSet;
use std::net::IpAddr;

use laravel::db;
use laravel::http::client::{self, Backoff, Error, PendingRequest};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::task;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use crate::models::{BillingCycle, HostType, Ownership, ServiceKind, Source};

pub use clouds::{BalancedPort, ObservedBalancer};
pub use databases::{FoundDatabase, FoundStore, Place, dump_script, find_databases, restore_script};
pub use discovery::{
    ObservedDaemon, ObservedEndpoint, ObservedProxy, ObservedResource, ObservedRule, ObservedStore, ObservedWorkload,
    ServerDiscovery, parse_discovery,
};
pub use dns::{A, DnsError, read_records, resolve};
pub use edge::{
    Destination, EdgePart, ObservedConnector, ObservedEdge, ObservedIngress, ObservedProgram, ObservedRoute,
    ObservedTunnel, ProgramKind, TUNNEL_SUFFIX, TunnelStatus, UsedData, is_local_host,
};
pub use files::{
    COUNT_SCRIPT, archive_failure, as_root, entries, nothing_to_archive, paths_archive_script, remark, tar_failure,
    unpack_script, volume_archive_script,
};
pub use health::{Answer, Finding, PortCheck, Probe, Prober, explain_status};
pub use mail::{MailRecords, MailServer, Spf, SpfFault, greet, has_key, read_mail_records, read_mail_server};
pub use panels::{ObservedHost, ObservedNode};
pub use publish::{PublishError, RecordChange};
pub use registry::{Lookup, Registration, Registries, RegistryError, ask_whois, look_up_address, parse_whois};
pub use routers::{IpFamily, ObservedFirewallRule, ObservedForward, ObservedGateway};
pub use server::{Disk, Reading, Specs, read_server};
pub use website::Page;
pub use zone::{ZoneRecord, delegated_in, edit_zone, find_dead_ends, read_public_zone, read_zone};
pub use zone_file::{ZoneLine, read_zone_file};

/// The types of records that lead visitors to a server.
pub const RECORD_TYPES: [&str; 3] = ["A", "AAAA", "CNAME"];

/// What it takes to ask a provider something.
#[derive(Clone)]
pub struct Access {
    pub source: Source,
    pub token: String,
    /// Where to find a provider that everyone runs themselves.
    pub address: Option<String>,
    /// The certificate to accept there, although no known authority vouches for it.
    pub fingerprint: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ObserveError {
    #[error(transparent)]
    Request(#[from] Error),
    /// Nothing was sent to a server with a certificate that no known authority vouches for.
    #[error("the certificate {0} isn't trusted")]
    Untrusted(String),
    #[error("the token isn't allowed to see anything")]
    NothingVisible,
    /// The provider said why it doesn't accept the token.
    #[error("{0}")]
    NotAllowed(String),
    /// A token that consists of several parts misses one of them.
    #[error("the token misses a part")]
    Incomplete,
    /// The provider answered with what it didn't like.
    #[error("{0}")]
    Refused(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct Observation {
    pub domains: Vec<ObservedDomain>,
    pub servers: Vec<ObservedServer>,
    pub subscriptions: Vec<ObservedSubscription>,
    pub mail_routings: Vec<ObservedRouting>,
    /// What runs at the provider itself, or `None` when nothing is known about that.
    pub edge: Option<ObservedEdge>,
    /// What a router does with requests from the internet.
    pub gateway: Option<ObservedGateway>,
    /// The servers that a panel runs apps on.
    pub hosts: Vec<ObservedHost>,
    /// The load balancers of a cloud, or `None` when they couldn't be read.
    pub balancers: Option<Vec<ObservedBalancer>>,
    /// The public addresses that are kept apart from any server, whether or not one has them now.
    pub reserved_addresses: Vec<String>,
    /// The records that the provider made for its own programs, which the inventory leaves out.
    pub made_by_host: Vec<ObservedRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedDomain {
    pub name: String,
    pub is_registered: bool,
    pub expires_on: Option<Date>,
    /// Whether the registrar renews it by itself, or `None` when it doesn't tell.
    #[serde(default)]
    pub auto_renew: Option<bool>,
    pub nameservers: Vec<String>,
    /// Every record that leads to a server, or `None` when the domain's DNS is hosted elsewhere.
    pub records: Option<Vec<ObservedRecord>>,
    /// The names below the zone that its own NS records hand on to another zone, such as `k8s.example.com`.
    #[serde(default)]
    pub delegated: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedRecord {
    pub hostname: String,
    pub record_type: String,
    pub target: String,
    pub proxied: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedServer {
    pub name: String,
    /// Its public address.
    pub address: Option<String>,
    pub reference: Option<String>,
    /// The reference of the server that it runs on.
    pub host: Option<String>,
    pub host_type: Option<HostType>,
    pub ownership: Option<Ownership>,
    pub subscription_ref: Option<String>,
    #[serde(default)]
    pub specs: Specs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedSubscription {
    pub reference: String,
    pub plan_name: String,
    pub service_kind: ServiceKind,
    /// The domain that this pays for, if it does.
    pub domain: Option<String>,
    pub billing_cycle: Option<BillingCycle>,
    pub cycle_months: Option<u16>,
    pub price: Decimal,
    pub currency: String,
    pub expires_on: Option<Date>,
    pub auto_renew: bool,
}

/// What a hosting server does with email to a domain that it hosts, which can differ from what DNS says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedRouting {
    pub domain: String,
    /// Whether it keeps the email, instead of handing it to the mail servers in DNS.
    pub is_local: bool,
}

impl ObservedRecord {
    /// Returns `None` for records that don't lead visitors to a server, such as mail settings and
    /// proofs of ownership.
    fn new(hostname: &str, record_type: &str, target: &str, proxied: Option<bool>) -> Option<Self> {
        let hostname = clean(hostname);
        let record_type = general_type(record_type);

        if !RECORD_TYPES.contains(&record_type) {
            return None;
        }

        if hostname.split('.').any(|label| label.starts_with('_')) {
            return None;
        }

        Some(Self {
            hostname,
            record_type: record_type.to_owned(),
            target: normalize_target(target),
            proxied,
        })
    }
}

/// Whether an alias only proves to a service who a domain belongs to, and so leads nobody anywhere.
pub fn proves_ownership(target: &str) -> bool {
    target.ends_with(".dv.googlehosted.com") || matches!(target, "verify.bing.com" | "zmverify.zoho.com")
}

impl Access {
    /// The parts of a token that has several, such as a user and a password. Only the last one can have a
    /// colon in it.
    fn parts<const COUNT: usize>(&self) -> Result<[&str; COUNT], ObserveError> {
        let parts: Vec<&str> = self.token.splitn(COUNT, ':').map(str::trim).collect();

        <[&str; COUNT]>::try_from(parts)
            .ok()
            .filter(|parts| parts.iter().all(|part| !part.is_empty()))
            .ok_or(ObserveError::Incomplete)
    }
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let mut observation = match access.source {
        Source::Cloudflare => Ok(cloudflare::observe(&access.token).await?),
        Source::Hostinger => Ok(hostinger::observe(&access.token).await?),
        Source::Proxmox => proxmox::observe(access).await,
        Source::Cpanel => cpanel::observe(access).await,
        Source::Whm => cpanel::whm::observe(access).await,
        Source::Digitalocean => clouds::digitalocean::observe(access).await,
        Source::Vultr => clouds::vultr::observe(access).await,
        Source::Linode => clouds::linode::observe(access).await,
        Source::Hetzner => clouds::hetzner::observe(access).await,
        Source::Contabo => clouds::contabo::observe(access).await,
        Source::Idcloudhost => clouds::idcloudhost::observe(access).await,
        Source::Namecheap => registrars::namecheap::observe(access).await,
        Source::Godaddy => registrars::godaddy::observe(access).await,
        Source::Porkbun => registrars::porkbun::observe(access).await,
        Source::Mikrotik => routers::mikrotik::observe(access).await,
        Source::Opnsense => routers::opnsense::observe(access).await,
        Source::Pfsense => routers::pfsense::observe(access).await,
        Source::Coolify => panels::coolify::observe(access).await,
        Source::Dokploy => panels::dokploy::observe(access).await,
        Source::Portainer => panels::portainer::observe(access).await,
        Source::Kubernetes => panels::kubernetes::observe(access).await,
    }?;

    let addresses: Vec<BTreeSet<String>> = observation
        .hosts
        .iter()
        .map(|host| host.address.iter().chain(&host.entrances).cloned().collect())
        .collect();
    let hosts = observation.hosts.iter_mut().zip(&addresses);

    task::map(hosts, 4, async |(host, own)| -> Result<(), ObserveError> {
        // Which one of the servers behind an address answers can't be told from outside...
        let is_alone = |address: &&String| addresses.iter().filter(|others| others.contains(*address)).count() == 1;
        let own: Vec<String> = own.iter().filter(is_alone).cloned().collect();
        health::keep_open_ports(&mut host.found.stores, &own).await;

        Ok(())
    })
    .await?;

    Ok(observation)
}

pub async fn publish(access: &Access, change: &RecordChange) -> Result<(), PublishError> {
    match access.source {
        Source::Cloudflare => cloudflare::publish(&access.token, change).await,
        Source::Hostinger => hostinger::publish(&access.token, change).await,
        _ => publish::edit_record(access, change).await,
    }
}

/// Makes a hosting server keep the email of a domain, or hand it to the mail servers in DNS.
pub async fn route_mail(access: &Access, domain: &str, is_local: bool) -> Result<(), PublishError> {
    match access.source {
        Source::Cpanel | Source::Whm => cpanel::route_mail(access, domain, is_local).await,
        _ => Err(PublishError::NoZone),
    }
}

/// The records of a zone that a provider made for its own programs, which aren't part of anyone's
/// infrastructure. `domains` are the other domains of the account.
pub fn made_by_host<'a>(
    source: Source,
    zone: &str,
    records: &'a [ZoneRecord],
    domains: &BTreeSet<String>,
) -> Vec<&'a ZoneRecord> {
    match source {
        Source::Cpanel | Source::Whm => cpanel::split_records(zone, records, domains).0,
        _ => Vec::new(),
    }
}

/// An ALIAS is a CNAME that is also allowed on the domain itself.
fn general_type(record_type: &str) -> &str {
    if record_type == "ALIAS" { "CNAME" } else { record_type }
}

/// Writes a record's target one way, so that equal targets compare as equal.
pub fn normalize_target(target: &str) -> String {
    let target = clean(target);

    target.parse::<IpAddr>().map_or(target, |address| address.to_string())
}

/// Whether an address can be reached from anywhere. An IPv4 address written as IPv6 is that IPv4 address.
pub fn is_public(address: &str) -> bool {
    match address.parse().map(|address: IpAddr| address.to_canonical()) {
        Ok(IpAddr::V4(address)) => {
            let is_shared = matches!(address.octets(), [100, 64..128, ..]);

            !(address.is_private() || address.is_loopback() || address.is_link_local() || is_shared)
        }
        Ok(IpAddr::V6(address)) => {
            !(address.is_unique_local() || address.is_loopback() || address.is_unicast_link_local())
        }
        Err(_) => false,
    }
}

fn clean(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}

fn api(url: &str, token: &str) -> PendingRequest {
    retrying(client::base_url(url).token(token).accept_json())
}

/// Only repeats requests that the provider certainly didn't carry out.
fn writing_api(url: &str, token: &str) -> PendingRequest {
    retrying_later(client::base_url(url).token(token).accept_json())
}

/// Tries again when there were too many requests, and otherwise leaves it at the first one.
fn retrying_later(request: PendingRequest) -> PendingRequest {
    retrying_when(
        request,
        |error| matches!(error, Error::Status(response) if response.status() == 429),
    )
}

fn retrying(request: PendingRequest) -> PendingRequest {
    retrying_when(request, |error| match error {
        Error::Connection(_) => true,
        Error::Status(response) => response.status() == 429 || response.server_error(),
        _ => false,
    })
}

fn retrying_when(request: PendingRequest, is_temporary: fn(&Error) -> bool) -> PendingRequest {
    request
        .ensure_successful()
        .retry(3, Backoff::exponential(500.milliseconds()))
        .retry_when(move |error, _| is_temporary(error))
        // Leaves room to wait until a rate limit resets...
        .total_timeout(90.seconds())
}
