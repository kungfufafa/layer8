use std::collections::HashMap;

use laravel::http::client::PendingRequest;
use laravel::numeric::Decimal;
use laravel::task;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{CONCURRENCY, Machine, Paging, Plan, filled, gigabytes, hosted_domain, megabytes, observation};
use crate::models::HostType;
use crate::sources::zone::{RecordsById, edit_by_id, full_name};
use crate::sources::{Access, Observation, ObserveError, PublishError, ZoneRecord, api, clean, writing_api};

const URL: &str = "https://api.vultr.com/v2";

const NAMESERVERS: [&str; 1] = [".vultr.com"];

const PAGING: Paging = Paging {
    size: ("per_page", "500"),
    page: "cursor",
    next: |answer| {
        let next = answer.pointer("/meta/links/next")?.as_str()?;

        (!next.is_empty()).then(|| next.to_owned())
    },
};

/// A virtual server, or a physical one, which tells its sizes as text.
#[derive(Deserialize)]
struct Instance {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    hostname: String,
    os: Option<String>,
    status: Option<String>,
    power_status: Option<String>,
    main_ip: Option<String>,
    internal_ip: Option<String>,
    #[serde(alias = "cpu_count")]
    vcpu_count: Option<u32>,
    #[serde(default)]
    ram: Value,
    #[serde(default)]
    disk: Value,
    plan: String,
}

#[derive(Deserialize)]
struct Price {
    id: String,
    monthly_cost: Decimal,
}

#[derive(Deserialize)]
struct Domain {
    domain: String,
}

#[derive(Deserialize)]
struct Record {
    id: String,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    data: String,
    priority: Option<i32>,
    ttl: Option<u32>,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(URL, &access.token);
    let [instances, metals, plans, metal_plans, domains] =
        ["/instances", "/bare-metals", "/plans", "/plans-metal", "/domains"].map(|path| api.get(path));
    let (instances, metals, plans, metal_plans, domains) = task::try_join!(
        PAGING.read::<Instance>(&instances, "instances"),
        PAGING.read::<Instance>(&metals, "bare_metals"),
        PAGING.read::<Price>(&plans, "plans"),
        PAGING.read::<Price>(&metal_plans, "plans_metal"),
        PAGING.read::<Domain>(&domains, "domains"),
    )?;
    let prices: HashMap<String, Decimal> = plans
        .into_iter()
        .chain(metal_plans)
        .map(|plan| (plan.id, plan.monthly_cost))
        .collect();

    let domains = task::map(domains, CONCURRENCY, async |domain: Domain| {
        let zone = clean(&domain.domain);
        let records: Vec<_> = records_in(&api, &zone)
            .await?
            .into_iter()
            .map(|(_, record)| record)
            .collect();

        Ok::<_, ObserveError>(hosted_domain(&zone, &records, &NAMESERVERS).await)
    })
    .await?;
    let machines: Vec<Machine> = instances
        .into_iter()
        .map(|instance| instance.machine(HostType::CloudInstance, &prices))
        .chain(
            metals
                .into_iter()
                .map(|metal| metal.machine(HostType::BareMetal, &prices)),
        )
        .collect();

    Ok(observation(&machines, domains))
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
    // It refuses records with the same name and type that aren't remembered equally long...
    let add: Vec<_> = add
        .iter()
        .map(|record| {
            let beside = found
                .iter()
                .find(|(_, other)| (&other.name, &other.record_type) == (&record.name, &record.record_type));

            record
                .clone()
                .with_ttl(beside.map_or(record.ttl, |(_, other)| other.ttl))
        })
        .collect();

    edit_by_id(&EditedZone { api, zone }, &found, remove, &add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = String;

    async fn delete(&self, id: &String) -> Result<(), PublishError> {
        self.api
            .delete("/domains/{domain}/records/{id}")
            .url_parameters([("domain", self.zone), ("id", id)])
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        // Only the priority is apart, and the rest is still written as one text...
        let content = match record.record_type.as_str() {
            // Quotes may only be at the very beginning and end, however long it is...
            "TXT" => format!("\"{}\"", record.content),
            "CAA" => record.quoted_content(),
            _ => record.content.clone(),
        };
        let (priority, data) = match record.record_type.as_str() {
            "MX" | "SRV" => content.split_once(' ').unwrap_or(("0", &content)),
            _ => ("0", content.as_str()),
        };

        self.api
            .post("/domains/{domain}/records")
            .url_parameters([("domain", self.zone)])
            .json(filled(json!({
                "name": record.label(self.zone),
                "type": record.record_type,
                "data": data,
                "ttl": record.ttl,
                "priority": priority.parse::<u16>().unwrap_or_default(),
            })))
            .await?;

        Ok(())
    }
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(String, ZoneRecord)>, ObserveError> {
    let request = api.get("/domains/{domain}/records").url_parameters([("domain", zone)]);
    let records: Vec<Record> = PAGING.read(&request, "records").await?;

    Ok(records
        .into_iter()
        .filter(|record| record.record_type != "SOA")
        .map(|record| {
            let content = match record.record_type.as_str() {
                "MX" | "SRV" => format!("{} {}", record.priority.unwrap_or_default().max(0), record.data),
                _ => record.data,
            };
            let found = ZoneRecord::new(&full_name(&record.name, zone), &record.record_type, &content);

            (record.id, found.with_ttl(record.ttl))
        })
        .collect())
}

impl Instance {
    fn machine(self, host_type: HostType, prices: &HashMap<String, Decimal>) -> Machine {
        let name = [self.label, self.hostname]
            .into_iter()
            .find(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.id.clone());

        Machine {
            id: self.id,
            name,
            host_type,
            // A physical server only has the first of these...
            is_running: self.status.as_deref() == Some("active")
                && self.power_status.is_none_or(|status| status == "running"),
            cpus: self.vcpu_count,
            memory: first_number(&self.ram).map(megabytes),
            disk: first_number(&self.disk).map(gigabytes),
            system: self.os,
            addresses: [self.main_ip, self.internal_ip]
                .into_iter()
                .flatten()
                .filter(|address| !matches!(address.as_str(), "" | "0.0.0.0"))
                .collect(),
            plan: prices.get(&self.plan).map(|price| Plan {
                name: self.plan,
                monthly_price: price.clone(),
                currency: "USD".to_owned(),
            }),
        }
    }
}

/// Reads a size such as `32768`, `"32768 MB"`, or `"240 GB"`. Several disks, such as `"2x 240GB SSD"`,
/// can hold the same data or not, so nothing is said about those.
fn first_number(size: &Value) -> Option<u64> {
    match size {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.split_whitespace().next()?.parse().ok(),
        _ => None,
    }
}
