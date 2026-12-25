use laravel::http::client::PendingRequest;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::task;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    CONCURRENCY, Machine, Paging, Plan, Reserved, gigabytes, hosted_domain, if_readable, observation, scheme, target,
};
use crate::models::{BillingCycle, HostType, ServiceKind};
use crate::sources::zone::{RecordsById, edit_by_id, full_name};
use crate::sources::{
    Access, BalancedPort, Observation, ObserveError, ObservedBalancer, ObservedSubscription, PublishError, ZoneRecord,
    api, clean, writing_api,
};

const URL: &str = "https://api.hetzner.cloud/v1";

const NAMESERVERS: [&str; 3] = [".ns.hetzner.com", ".ns.hetzner.de", ".second-ns.de"];

/// How often it's asked whether a change was carried out.
const LOOKS: usize = 20;

const PAGING: Paging = Paging {
    size: ("per_page", "50"),
    page: "page",
    next: |answer| Some(answer.pointer("/meta/pagination/next_page")?.as_u64()?.to_string()),
};

#[derive(Deserialize)]
struct Server {
    id: u64,
    name: String,
    status: String,
    public_net: PublicNetwork,
    #[serde(default)]
    private_net: Vec<Address>,
    server_type: ServerType,
    location: Option<Place>,
    image: Option<Image>,
}

#[derive(Deserialize)]
struct PublicNetwork {
    ipv4: Option<Address>,
}

#[derive(Deserialize)]
struct Address {
    ip: String,
}

#[derive(Deserialize)]
struct ServerType {
    name: String,
    cores: u32,
    /// In gigabytes, as is the disk.
    memory: f64,
    disk: u64,
    #[serde(default)]
    prices: Vec<Price>,
}

#[derive(Deserialize)]
struct Price {
    location: String,
    price_monthly: Amount,
}

#[derive(Deserialize)]
struct Amount {
    /// With tax, so this is what is paid in the end.
    gross: Decimal,
}

#[derive(Deserialize)]
struct Place {
    name: String,
}

#[derive(Deserialize)]
struct Image {
    description: Option<String>,
}

#[derive(Deserialize)]
struct LoadBalancer {
    id: u64,
    name: String,
    public_net: BalancerNetwork,
    location: Option<Place>,
    load_balancer_type: BalancerType,
    #[serde(default)]
    services: Vec<Service>,
    #[serde(default)]
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct BalancerNetwork {
    enabled: bool,
    ipv4: Option<BalancerAddress>,
    ipv6: Option<BalancerAddress>,
}

#[derive(Deserialize)]
struct BalancerAddress {
    ip: Option<String>,
}

#[derive(Deserialize)]
struct BalancerType {
    name: String,
    #[serde(default)]
    prices: Vec<Price>,
}

/// A port that it listens on.
#[derive(Deserialize)]
struct Service {
    protocol: String,
    listen_port: u16,
    destination_port: u16,
    http: Option<ServiceHttp>,
}

#[derive(Deserialize)]
struct ServiceHttp {
    #[serde(default)]
    certificates: Vec<u64>,
}

/// A server, an address, or the servers with certain labels, which it gives as well.
#[derive(Deserialize)]
struct Target {
    server: Option<TargetServer>,
    ip: Option<Address>,
    #[serde(default)]
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct TargetServer {
    id: u64,
    ip: Option<String>,
}

#[derive(Deserialize)]
struct FloatingIp {
    ip: String,
    #[serde(rename = "type")]
    ip_type: String,
    server: Option<u64>,
}

#[derive(Deserialize)]
struct Pricing {
    pricing: Currency,
}

#[derive(Deserialize)]
struct Currency {
    currency: String,
}

#[derive(Deserialize)]
struct Zone {
    name: String,
    mode: String,
}

/// All records with the same name and type.
#[derive(Deserialize)]
struct RecordSet {
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    ttl: Option<u32>,
    records: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    value: String,
}

/// One record in a set, as it's written there.
struct Entry {
    set: String,
    record_type: String,
    value: String,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
    /// What is still there afterwards.
    kept: Vec<ZoneRecord>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(URL, &access.token);
    let [servers, zones, balancers, floating] =
        ["/servers", "/zones", "/load_balancers", "/floating_ips"].map(|path| api.get(path));
    let (servers, zones, balancers, floating) = task::try_join!(
        PAGING.read::<Server>(&servers, "servers"),
        PAGING.read::<Zone>(&zones, "zones"),
        if_readable(PAGING.read::<LoadBalancer>(&balancers, "load_balancers")),
        if_readable(PAGING.read::<FloatingIp>(&floating, "floating_ips")),
    )?;
    let pricing: Pricing = api.get("/pricing").await?.json()?;

    // The records of a secondary zone are copied from another server...
    let zones = zones.into_iter().filter(|zone| zone.mode == "primary");
    let domains = task::map(zones, CONCURRENCY, async |zone: Zone| {
        let zone = clean(&zone.name);
        let records: Vec<_> = records_in(&api, &zone)
            .await?
            .into_iter()
            .map(|(_, record)| record)
            .collect();

        Ok::<_, ObserveError>(hosted_domain(&zone, &records, &NAMESERVERS).await)
    })
    .await?;
    let machines: Vec<Machine> = servers
        .into_iter()
        .filter(|server| server.status != "deleting")
        .map(|server| server.machine(&pricing.pricing.currency))
        .collect();
    let currency = &pricing.pricing.currency;
    let paid: Vec<ObservedSubscription> = balancers
        .iter()
        .flatten()
        .filter_map(|balancer| balancer.subscription(currency))
        .collect();
    let balancers = balancers.map(|balancers| {
        let balancers = balancers.into_iter();

        balancers.map(|balancer| balancer.observed(&machines)).collect()
    });
    // An IPv6 one is a whole network rather than an address...
    let floating = floating
        .into_iter()
        .flatten()
        .filter(|floating| floating.ip_type == "ipv4");
    let reserved = floating.map(|floating| Reserved {
        address: floating.ip,
        server: floating.server.map(|id| id.to_string()),
    });

    let mut observation = observation(machines, domains, reserved.collect(), balancers);
    observation.subscriptions.extend(paid);

    Ok(observation)
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let records = records_in(&api(URL, &access.token), zone).await?;

    Ok(records.into_iter().map(|(_, record)| record).collect())
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let api = writing_api(URL, &access.token);
    let found = records_in(&api, zone).await?;
    let kept = found
        .iter()
        .map(|(_, record)| record.clone())
        .filter(|record| !remove.iter().any(|removed| removed.is_same(record)))
        .collect();

    edit_by_id(&EditedZone { api, zone, kept }, &found, remove, add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = Entry;

    async fn delete(&self, entry: &Entry) -> Result<(), PublishError> {
        let request = self
            .api
            .post("/zones/{zone}/rrsets/{name}/{type}/actions/remove_records")
            .url_parameters([("zone", self.zone), ("name", &entry.set), ("type", &entry.record_type)])
            .json(json!({ "records": [{ "value": entry.value }] }));

        carry_out(&self.api, request).await
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let label = record.label(self.zone);
        let label = if label.is_empty() { "@" } else { label };
        // All records in a set share one TTL, which can't be changed along the way...
        let has_set = self
            .kept
            .iter()
            .any(|other| (&other.name, &other.record_type) == (&record.name, &record.record_type));
        let request = self
            .api
            .post("/zones/{zone}/rrsets/{name}/{type}/actions/add_records")
            .url_parameters([("zone", self.zone), ("name", label), ("type", &record.record_type)])
            .json(json!({
                "ttl": record.ttl.filter(|_| !has_set),
                "records": [{ "value": record.quoted_content() }],
            }));

        carry_out(&self.api, request).await
    }
}

/// Waits until a change is done, because the zone can't be changed again before that.
async fn carry_out(api: &PendingRequest, request: PendingRequest) -> Result<(), PublishError> {
    let mut answer: Value = request.await?.json()?;

    for _ in 0..LOOKS {
        let action = &answer["action"];

        match action["status"].as_str() {
            Some("running") => {}
            Some("error") => {
                let reason = action.pointer("/error/message").and_then(Value::as_str);

                return Err(PublishError::Refused(reason.unwrap_or_default().to_owned()));
            }
            _ => return Ok(()),
        }

        let id = action["id"].to_string();
        task::sleep(250.milliseconds()).await;
        answer = api
            .get("/zones/actions/{id}")
            .url_parameters([("id", id)])
            .await?
            .json()?;
    }

    Ok(())
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(Entry, ZoneRecord)>, ObserveError> {
    let request = api.get("/zones/{zone}/rrsets").url_parameters([("zone", zone)]);
    let sets: Vec<RecordSet> = PAGING.read(&request, "rrsets").await?;

    Ok(sets
        .into_iter()
        .filter(|set| set.record_type != "SOA")
        .flat_map(|set| {
            let name = full_name(&set.name, zone);

            set.records.into_iter().map(move |record| {
                let content = absolute(&record.value, &set.record_type, zone);
                let found = ZoneRecord::new(&name, &set.record_type, &content).with_ttl(set.ttl);
                let entry = Entry {
                    set: set.name.clone(),
                    record_type: set.record_type.clone(),
                    value: record.value,
                };

                (entry, found)
            })
        })
        .collect())
}

/// A name without a dot at the end is one below the domain.
fn absolute(value: &str, record_type: &str, zone: &str) -> String {
    let leads_to_name = matches!(record_type, "CNAME" | "MX" | "NS" | "SRV");

    match value.rsplit_once(' ') {
        _ if !leads_to_name || value.ends_with('.') => value.to_owned(),
        Some((numbers, "@")) => format!("{numbers} {zone}"),
        None if value == "@" => zone.to_owned(),
        _ => format!("{value}.{zone}"),
    }
}

impl LoadBalancer {
    fn observed(self, machines: &[Machine]) -> ObservedBalancer {
        let addresses = [self.public_net.ipv4, self.public_net.ipv6].into_iter().flatten();
        let targets: Vec<&Target> = self
            .targets
            .iter()
            .flat_map(|target| std::iter::once(target).chain(&target.targets))
            .collect();
        let ports = self.services.iter().map(|service| {
            // HTTPS ends here when it has a certificate, and is passed on as it is otherwise...
            let ends_here = service.http.as_ref().is_some_and(|http| !http.certificates.is_empty());
            let protocol = if service.protocol == "https" && ends_here {
                "http"
            } else {
                &service.protocol
            };

            BalancedPort {
                protocol: service.protocol.clone(),
                port: service.listen_port,
                targets: targets
                    .iter()
                    .filter_map(|found| {
                        let server = found.server.as_ref().map(|server| server.id.to_string());
                        let address = found.ip.as_ref().map(|ip| &ip.ip);
                        let address = address.or(found.server.as_ref().and_then(|server| server.ip.as_ref()));

                        target(
                            machines,
                            server.as_deref(),
                            address.map(String::as_str),
                            scheme(protocol),
                            service.destination_port,
                        )
                    })
                    .collect(),
            }
        });

        ObservedBalancer {
            id: self.id.to_string(),
            name: self.name,
            addresses: addresses
                .filter_map(|address| address.ip)
                .filter(|_| self.public_net.enabled)
                .collect(),
            ports: ports.collect(),
        }
    }

    /// What it costs where it is, just like a server.
    fn subscription(&self, currency: &str) -> Option<ObservedSubscription> {
        let location = &self.location.as_ref()?.name;
        let price = self
            .load_balancer_type
            .prices
            .iter()
            .find(|price| &price.location == location)?;

        Some(ObservedSubscription {
            reference: ObservedBalancer::subscription_ref(&self.id.to_string()),
            plan_name: format!(
                "{} ({})",
                self.load_balancer_type.name.to_uppercase(),
                self.name.trim().to_lowercase()
            ),
            service_kind: ServiceKind::CloudResource,
            domain: None,
            billing_cycle: Some(BillingCycle::Monthly),
            cycle_months: None,
            price: price.price_monthly.gross.round(2),
            currency: currency.to_uppercase(),
            expires_on: None,
            auto_renew: true,
        })
    }
}

impl Server {
    fn machine(self, currency: &str) -> Machine {
        let location = self.location.map(|location| location.name);
        let price = self
            .server_type
            .prices
            .into_iter()
            .find(|price| Some(&price.location) == location.as_ref());

        Machine {
            id: self.id.to_string(),
            name: self.name,
            host_type: HostType::CloudInstance,
            is_running: self.status == "running",
            cpus: Some(self.server_type.cores),
            memory: Some((self.server_type.memory * gigabytes(1) as f64) as u64),
            disk: Some(gigabytes(self.server_type.disk)),
            system: self.image.and_then(|image| image.description),
            addresses: self
                .public_net
                .ipv4
                .into_iter()
                .chain(self.private_net)
                .map(|address| address.ip)
                .collect(),
            plan: price.map(|price| Plan {
                name: self.server_type.name.to_uppercase(),
                monthly_price: price.price_monthly.gross,
                currency: currency.to_uppercase(),
            }),
        }
    }
}
