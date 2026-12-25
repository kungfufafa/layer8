//! Asks providers and servers what they know about the infrastructure, in one shape for all of them,
//! and changes DNS records at providers.

mod cloudflare;
mod cpanel;
mod databases;
mod discovery;
mod dns;
mod health;
mod hostinger;
mod mail;
mod proxmox;
mod publish;
mod registry;
mod server;
mod website;
mod zone;

use std::net::IpAddr;

use laravel::db;
use laravel::http::client::{self, Backoff, Error, PendingRequest};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use crate::models::{BillingCycle, HostType, Ownership, ServiceKind, Source};

pub use databases::{FoundDatabase, FoundStore, Place, dump_script, find_databases, restore_script};
pub use discovery::{
    ObservedProxy, ObservedResource, ObservedRule, ObservedStore, ObservedWorkload, ServerDiscovery, parse_discovery,
};
pub use dns::{A, DnsError, read_records, resolve};
pub use health::{Answer, Finding, Probe, Prober, explain_status};
pub use mail::{MailRecords, MailServer, Spf, SpfFault, greet, has_key, read_mail_records, read_mail_server};
pub use publish::{PublishError, RecordChange};
pub use registry::{Lookup, Registration, Registries, RegistryError, ask_whois, look_up_address, parse_whois};
pub use server::{Disk, Reading, Specs, read_server};
pub use website::Page;
pub use zone::{ZoneRecord, edit_zone, find_dead_ends, read_public_zone, read_zone};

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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedDomain {
    pub name: String,
    pub is_registered: bool,
    pub expires_on: Option<Date>,
    pub nameservers: Vec<String>,
    /// Every record that leads to a server, or `None` when the domain's DNS is hosted elsewhere.
    pub records: Option<Vec<ObservedRecord>>,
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

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    match access.source {
        Source::Cloudflare => Ok(cloudflare::observe(&access.token).await?),
        Source::Hostinger => Ok(hostinger::observe(&access.token).await?),
        Source::Proxmox => proxmox::observe(access).await,
        Source::Cpanel => cpanel::observe(access).await,
    }
}

pub async fn publish(access: &Access, change: &RecordChange) -> Result<(), PublishError> {
    match access.source {
        Source::Cloudflare => cloudflare::publish(&access.token, change).await,
        Source::Hostinger => hostinger::publish(&access.token, change).await,
        Source::Cpanel => cpanel::publish(access, change).await,
        Source::Proxmox => Err(PublishError::NoZone),
    }
}

/// Makes a hosting server keep the email of a domain, or hand it to the mail servers in DNS.
pub async fn route_mail(access: &Access, domain: &str, is_local: bool) -> Result<(), PublishError> {
    match access.source {
        Source::Cpanel => cpanel::route_mail(access, domain, is_local).await,
        _ => Err(PublishError::NoZone),
    }
}

/// Whether a provider gives a name to its own programs, which aren't part of anyone's infrastructure.
pub fn is_made_by_host(source: Source, label: &str) -> bool {
    source == Source::Cpanel && cpanel::OWN_NAMES.contains(&label)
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

/// Whether an address can be reached from anywhere.
pub fn is_public(address: &str) -> bool {
    match address.parse() {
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
