use laravel::http::client::{Error, PendingRequest};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::sources::publish::{PublishError, RecordChange, Step};
use crate::sources::{Observation, ObservedDomain, ObservedRecord, api, normalize_target, writing_api};

const URL: &str = "https://api.cloudflare.com/client/v4";

#[derive(Deserialize)]
struct Page<T> {
    result: Vec<T>,
    result_info: Option<PageInfo>,
}

#[derive(Deserialize)]
struct PageInfo {
    total_pages: Option<u32>,
}

#[derive(Deserialize)]
struct Zone {
    id: String,
    name: String,
    #[serde(rename = "type")]
    setup: String,
    #[serde(default)]
    name_servers: Vec<String>,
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
}

pub async fn observe(token: &str) -> Result<Observation, Error> {
    let api = api(URL, token);
    // Other zones aren't in use yet, or are only partly served by Cloudflare...
    let zones: Vec<Zone> = all_pages(&api.get("/zones").query([("status", "active"), ("per_page", "50")])).await?;
    let zones = zones.into_iter().filter(|zone| zone.setup == "full");

    let domains = task::map(zones, 4, async |zone: Zone| {
        let records: Vec<Record> = all_pages(
            &api.get("/zones/{zone}/dns_records")
                .url_parameters([("zone", zone.id.as_str())])
                .query([("per_page", "1000")]),
        )
        .await?;

        Ok::<_, Error>(ObservedDomain {
            name: zone.name.to_lowercase(),
            is_registered: false,
            expires_on: None,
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
    })
    .await?;

    Ok(Observation {
        domains,
        ..Observation::default()
    })
}

pub async fn publish(token: &str, change: &RecordChange) -> Result<(), PublishError> {
    let api = writing_api(URL, token);
    let zones: Vec<Zone> = all_pages(&api.get("/zones").query([("name", &change.zone)])).await?;
    let zone = zones.first().ok_or(PublishError::NoZone)?;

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

async fn all_pages<T: DeserializeOwned>(request: &PendingRequest) -> Result<Vec<T>, Error> {
    let mut items = Vec::new();
    let mut number = 1;

    loop {
        let page: Page<T> = request.clone().query([("page", number)]).await?.json()?;
        let total = page.result_info.and_then(|info| info.total_pages).unwrap_or(1);
        items.extend(page.result);

        if number >= total {
            return Ok(items);
        }

        number += 1;
    }
}
