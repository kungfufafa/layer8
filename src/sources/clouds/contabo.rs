use std::mem;

use laravel::http::client::{self, PendingRequest};
use laravel::str;
use laravel::task;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::{CONCURRENCY, Machine, Paging, Reserved, filled, hosted_domain, if_readable, megabytes, observation};
use crate::models::HostType;
use crate::sources::zone::{Parts, RecordsById, edit_by_id, full_name};
use crate::sources::{
    Access, Observation, ObserveError, ObservedDomain, PublishError, ZoneRecord, api, clean, retrying, writing_api,
};

const URL: &str = "https://api.contabo.com/v1";

const SIGN_IN_URL: &str = "https://auth.contabo.com/auth/realms/contabo/protocol/openid-connect/token";

const NAMESERVERS: [&str; 1] = [".contabo.net"];

/// How long a record is remembered that nobody chose a time for, which has to be filled in.
const USUAL_TTL: u32 = 3600;

const PAGING: Paging = Paging {
    size: ("size", "100"),
    page: "page",
    next: |answer| {
        let number = |path: &str| answer.pointer(path)?.as_u64();
        let page = number("/_pagination/page")?;

        (page < number("/_pagination/totalPages")?).then(|| (page + 1).to_string())
    },
};

#[derive(Deserialize)]
struct SignIn {
    access_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Instance {
    instance_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    display_name: String,
    status: String,
    ip_config: Option<Addresses>,
    #[serde(default)]
    additional_ips: Vec<Addresses>,
    cpu_cores: Option<u32>,
    ram_mb: Option<f64>,
    disk_mb: Option<f64>,
    os_type: Option<String>,
}

#[derive(Deserialize)]
struct Addresses {
    v4: Option<Address>,
}

#[derive(Deserialize)]
struct Address {
    ip: String,
}

/// An address that can be moved from one server to another.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vip {
    v4: Option<Address>,
    resource_type: Option<String>,
    resource_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Domain {
    domain: String,
    status: String,
    #[serde(default)]
    nameservers: Vec<String>,
    renewal_date: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Zone {
    zone_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    record_id: u64,
    #[serde(default)]
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    ttl: Option<u32>,
    prio: Option<u16>,
    #[serde(default)]
    data: String,
    port: Option<u16>,
    weight: Option<u16>,
    flag: Option<u8>,
    tag: Option<String>,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = signed(api(URL, &sign_in(access).await?));
    let [instances, zones, owned, vips] =
        ["/compute/instances", "/dns/zones", "/domains", "/vips"].map(|path| api.get(path));
    let (instances, zones, owned, vips) = task::try_join!(
        PAGING.read::<Instance>(&instances, "data"),
        PAGING.read::<Zone>(&zones, "data"),
        PAGING.read::<Domain>(&owned, "data"),
        if_readable(PAGING.read::<Vip>(&vips, "data")),
    )?;

    let mut domains = task::map(zones, CONCURRENCY, async |zone: Zone| {
        let zone = clean(&zone.zone_name);
        let records: Vec<_> = records_in(&api, &zone)
            .await?
            .into_iter()
            .map(|(_, record)| record)
            .collect();

        Ok::<_, ObserveError>(hosted_domain(&zone, &records, &NAMESERVERS).await)
    })
    .await?;
    for owned in owned.into_iter().filter(|domain| domain.status == "ready") {
        let owned = owned.observed();

        match domains.iter_mut().find(|domain| domain.name == owned.name) {
            Some(domain) => {
                *domain = ObservedDomain {
                    records: domain.records.take(),
                    delegated: mem::take(&mut domain.delegated),
                    ..owned
                }
            }
            None => domains.push(owned),
        }
    }

    let machines: Vec<Machine> = instances.into_iter().map(Instance::machine).collect();
    let reserved = vips.into_iter().flatten().filter_map(|vip| {
        let is_on_instance = vip.resource_type.as_deref() == Some("instances");

        Some(Reserved {
            address: vip.v4?.ip,
            server: vip.resource_id.filter(|_| is_on_instance),
        })
    });

    // Contabo rents out no load balancers...
    Ok(observation(machines, domains, reserved.collect(), Some(Vec::new())))
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let api = signed(api(URL, &sign_in(access).await?));
    let records = records_in(&api, zone).await?;

    Ok(records.into_iter().map(|(_, record)| record).collect())
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let api = signed(writing_api(URL, &sign_in(access).await?));
    let found = records_in(&api, zone).await?;

    edit_by_id(&EditedZone { api, zone }, &found, remove, add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = u64;

    async fn delete(&self, id: &u64) -> Result<(), PublishError> {
        self.api
            .delete("/dns/zones/{zone}/records/{id}")
            .url_parameters([("zone", self.zone), ("id", &id.to_string())])
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let label = record.label(self.zone);
        let parts = record.parts();

        self.api
            .post("/dns/zones/{zone}/records")
            .url_parameters([("zone", self.zone)])
            .json(filled(json!({
                "name": Some(label).filter(|label| !label.is_empty()),
                "type": record.record_type,
                "ttl": record.ttl.unwrap_or(USUAL_TTL),
                "prio": parts.priority.unwrap_or_default(),
                "data": parts.data.trim_end_matches('.'),
                "port": parts.port,
                "weight": parts.weight,
                "flag": parts.flags,
                "tag": parts.tag,
            })))
            .await?;

        Ok(())
    }
}

/// Trades the four parts that Contabo shows in its panel for a token that works for a few minutes.
async fn sign_in(access: &Access) -> Result<String, ObserveError> {
    let [client, secret, user, password] = access.parts()?;
    let answer: SignIn = retrying(client::post(SIGN_IN_URL).accept_json())
        .form([
            ("client_id", client),
            ("client_secret", secret),
            ("username", user),
            ("password", password),
            ("grant_type", "password"),
        ])
        .await?
        .json()?;

    Ok(answer.access_token)
}

fn signed(api: PendingRequest) -> PendingRequest {
    api.header("x-request-id", str::uuid().to_string())
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(u64, ZoneRecord)>, ObserveError> {
    let request = api.get("/dns/zones/{zone}/records").url_parameters([("zone", zone)]);
    let records: Vec<Record> = PAGING.read(&request, "data").await?;

    Ok(records
        .into_iter()
        .filter(|record| record.record_type != "SOA")
        .map(|record| (record.record_id, record.in_zone(zone)))
        .collect())
}

impl Domain {
    fn observed(&self) -> ObservedDomain {
        ObservedDomain {
            name: clean(&self.domain),
            is_registered: true,
            expires_on: self.renewal_date.and_then(|time| Some(time.in_tz("UTC").ok()?.date())),
            auto_renew: None,
            nameservers: self.nameservers.iter().map(|nameserver| clean(nameserver)).collect(),
            records: None,
            delegated: Vec::new(),
        }
    }
}

impl Instance {
    fn machine(self) -> Machine {
        let name = [self.display_name, self.name]
            .into_iter()
            .find(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.instance_id.to_string());

        Machine {
            id: self.instance_id.to_string(),
            name,
            host_type: HostType::Vps,
            is_running: self.status == "running",
            cpus: self.cpu_cores,
            memory: self.ram_mb.map(|size| megabytes(size as u64)),
            disk: self.disk_mb.map(|size| megabytes(size as u64)),
            system: self.os_type,
            addresses: self
                .ip_config
                .into_iter()
                .chain(self.additional_ips)
                .filter_map(|addresses| Some(addresses.v4?.ip))
                .collect(),
            plan: None,
        }
    }
}

impl Record {
    fn in_zone(&self, zone: &str) -> ZoneRecord {
        let name = clean(&self.name);
        let is_whole = name == zone || name.ends_with(&format!(".{zone}"));
        let parts = Parts {
            data: self.data.clone(),
            priority: self.prio,
            weight: self.weight,
            port: self.port,
            flags: self.flag,
            tag: self.tag.clone(),
        };

        ZoneRecord::from_parts(
            &if is_whole { name } else { full_name(&name, zone) },
            &self.record_type,
            &parts,
        )
        .with_ttl(self.ttl)
    }
}
