//! Asks providers what they know about the infrastructure, in one shape for all of them, and
//! changes DNS records there.

mod cloudflare;
mod hostinger;
mod publish;

use std::net::IpAddr;

use laravel::db;
use laravel::http::client::{self, Backoff, Error, PendingRequest};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use crate::models::{BillingCycle, ServiceKind, Source};

pub use publish::{PublishError, RecordChange};

/// The types of records that lead visitors to a server.
pub const RECORD_TYPES: [&str; 3] = ["A", "AAAA", "CNAME"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct Observation {
    pub domains: Vec<ObservedDomain>,
    pub servers: Vec<ObservedServer>,
    pub subscriptions: Vec<ObservedSubscription>,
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
    pub address: Option<String>,
    pub subscription_ref: Option<String>,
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

pub async fn observe(source: Source, token: &str) -> Result<Observation, Error> {
    match source {
        Source::Cloudflare => cloudflare::observe(token).await,
        Source::Hostinger => hostinger::observe(token).await,
    }
}

pub async fn publish(source: Source, token: &str, change: &RecordChange) -> Result<(), PublishError> {
    match source {
        Source::Cloudflare => cloudflare::publish(token, change).await,
        Source::Hostinger => hostinger::publish(token, change).await,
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

fn clean(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}

fn api(url: &str, token: &str) -> PendingRequest {
    retrying(url, token, |error| match error {
        Error::Connection(_) => true,
        Error::Status(response) => response.status() == 429 || response.server_error(),
        _ => false,
    })
}

/// Only repeats requests that the provider certainly didn't carry out.
fn writing_api(url: &str, token: &str) -> PendingRequest {
    retrying(
        url,
        token,
        |error| matches!(error, Error::Status(response) if response.status() == 429),
    )
}

fn retrying(url: &str, token: &str, is_temporary: fn(&Error) -> bool) -> PendingRequest {
    client::base_url(url)
        .token(token)
        .accept_json()
        .ensure_successful()
        .retry(3, Backoff::exponential(500.milliseconds()))
        .retry_when(move |error, _| is_temporary(error))
        // Leaves room to wait until a rate limit resets...
        .total_timeout(90.seconds())
}
