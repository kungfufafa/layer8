//! Providers that rent out servers by the month, and often host DNS next to it.

pub(super) mod contabo;
pub(super) mod digitalocean;
pub(super) mod hetzner;
pub(super) mod idcloudhost;
pub(super) mod linode;
pub(super) mod vultr;

use laravel::http::client::{Error, PendingRequest};
use laravel::numeric::Decimal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{BillingCycle, HostType, Ownership, ServiceKind};
use crate::sources::zone::{delegated_in, is_served};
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

/// A public address that exists apart from the server that it leads to.
struct Reserved {
    address: String,
    /// The ID of the server that has it now.
    server: Option<String>,
}

/// A load balancer, which spreads the requests to its ports over several servers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedBalancer {
    /// What the provider calls it.
    pub id: String,
    pub name: String,
    /// The addresses that it's reached at.
    pub addresses: Vec<String>,
    pub ports: Vec<BalancedPort>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BalancedPort {
    /// Such as `tcp`, `udp`, or `https`.
    pub protocol: String,
    pub port: u16,
    /// Where the requests go, written like a tunnel does, such as `http://192.0.2.10:8080`.
    pub targets: Vec<String>,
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

impl ObservedBalancer {
    /// Whether a subscription pays for a load balancer, rather than for a server.
    pub fn pays_for_one(reference: &str) -> bool {
        reference.starts_with("load-balancer-")
    }

    fn subscription_ref(id: &str) -> String {
        format!("load-balancer-{id}")
    }
}

impl BalancedPort {
    /// Whether this is only for what doesn't need a connection, which websites do.
    pub fn is_udp(&self) -> bool {
        self.protocol.eq_ignore_ascii_case("udp")
    }
}

impl Machine {
    /// Its public address, or else the first one that it has.
    fn known_address(&self) -> Option<&str> {
        let public = self.addresses.iter().find(|address| is_public(address));

        public.or(self.addresses.first()).map(String::as_str)
    }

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

fn observation(
    mut machines: Vec<Machine>,
    domains: Vec<ObservedDomain>,
    reserved: Vec<Reserved>,
    balancers: Option<Vec<ObservedBalancer>>,
) -> Observation {
    for reserved in &reserved {
        let machine = machines
            .iter_mut()
            .find(|machine| Some(&machine.id) == reserved.server.as_ref());

        if let Some(machine) = machine
            && !machine.addresses.contains(&reserved.address)
        {
            machine.addresses.push(reserved.address.clone());
        }
    }

    Observation {
        domains,
        servers: machines.iter().map(Machine::server).collect(),
        subscriptions: machines.iter().filter_map(Machine::subscription).collect(),
        balancers,
        reserved_addresses: reserved.into_iter().map(|reserved| reserved.address).collect(),
        ..Observation::default()
    }
}

/// Where a load balancer sends requests: to a server of the account, at the address that it's known by
/// here, or else to the address that the provider gave. Without either, it isn't known.
fn target(
    machines: &[Machine],
    server: Option<&str>,
    address: Option<&str>,
    scheme: &str,
    port: u16,
) -> Option<String> {
    let machine = machines.iter().find(|machine| {
        Some(machine.id.as_str()) == server
            || address.is_some_and(|address| machine.addresses.iter().any(|own| own == address))
    });
    let host = machine.and_then(Machine::known_address).or(address)?;

    Some(if host.contains(':') {
        format!("{scheme}://[{host}]:{port}")
    } else {
        format!("{scheme}://{host}:{port}")
    })
}

/// How requests are sent on, by what a provider calls the protocol of the servers behind it.
fn scheme(protocol: &str) -> &'static str {
    match protocol.to_lowercase().as_str() {
        "http" => "http",
        "https" | "http2" | "http3" => "https",
        "udp" => "udp",
        _ => "tcp",
    }
}

/// Reads what a token may not be allowed to see, or a place may not have, which is then not known rather
/// than not there. The servers are read along with it, so a token that is wrong altogether still fails.
async fn if_readable<T>(read: impl Future<Output = Result<T, ObserveError>>) -> Result<Option<T>, ObserveError> {
    match read.await {
        Ok(found) => Ok(Some(found)),
        // Linode says 401 when it's only this that isn't allowed...
        Err(ObserveError::Request(Error::Status(response))) if response.client_error() && response.status() != 429 => {
            Ok(None)
        }
        Err(error @ (ObserveError::Refused(_) | ObserveError::Request(Error::Decode(_)))) => {
            tracing::warn!(%error, "a provider answered in an unknown way");
            Ok(None)
        }
        Err(error) => Err(error),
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
        delegated: delegated_in(zone, records),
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
