use std::collections::HashMap;

use laravel::http::client::PendingRequest;
use laravel::numeric::Decimal;
use laravel::task;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    CONCURRENCY, Machine, Paging, Plan, Reserved, hosted_domain, if_readable, megabytes, observation, scheme, target,
};
use crate::models::HostType;
use crate::sources::zone::{Parts, RecordsById, edit_by_id, full_name};
use crate::sources::{
    Access, BalancedPort, Observation, ObserveError, ObservedBalancer, PublishError, ZoneRecord, api, clean,
    writing_api,
};

const URL: &str = "https://api.linode.com/v4";

const NAMESERVERS: [&str; 1] = [".linode.com"];

const PAGING: Paging = Paging {
    size: ("page_size", "500"),
    page: "page",
    next: |answer| {
        let page = answer["page"].as_u64()?;

        (page < answer["pages"].as_u64()?).then(|| (page + 1).to_string())
    },
};

#[derive(Deserialize)]
struct Instance {
    id: u64,
    label: String,
    status: String,
    #[serde(rename = "type")]
    plan: Option<String>,
    region: Option<String>,
    image: Option<String>,
    #[serde(default)]
    ipv4: Vec<String>,
    specs: Option<Sizes>,
}

/// In megabytes.
#[derive(Deserialize)]
struct Sizes {
    vcpus: Option<u32>,
    memory: Option<u64>,
    disk: Option<u64>,
}

#[derive(Deserialize)]
struct PlanType {
    id: String,
    label: String,
    price: Price,
    #[serde(default)]
    region_prices: Vec<Price>,
}

#[derive(Deserialize)]
struct Price {
    /// The place that it's different in.
    id: Option<String>,
    monthly: Option<Decimal>,
}

#[derive(Deserialize)]
struct NodeBalancer {
    id: u64,
    label: String,
    ipv4: Option<String>,
    ipv6: Option<String>,
}

/// A port that a NodeBalancer listens on.
#[derive(Deserialize)]
struct Config {
    id: u64,
    port: u16,
    protocol: String,
}

/// A backend that a port passes requests on to.
#[derive(Deserialize)]
struct Node {
    /// With the port, such as `192.168.210.120:80`.
    address: String,
    #[serde(default)]
    mode: String,
}

#[derive(Deserialize)]
struct ReservedIp {
    address: String,
    assigned_entity: Option<Entity>,
}

#[derive(Deserialize)]
struct Entity {
    id: u64,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Domain {
    id: u64,
    domain: String,
    #[serde(rename = "type")]
    role: String,
}

#[derive(Deserialize)]
struct Record {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    target: String,
    priority: Option<u16>,
    weight: Option<u16>,
    port: Option<u16>,
    tag: Option<String>,
    ttl_sec: Option<u32>,
}

#[derive(Deserialize)]
struct Created {
    id: u64,
    ttl_sec: Option<u32>,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
    domain: u64,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(URL, &access.token);
    let [instances, plans, domains, reserved] = [
        "/linode/instances",
        "/linode/types",
        "/domains",
        "/networking/reserved/ips",
    ]
    .map(|path| api.get(path));
    let (instances, plans, domains, reserved, balancers) = task::try_join!(
        PAGING.read::<Instance>(&instances, "data"),
        PAGING.read::<PlanType>(&plans, "data"),
        PAGING.read::<Domain>(&domains, "data"),
        if_readable(PAGING.read::<ReservedIp>(&reserved, "data")),
        if_readable(read_balancers(&api)),
    )?;
    let plans: HashMap<String, PlanType> = plans.into_iter().map(|plan| (plan.id.clone(), plan)).collect();

    // A slave only copies its records from another server...
    let domains = domains.into_iter().filter(|domain| domain.role == "master");
    let domains = task::map(domains, CONCURRENCY, async |domain: Domain| {
        let zone = clean(&domain.domain);
        let records = records_in(&api, domain.id, &zone).await?;
        let records: Vec<_> = records.into_iter().map(|(_, record)| record).collect();

        Ok::<_, ObserveError>(hosted_domain(&zone, &records, &NAMESERVERS).await)
    })
    .await?;
    let machines: Vec<Machine> = instances.into_iter().map(|instance| instance.machine(&plans)).collect();
    let balancers = balancers.map(|balancers| {
        let balancers = balancers.into_iter();

        balancers
            .map(|(balancer, ports)| balancer.observed(ports, &machines))
            .collect()
    });
    let reserved = reserved.into_iter().flatten().map(|reserved| Reserved {
        address: reserved.address,
        server: reserved
            .assigned_entity
            .filter(|entity| entity.kind == "linode")
            .map(|entity| entity.id.to_string()),
    });

    Ok(observation(machines, domains, reserved.collect(), balancers))
}

/// Every NodeBalancer, with the backends of each of its ports.
async fn read_balancers(api: &PendingRequest) -> Result<Vec<(NodeBalancer, Vec<(Config, Vec<Node>)>)>, ObserveError> {
    let balancers: Vec<NodeBalancer> = PAGING.read(&api.get("/nodebalancers"), "data").await?;

    task::map(balancers, CONCURRENCY, async |balancer: NodeBalancer| {
        let id = balancer.id.to_string();
        let request = api
            .get("/nodebalancers/{id}/configs")
            .url_parameters([("id", id.as_str())]);
        let configs: Vec<Config> = PAGING.read(&request, "data").await?;
        let mut ports = Vec::new();

        for config in configs {
            let request = api
                .get("/nodebalancers/{id}/configs/{config}/nodes")
                .url_parameters([("id", id.as_str()), ("config", &config.id.to_string())]);
            let nodes: Vec<Node> = PAGING.read(&request, "data").await?;
            ports.push((config, nodes));
        }

        Ok::<_, ObserveError>((balancer, ports))
    })
    .await
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let api = api(URL, &access.token);
    let records = records_in(&api, find_domain(&api, zone).await?, zone).await?;

    Ok(records.into_iter().map(|(_, record)| record).collect())
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let api = writing_api(URL, &access.token);
    let domain = find_domain(&api, zone).await?;
    let found = records_in(&api, domain, zone).await?;

    edit_by_id(&EditedZone { api, zone, domain }, &found, remove, add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = u64;

    async fn delete(&self, id: &u64) -> Result<(), PublishError> {
        self.api
            .delete("/domains/{domain}/records/{id}")
            .url_parameters([("domain", self.domain.to_string()), ("id", id.to_string())])
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let domain = self.domain.to_string();
        let created: Created = self
            .api
            .post("/domains/{domain}/records")
            .url_parameters([("domain", &domain)])
            .json(fields_of(record, self.zone)?)
            .await?
            .json()?;

        // How long it's remembered isn't always kept from the start...
        if let Some(ttl) = record.ttl
            && created.ttl_sec == Some(0)
        {
            self.api
                .put("/domains/{domain}/records/{id}")
                .url_parameters([("domain", domain), ("id", created.id.to_string())])
                .json(json!({ "ttl_sec": ttl }))
                .await?;
        }

        Ok(())
    }
}

async fn find_domain(api: &PendingRequest, zone: &str) -> Result<u64, PublishError> {
    let domains: Vec<Domain> = PAGING.read(&api.get("/domains"), "data").await?;

    domains
        .iter()
        .find(|domain| clean(&domain.domain) == zone)
        .map(|domain| domain.id)
        .ok_or(PublishError::NoZone)
}

async fn records_in(api: &PendingRequest, domain: u64, zone: &str) -> Result<Vec<(u64, ZoneRecord)>, ObserveError> {
    let request = api
        .get("/domains/{domain}/records")
        .url_parameters([("domain", domain.to_string())]);
    let records: Vec<Record> = PAGING.read(&request, "data").await?;

    Ok(records
        .into_iter()
        .map(|record| (record.id, record.in_zone(zone)))
        .collect())
}

fn fields_of(record: &ZoneRecord, zone: &str) -> Result<Value, PublishError> {
    let label = record.label(zone);
    let parts = record.parts();
    let mut fields = json!({
        "type": record.record_type,
        "name": label,
        "target": parts.data.trim_end_matches('.'),
        "ttl_sec": record.ttl.unwrap_or_default(),
    });

    match record.record_type.as_str() {
        "MX" => fields["priority"] = json!(parts.priority),
        "CAA" => fields["tag"] = json!(parts.tag),
        "SRV" => {
            // It builds the name of these out of two parts, which leaves no room for a third...
            let Some((service, protocol)) = label.split_once('.').filter(|(_, protocol)| !protocol.contains('.'))
            else {
                return Err(PublishError::Refused(
                    "Linode only takes SRV records for the domain itself.".to_owned(),
                ));
            };

            fields["name"] = json!("");
            fields["service"] = json!(service.trim_start_matches('_'));
            fields["protocol"] = json!(protocol.trim_start_matches('_'));
            fields["priority"] = json!(parts.priority);
            fields["weight"] = json!(parts.weight);
            fields["port"] = json!(parts.port);
        }
        _ => {}
    }

    Ok(fields)
}

impl Instance {
    fn machine(self, plans: &HashMap<String, PlanType>) -> Machine {
        let plan = self.plan.and_then(|plan| plans.get(&plan)).and_then(|plan| {
            let here = plan.region_prices.iter().find(|price| price.id == self.region);

            Some(Plan {
                name: plan.label.clone(),
                monthly_price: here.unwrap_or(&plan.price).monthly.clone()?,
                currency: "USD".to_owned(),
            })
        });
        let sizes = self.specs.unwrap_or(Sizes {
            vcpus: None,
            memory: None,
            disk: None,
        });

        Machine {
            id: self.id.to_string(),
            name: self.label,
            host_type: HostType::CloudInstance,
            is_running: self.status == "running",
            cpus: sizes.vcpus,
            memory: sizes.memory.map(megabytes),
            disk: sizes.disk.map(megabytes),
            system: self
                .image
                .map(|image| image.rsplit('/').next().unwrap_or_default().to_owned()),
            addresses: self.ipv4,
            plan,
        }
    }
}

impl NodeBalancer {
    fn observed(self, ports: Vec<(Config, Vec<Node>)>, machines: &[Machine]) -> ObservedBalancer {
        let ports = ports.into_iter().map(|(config, nodes)| {
            // HTTPS ends at the NodeBalancer, which passes plain HTTP on...
            let protocol = if config.protocol == "https" {
                "http"
            } else {
                &config.protocol
            };
            let targets = nodes.iter().filter(|node| node.mode != "reject").filter_map(|node| {
                let (address, port) = node.address.rsplit_once(':')?;
                let address = address.trim_matches(['[', ']']);

                target(machines, None, Some(address), scheme(protocol), port.parse().ok()?)
            });

            BalancedPort {
                targets: targets.collect(),
                protocol: config.protocol,
                port: config.port,
            }
        });

        ObservedBalancer {
            id: self.id.to_string(),
            name: self.label,
            addresses: [self.ipv4, self.ipv6].into_iter().flatten().collect(),
            ports: ports.collect(),
        }
    }
}

impl Record {
    fn in_zone(&self, zone: &str) -> ZoneRecord {
        let parts = Parts {
            // Nothing at all stands for the domain itself...
            data: if self.target.is_empty() { zone } else { &self.target }.to_owned(),
            priority: self.priority,
            weight: self.weight,
            port: self.port,
            flags: None,
            tag: self.tag.clone(),
        };

        ZoneRecord::from_parts(&full_name(&self.name, zone), &self.record_type, &parts)
            .with_ttl(self.ttl_sec.filter(|&ttl| ttl > 0))
    }
}
