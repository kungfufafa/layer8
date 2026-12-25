use laravel::http::client::PendingRequest;
use laravel::task;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use url::Url;

use super::{CONCURRENCY, is_served_by};
use crate::sources::zone::{Parts, RecordsById, delegated_in, edit_by_id, full_name};
use crate::sources::{
    Access, Observation, ObserveError, ObservedDomain, PublishError, ZoneRecord, api, clean, writing_api,
};

const URL: &str = "https://api.godaddy.com/v3/domains";

const NAMESERVERS: &str = ".domaincontrol.com";

/// How long a record is remembered that nobody chose a time for, and the times that it can choose from.
const USUAL_TTL: u32 = 3600;
const SHORTEST_TTL: u32 = 600;
const LONGEST_TTL: u32 = 86_400;

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    #[serde(default)]
    links: Vec<Link>,
}

#[derive(Deserialize)]
struct Link {
    rel: String,
    href: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Domain {
    domain: String,
    expires_at: Option<Timestamp>,
    auto_renew: Option<bool>,
    #[serde(default)]
    name_servers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    record_id: String,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    data: String,
    ttl: Option<u32>,
    priority: Option<u16>,
    weight: Option<u16>,
    port: Option<u16>,
    service: Option<String>,
    protocol: Option<String>,
    flag: Option<u8>,
    tag: Option<String>,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(URL, &access.token);
    let registered = api
        .get("/domain-names")
        .query([("lifecycleGroups", "REGISTERED"), ("pageSize", "100")]);
    let found: Vec<Domain> = all_pages(&registered).await?;

    let domains = task::map(found, CONCURRENCY, async |domain: Domain| {
        let name = clean(&domain.domain);
        let nameservers: Vec<String> = domain.name_servers.iter().map(|nameserver| clean(nameserver)).collect();
        let is_hosted_here = is_served_by(&nameservers, NAMESERVERS);
        let records: Vec<_> = if is_hosted_here {
            records_in(&api, &name)
                .await?
                .into_iter()
                .map(|(_, record)| record)
                .collect()
        } else {
            Vec::new()
        };

        Ok::<_, ObserveError>(ObservedDomain {
            is_registered: true,
            expires_on: domain.expires_at.and_then(|time| Some(time.in_tz("UTC").ok()?.date())),
            auto_renew: domain.auto_renew,
            nameservers,
            records: is_hosted_here.then(|| records.iter().filter_map(ZoneRecord::for_visitors).collect()),
            delegated: delegated_in(&name, &records),
            name,
        })
    })
    .await?;

    Ok(Observation {
        domains,
        ..Observation::default()
    })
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
    type Id = String;

    async fn delete(&self, id: &String) -> Result<(), PublishError> {
        self.api
            .delete("/zones/{zone}/dns-records/{id}")
            .url_parameters([("zone", self.zone), ("id", id.as_str())])
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let parts = record.parts();
        let (service, protocol, label) = match record.record_type.as_str() {
            "SRV" => split_service(record.label(self.zone)),
            _ => (None, None, record.label(self.zone)),
        };
        let mut fields = json!({
            "name": if label.is_empty() { "@" } else { label },
            "type": record.record_type,
            "data": record.target().unwrap_or(&parts.data),
            "ttl": record.ttl.unwrap_or(USUAL_TTL).clamp(SHORTEST_TTL, LONGEST_TTL),
        });
        let extras = [
            ("priority", json!(parts.priority)),
            ("weight", json!(parts.weight)),
            ("port", json!(parts.port)),
            ("service", json!(service)),
            ("protocol", json!(protocol)),
            ("flag", json!(parts.flags)),
            ("tag", json!(parts.tag)),
        ];
        for (name, value) in extras.into_iter().filter(|(_, value)| !value.is_null()) {
            fields[name] = value;
        }

        self.api
            .post("/zones/{zone}/dns-records")
            .url_parameters([("zone", self.zone)])
            .json(fields)
            .await?;

        Ok(())
    }
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(String, ZoneRecord)>, ObserveError> {
    let request = api
        .get("/zones/{zone}/dns-records")
        .url_parameters([("zone", zone)])
        .query([("pageSize", "100")]);
    let records: Vec<Record> = all_pages(&request).await?;

    Ok(records
        .into_iter()
        .filter(|record| record.record_type != "SOA")
        .map(|record| (record.record_id.clone(), record.in_zone(zone)))
        .collect())
}

/// Every page says what to ask for to get the next one.
async fn all_pages<T: DeserializeOwned>(request: &PendingRequest) -> Result<Vec<T>, ObserveError> {
    let mut items = Vec::new();
    let mut following: Vec<(String, String)> = Vec::new();

    loop {
        let page: Page<T> = request.clone().query(following.clone()).await?.json()?;
        let next = page.links.iter().find(|link| link.rel == "next");
        let next = next.and_then(|link| Url::parse(URL).ok()?.join(&link.href).ok());
        items.extend(page.items);

        let asked = following;
        following = next
            .iter()
            .flat_map(|next| next.query_pairs())
            .filter(|(name, _)| !matches!(name.as_ref(), "pageSize" | "lifecycleGroups"))
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();

        if following.is_empty() || following == asked {
            return Ok(items);
        }
    }
}

/// Takes the first two parts off a name such as `_sip._tcp.office`.
fn split_service(label: &str) -> (Option<&str>, Option<&str>, &str) {
    let mut parts = label.splitn(3, '.');

    (parts.next(), parts.next(), parts.next().unwrap_or_default())
}

impl Record {
    fn in_zone(&self, zone: &str) -> ZoneRecord {
        let name = full_name(&self.name, zone);
        let name = match (&self.service, &self.protocol) {
            (Some(service), Some(protocol)) if !name.starts_with(service.as_str()) => {
                format!("{service}.{protocol}.{name}")
            }
            _ => name,
        };
        let parts = Parts {
            data: if self.data == "@" { zone } else { &self.data }.to_owned(),
            priority: self.priority,
            weight: self.weight,
            port: self.port,
            flags: self.flag,
            tag: self.tag.clone(),
        };

        ZoneRecord::from_parts(&name, &self.record_type, &parts).with_ttl(self.ttl)
    }
}
