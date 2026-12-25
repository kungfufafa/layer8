//! Providers that rent out servers by the month, and often host DNS next to it.

pub(super) mod contabo;
pub(super) mod digitalocean;
pub(super) mod hetzner;
pub(super) mod idcloudhost;
pub(super) mod linode;
pub(super) mod vultr;

use laravel::http::client::PendingRequest;
use laravel::numeric::Decimal;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::models::{BillingCycle, HostType, Ownership, ServiceKind};
use crate::sources::zone::is_served;
use crate::sources::{
    Disk, Observation, ObserveError, ObservedDomain, ObservedServer, ObservedSubscription, Specs, ZoneRecord, is_public,
};

/// How many zones are read at a time.
const CONCURRENCY: usize = 4;

/// A rented server.
struct Machine {
    id: String,
    name: String,
    host_type: HostType,
    is_running: bool,
    cpus: Option<u32>,
    /// In bytes, as is the disk.
    memory: Option<u64>,
    disk: Option<u64>,
    system: Option<String>,
    addresses: Vec<String>,
    /// What it costs, or `None` when the provider doesn't tell.
    plan: Option<Plan>,
}

struct Plan {
    name: String,
    monthly_price: Decimal,
    currency: String,
}

/// How a provider splits a long list into pages.
struct Paging {
    size: (&'static str, &'static str),
    page: &'static str,
    /// What the next page is called, according to this one.
    next: fn(&Value) -> Option<String>,
}

impl Paging {
    /// Reads the list that every page has under this key.
    async fn read<T: DeserializeOwned>(&self, request: &PendingRequest, key: &str) -> Result<Vec<T>, ObserveError> {
        let mut items = Vec::new();
        let mut page = None;

        loop {
            let mut request = request.clone().query([self.size]);
            if let Some(page) = &page {
                request = request.query([(self.page, page)]);
            }

            let mut answer: Value = request.await?.json()?;
            let found: Vec<T> = serde_json::from_value(answer[key].take())
                .map_err(|error| ObserveError::Refused(format!("{key}: {error}")))?;
            items.extend(found);

            let next = (self.next)(&answer);
            if next.is_none() || next == page {
                return Ok(items);
            }
            page = next;
        }
    }
}

impl Machine {
    fn server(&self) -> ObservedServer {
        ObservedServer {
            name: self.name.trim().to_lowercase(),
            address: self.addresses.iter().find(|address| is_public(address)).cloned(),
            reference: Some(self.id.clone()),
            host: None,
            host_type: Some(self.host_type),
            ownership: Some(Ownership::Paid),
            subscription_ref: self.plan.as_ref().map(|_| self.subscription_ref()),
            specs: Specs {
                is_running: Some(self.is_running),
                cpus: self.cpus,
                memory: self.memory,
                disks: self
                    .disk
                    .filter(|&size| size > 0)
                    .map(|size| Disk {
                        mount: None,
                        size,
                        used: None,
                    })
                    .into_iter()
                    .collect(),
                system: self.system.clone().filter(|system| !system.trim().is_empty()),
                addresses: self.addresses.clone(),
                ..Specs::default()
            },
        }
    }

    /// Clouds bill for a server for as long as it exists, so there is a price but no day that it ends on.
    fn subscription(&self) -> Option<ObservedSubscription> {
        let plan = self.plan.as_ref()?;

        Some(ObservedSubscription {
            reference: self.subscription_ref(),
            plan_name: format!("{} ({})", plan.name, self.name.trim().to_lowercase()),
            service_kind: match self.host_type {
                HostType::BareMetal => ServiceKind::Dedicated,
                _ => ServiceKind::Vps,
            },
            domain: None,
            billing_cycle: Some(BillingCycle::Monthly),
            cycle_months: None,
            price: plan.monthly_price.round(2),
            currency: plan.currency.clone(),
            expires_on: None,
            auto_renew: true,
        })
    }

    fn subscription_ref(&self) -> String {
        format!("server-{}", self.id)
    }
}

fn observation(machines: &[Machine], domains: Vec<ObservedDomain>) -> Observation {
    Observation {
        domains,
        servers: machines.iter().map(Machine::server).collect(),
        subscriptions: machines.iter().filter_map(Machine::subscription).collect(),
        ..Observation::default()
    }
}

/// A domain whose DNS can be hosted here, but that is registered elsewhere.
async fn hosted_domain(zone: &str, records: &[ZoneRecord], endings: &[&str]) -> ObservedDomain {
    let is_hosted_here = is_served(zone, records, endings).await;

    ObservedDomain {
        name: zone.to_owned(),
        is_registered: false,
        expires_on: None,
        auto_renew: None,
        nameservers: Vec::new(),
        records: is_hosted_here.then(|| records.iter().filter_map(ZoneRecord::for_visitors).collect()),
    }
}

/// Leaves out what has no value, because not every provider takes `null` for that.
fn filled(mut fields: Value) -> Value {
    if let Some(fields) = fields.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }

    fields
}

fn megabytes(size: u64) -> u64 {
    size * 1024 * 1024
}

fn gigabytes(size: u64) -> u64 {
    megabytes(size * 1024)
}
