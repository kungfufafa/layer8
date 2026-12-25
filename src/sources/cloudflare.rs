mod edge;

use laravel::http::client::{Error, PendingRequest};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::sources::publish::{PublishError, RecordChange, Step};
use crate::sources::{Observation, ObservedDomain, ObservedRecord, ZoneRecord, api, normalize_target, writing_api};

const URL: &str = "https://api.cloudflare.com/client/v4";

#[derive(Deserialize)]
struct Page<T> {
    result: Vec<T>,
    result_info: Option<PageInfo>,
}

#[derive(Deserialize)]
struct PageInfo {
    total_pages: Option<u32>,
    /// Some lists only tell how many items there are.
    total_count: Option<u32>,
    per_page: Option<u32>,
}

#[derive(Deserialize)]
struct Zone {
    id: String,
    name: String,
    #[serde(rename = "type")]
    setup: String,
    #[serde(default)]
    name_servers: Vec<String>,
    account: Option<Owner>,
}

/// The account that a domain is in, of which a token can see several.
#[derive(Deserialize)]
struct Owner {
    id: String,
}

#[derive(Deserialize)]
struct Record {
    id: String,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    content: String,
    proxied: Option<bool>,
    ttl: Option<u32>,
    priority: Option<u16>,
    /// The parts of a record that has several, such as SRV.
    data: Option<Value>,
}

pub async fn observe(token: &str) -> Result<Observation, Error> {
    let api = api(URL, token);
    // Other zones aren't in use yet...
    let zones: Vec<Zone> = all_pages(&api.get("/zones").query([("status", "active"), ("per_page", "50")])).await?;
    let accounts = zones.iter().filter_map(|zone| Some(zone.account.as_ref()?.id.clone()));
    let (accounts, ids) = (accounts.collect(), zones.iter().map(|zone| zone.id.clone()).collect());
    // The DNS of the rest is hosted elsewhere, or only partly served by Cloudflare...
    let hosted = zones.into_iter().filter(|zone| zone.setup == "full");

    let (domains, edge) = task::try_join!(
        task::map(hosted, 4, async |zone: Zone| observe_domain(&api, zone).await),
        edge::observe(&api, accounts, ids),
    )?;

    Ok(Observation {
        domains,
        edge,
        ..Observation::default()
    })
}

async fn observe_domain(api: &PendingRequest, zone: Zone) -> Result<ObservedDomain, Error> {
    let records = records_of(api, &zone).await?;

    Ok(ObservedDomain {
        name: zone.name.to_lowercase(),
        is_registered: false,
        expires_on: None,
        auto_renew: None,
        nameservers: zone.name_servers,
        records: Some(
            records
                .iter()
                .filter_map(|record| {
                    ObservedRecord::new(&record.name, &record.record_type, &record.content, record.proxied)
                })
                .collect(),
        ),
    })
}

pub async fn publish(token: &str, change: &RecordChange) -> Result<(), PublishError> {
    let api = writing_api(URL, token);
    let zone = find_zone(&api, &change.zone).await?;

    let records: Vec<Record> = all_pages(
        &api.get("/zones/{zone}/dns_records")
            .url_parameters([("zone", zone.id.as_str())])
            .query([
                ("name.exact", change.hostname.as_str()),
                ("type", change.record_type.as_str()),
                ("per_page", "100"),
            ]),
    )
    .await?;
    let targets: Vec<_> = records.iter().map(|record| normalize_target(&record.content)).collect();

    let mut fields = json!({ "type": change.record_type, "name": change.hostname, "content": change.after });
    if let Some(proxied) = change.proxied {
        fields["proxied"] = json!(proxied);
    }

    let one = |record: &Record| [("zone", zone.id.clone()), ("record", record.id.clone())];

    match change.step(&targets)? {
        Step::Add => {
            // A TTL of 1 leaves it up to Cloudflare...
            fields["ttl"] = json!(1);
            api.post("/zones/{zone}/dns_records")
                .url_parameters([("zone", zone.id.as_str())])
                .json(fields)
                .await?;
        }
        Step::Remove(index) => {
            api.delete("/zones/{zone}/dns_records/{record}")
                .url_parameters(one(&records[index]))
                .await?;
        }
        Step::Keep(index) if change.proxied.is_none() || change.proxied == records[index].proxied => {}
        Step::Keep(index) | Step::Replace(index) => {
            let record = &records[index];
            fields["ttl"] = json!(record.ttl.unwrap_or(1));
            api.patch("/zones/{zone}/dns_records/{record}")
                .url_parameters(one(record))
                .json(fields)
                .await?;
        }
        Step::Nothing => {}
    }

    Ok(())
}

pub async fn read_zone(token: &str, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let api = api(URL, token);
    let zone = find_zone(&api, zone).await?;

    Ok(records_of(&api, &zone).await?.iter().map(Record::in_zone).collect())
}

pub async fn edit_zone(token: &str, zone: &str, remove: &[ZoneRecord], add: &[ZoneRecord]) -> Result<(), PublishError> {
    let api = writing_api(URL, token);
    let zone = find_zone(&api, zone).await?;
    let deletes: Vec<_> = records_of(&api, &zone)
        .await?
        .iter()
        .filter(|record| remove.iter().any(|removed| removed.is_same(&record.in_zone())))
        .map(|record| json!({ "id": record.id }))
        .collect();
    let posts: Vec<_> = add.iter().map(fields_of).collect();

    // All of it is carried out, or nothing...
    api.post("/zones/{zone}/dns_records/batch")
        .url_parameters([("zone", zone.id.as_str())])
        .json(json!({ "deletes": deletes, "posts": posts }))
        .await?;

    Ok(())
}

impl PageInfo {
    fn pages(&self) -> Option<u32> {
        self.total_pages
            .or_else(|| Some(self.total_count?.div_ceil(self.per_page.filter(|size| *size > 0)?)))
    }
}

impl Record {
    fn in_zone(&self) -> ZoneRecord {
        let part = |name: &str| match &self.data.as_ref()?[name] {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        };
        let parts = |names: &[&str]| {
            Some(
                names
                    .iter()
                    .map(|name| part(name))
                    .collect::<Option<Vec<_>>>()?
                    .join(" "),
            )
        };

        let content = match self.record_type.as_str() {
            "MX" => self.priority.map(|priority| format!("{priority} {}", self.content)),
            "SRV" => parts(&["priority", "weight", "port", "target"]),
            "CAA" => parts(&["flags", "tag", "value"]),
            _ => None,
        };

        ZoneRecord {
            proxied: self.proxied,
            ..ZoneRecord::new(
                &self.name,
                &self.record_type,
                content.as_deref().unwrap_or(&self.content),
            )
        }
        .with_ttl(self.ttl)
    }
}

fn fields_of(record: &ZoneRecord) -> Value {
    let parts: Vec<&str> = record.content.split(' ').collect();
    // A TTL of 1 leaves it up to Cloudflare...
    let mut fields = json!({ "type": record.record_type, "name": record.name, "ttl": record.ttl.unwrap_or(1) });

    match (record.record_type.as_str(), parts.as_slice()) {
        ("MX", [priority, host]) => {
            fields["content"] = json!(host);
            fields["priority"] = json!(priority.parse::<u16>().unwrap_or_default());
        }
        ("SRV", [priority, weight, port, target]) => {
            let number = |text: &str| text.parse::<u16>().unwrap_or_default();
            fields["data"] = json!({
                "priority": number(priority),
                "weight": number(weight),
                "port": number(port),
                "target": target,
            });
        }
        ("CAA", [flags, tag, value @ ..]) => {
            fields["data"] =
                json!({ "flags": flags.parse::<u8>().unwrap_or_default(), "tag": tag, "value": value.join(" ") });
        }
        ("TXT", _) => fields["content"] = json!(format!("\"{}\"", record.content.replace('"', "\\\""))),
        _ => fields["content"] = json!(record.content),
    }

    if let Some(proxied) = record.proxied {
        fields["proxied"] = json!(proxied);
    }

    fields
}

async fn find_zone(api: &PendingRequest, name: &str) -> Result<Zone, PublishError> {
    let zones: Vec<Zone> = all_pages(&api.get("/zones").query([("name", name)])).await?;

    zones.into_iter().next().ok_or(PublishError::NoZone)
}

async fn records_of(api: &PendingRequest, zone: &Zone) -> Result<Vec<Record>, Error> {
    all_pages(
        &api.get("/zones/{zone}/dns_records")
            .url_parameters([("zone", zone.id.as_str())])
            .query([("per_page", "1000")]),
    )
    .await
}

async fn all_pages<T: DeserializeOwned>(request: &PendingRequest) -> Result<Vec<T>, Error> {
    let mut items = Vec::new();
    let mut number = 1;

    loop {
        let page: Page<T> = request.clone().query([("page", number)]).await?.json()?;
        let total = page.result_info.and_then(|info| info.pages()).unwrap_or(1);
        items.extend(page.result);

        if number >= total {
            return Ok(items);
        }

        number += 1;
    }
}
