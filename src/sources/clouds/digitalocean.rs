use laravel::http::client::PendingRequest;
use laravel::numeric::Decimal;
use laravel::task;
use serde::Deserialize;
use serde_json::json;
use url::Url;

use super::{
    CONCURRENCY, Machine, Paging, Plan, Reserved, filled, gigabytes, hosted_domain, if_readable, megabytes,
    observation, scheme, target,
};
use crate::models::HostType;
use crate::sources::zone::{Parts, RecordsById, edit_by_id, full_name};
use crate::sources::{
    Access, BalancedPort, Observation, ObserveError, ObservedBalancer, PublishError, ZoneRecord, api, clean,
    writing_api,
};

const URL: &str = "https://api.digitalocean.com/v2";

const NAMESERVERS: [&str; 1] = [".digitalocean.com"];

const PAGING: Paging = Paging {
    size: ("per_page", "200"),
    page: "page",
    next: |answer| {
        let next = Url::parse(answer.pointer("/links/pages/next")?.as_str()?).ok()?;

        next.query_pairs()
            .find(|(name, _)| name == "page")
            .map(|(_, page)| page.into_owned())
    },
};

#[derive(Deserialize)]
struct Droplet {
    id: u64,
    name: String,
    status: String,
    vcpus: Option<u32>,
    /// In megabytes.
    memory: Option<u64>,
    /// In gigabytes.
    disk: Option<u64>,
    image: Option<Image>,
    size: Option<Size>,
    networks: Option<Networks>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct Image {
    name: Option<String>,
    distribution: Option<String>,
}

#[derive(Deserialize)]
struct Size {
    slug: String,
    price_monthly: Decimal,
}

#[derive(Deserialize)]
struct Networks {
    #[serde(default)]
    v4: Vec<Network>,
}

#[derive(Deserialize)]
struct Network {
    ip_address: String,
}

#[derive(Deserialize)]
struct Domain {
    name: String,
}

#[derive(Deserialize)]
struct LoadBalancer {
    id: String,
    name: String,
    #[serde(default)]
    ip: String,
    ipv6: Option<String>,
    #[serde(default)]
    forwarding_rules: Vec<ForwardingRule>,
    #[serde(default)]
    droplet_ids: Vec<u64>,
    /// The droplets with this tag are the ones behind it.
    tag: Option<String>,
}

#[derive(Deserialize)]
struct ForwardingRule {
    entry_protocol: String,
    entry_port: u16,
    target_protocol: String,
    target_port: u16,
}

#[derive(Deserialize)]
struct ReservedIp {
    ip: String,
    droplet: Option<Assigned>,
}

#[derive(Deserialize)]
struct Assigned {
    id: u64,
}

#[derive(Deserialize)]
struct Record {
    id: u64,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    data: String,
    ttl: Option<u32>,
    priority: Option<u16>,
    weight: Option<u16>,
    port: Option<u16>,
    flags: Option<u8>,
    tag: Option<String>,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(URL, &access.token);
    let [droplets, domains, balancers, reserved] =
        ["/droplets", "/domains", "/load_balancers", "/reserved_ips"].map(|path| api.get(path));
    let (droplets, domains, balancers, reserved) = task::try_join!(
        PAGING.read::<Droplet>(&droplets, "droplets"),
        PAGING.read::<Domain>(&domains, "domains"),
        if_readable(PAGING.read::<LoadBalancer>(&balancers, "load_balancers")),
        if_readable(PAGING.read::<ReservedIp>(&reserved, "reserved_ips")),
    )?;
    let domains = task::map(domains, CONCURRENCY, async |domain: Domain| {
        let zone = clean(&domain.name);
        let records: Vec<_> = records_in(&api, &zone)
            .await?
            .into_iter()
            .map(|(_, record)| record)
            .collect();

        Ok::<_, ObserveError>(hosted_domain(&zone, &records, &NAMESERVERS).await)
    })
    .await?;
    let droplets: Vec<Droplet> = droplets
        .into_iter()
        .filter(|droplet| droplet.status != "archive")
        .collect();
    let tagged: Vec<(u64, Vec<String>)> = droplets
        .iter()
        .map(|droplet| (droplet.id, droplet.tags.clone()))
        .collect();
    let machines: Vec<Machine> = droplets.into_iter().map(Droplet::machine).collect();
    let balancers = balancers.map(|balancers| {
        let balancers = balancers.into_iter();

        balancers
            .map(|balancer| balancer.observed(&machines, &tagged))
            .collect()
    });
    let reserved = reserved.into_iter().flatten().map(|reserved| Reserved {
        address: reserved.ip,
        server: reserved.droplet.map(|droplet| droplet.id.to_string()),
    });

    Ok(observation(machines, domains, reserved.collect(), balancers))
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

    edit_by_id(&EditedZone { api, zone }, &found, remove, add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = u64;

    async fn delete(&self, id: &u64) -> Result<(), PublishError> {
        self.api
            .delete("/domains/{domain}/records/{id}")
            .url_parameters([("domain", self.zone), ("id", &id.to_string())])
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let label = record.label(self.zone);
        let mut parts = record.parts();
        // It wants a dot at the end here too, although it never shows one...
        if record.record_type == "CAA" {
            parts.data.push('.');
        }

        self.api
            .post("/domains/{domain}/records")
            .url_parameters([("domain", self.zone)])
            .json(filled(json!({
                "type": record.record_type,
                "name": if label.is_empty() { "@" } else { label },
                "data": parts.data,
                "ttl": record.ttl,
                "priority": parts.priority,
                "weight": parts.weight,
                "port": parts.port,
                "flags": parts.flags,
                "tag": parts.tag,
            })))
            .await?;

        Ok(())
    }
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(u64, ZoneRecord)>, ObserveError> {
    let request = api.get("/domains/{domain}/records").url_parameters([("domain", zone)]);
    let records: Vec<Record> = PAGING.read(&request, "domain_records").await?;

    Ok(records
        .into_iter()
        .filter(|record| record.record_type != "SOA")
        .map(|record| (record.id, record.in_zone(zone)))
        .collect())
}

impl Droplet {
    fn machine(self) -> Machine {
        let system = self.image.map(|image| {
            let parts = [image.distribution, image.name].into_iter().flatten();

            parts.collect::<Vec<_>>().join(" ")
        });

        Machine {
            id: self.id.to_string(),
            name: self.name,
            host_type: HostType::CloudInstance,
            is_running: self.status == "active",
            cpus: self.vcpus,
            memory: self.memory.map(megabytes),
            disk: self.disk.map(gigabytes),
            system,
            addresses: self
                .networks
                .into_iter()
                .flat_map(|networks| networks.v4)
                .map(|network| network.ip_address)
                .collect(),
            plan: self.size.map(|size| Plan {
                name: size.slug,
                monthly_price: size.price_monthly,
                currency: "USD".to_owned(),
            }),
        }
    }
}

impl LoadBalancer {
    /// The droplets behind it are listed, or have its tag.
    fn observed(self, machines: &[Machine], tagged: &[(u64, Vec<String>)]) -> ObservedBalancer {
        let mut droplets = self.droplet_ids;
        if let Some(tag) = &self.tag {
            let with_tag = tagged.iter().filter(|(_, tags)| tags.contains(tag)).map(|(id, _)| *id);
            droplets.extend(with_tag);
        }
        droplets.sort_unstable();
        droplets.dedup();

        ObservedBalancer {
            id: self.id,
            name: self.name,
            addresses: [Some(self.ip), self.ipv6]
                .into_iter()
                .flatten()
                .filter(|address| !address.is_empty())
                .collect(),
            ports: self
                .forwarding_rules
                .into_iter()
                .map(|rule| BalancedPort {
                    protocol: rule.entry_protocol,
                    port: rule.entry_port,
                    targets: droplets
                        .iter()
                        .filter_map(|id| {
                            let id = id.to_string();
                            target(
                                machines,
                                Some(&id),
                                None,
                                scheme(&rule.target_protocol),
                                rule.target_port,
                            )
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

impl Record {
    fn in_zone(&self, zone: &str) -> ZoneRecord {
        let parts = Parts {
            // This also stands for the domain itself in what a record leads to...
            data: if self.data == "@" { zone } else { &self.data }.to_owned(),
            priority: self.priority,
            weight: self.weight,
            port: self.port,
            flags: self.flags,
            tag: self.tag.clone(),
        };

        ZoneRecord::from_parts(&full_name(&self.name, zone), &self.record_type, &parts).with_ttl(self.ttl)
    }
}
