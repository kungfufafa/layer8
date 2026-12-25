use laravel::http::client::{self, PendingRequest};
use laravel::task;
use laravel::time::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{CONCURRENCY, is_served_by};
use crate::sources::zone::{RecordsById, delegated_in, edit_by_id};
use crate::sources::{
    Access, Observation, ObserveError, ObservedDomain, PublishError, ZoneRecord, clean, retrying, retrying_later,
};

const URL: &str = "https://api.porkbun.com/api/json/v3";

const NAMESERVERS: &str = ".porkbun.com";

/// How many domains are listed at once.
const PAGE: usize = 1000;

const SHORTEST_TTL: u32 = 600;

#[derive(Deserialize)]
struct Domains {
    #[serde(default)]
    domains: Vec<Domain>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Domain {
    domain: String,
    expire_date: Option<String>,
    #[serde(default)]
    auto_renew: Value,
    /// Someone has to allow this for every domain, before anything but its name can be read.
    #[serde(default)]
    api_access: Value,
    /// Whether it's registered elsewhere, and was only added to have its DNS here.
    #[serde(default)]
    not_local: Value,
}

#[derive(Deserialize)]
struct Nameservers {
    #[serde(default)]
    ns: Vec<String>,
}

#[derive(Deserialize)]
struct Records {
    #[serde(default)]
    records: Vec<Record>,
}

/// Porkbun writes most numbers as text, but not all of them.
#[derive(Deserialize)]
struct Record {
    id: Value,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    ttl: Value,
    #[serde(default)]
    prio: Value,
}

/// The zone that is being changed.
struct EditedZone<'a> {
    api: PendingRequest,
    zone: &'a str,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = retrying(api(access)?);
    let mut found: Vec<Domain> = Vec::new();

    loop {
        let page: Domains = api
            .get("/domain/listAll")
            .query([("start", found.len())])
            .await?
            .json()?;
        let is_last = page.domains.len() < PAGE;
        found.extend(page.domains);

        if is_last {
            break;
        }
    }

    let domains = task::map(found, CONCURRENCY, async |domain: Domain| {
        observe_domain(&api, domain).await
    })
    .await?;

    Ok(Observation {
        domains,
        ..Observation::default()
    })
}

async fn observe_domain(api: &PendingRequest, domain: Domain) -> Result<ObservedDomain, ObserveError> {
    let name = clean(&domain.domain);
    let is_registered = number(&domain.not_local) != Some(1);
    let is_open = number(&domain.api_access) == Some(1);
    let nameservers: Vec<String> = if is_open {
        let answer: Nameservers = api
            .get("/domain/getNs/{domain}")
            .url_parameters([("domain", &name)])
            .await?
            .json()?;

        answer.ns.iter().map(|nameserver| clean(nameserver)).collect()
    } else {
        Vec::new()
    };
    let is_hosted_here = is_served_by(&nameservers, NAMESERVERS);
    let records: Vec<_> = if is_hosted_here {
        records_in(api, &name)
            .await?
            .into_iter()
            .map(|(_, record)| record)
            .collect()
    } else {
        Vec::new()
    };

    Ok(ObservedDomain {
        is_registered,
        expires_on: domain
            .expire_date
            .and_then(|time| time.split_whitespace().next()?.parse::<Date>().ok()),
        // What it says about a domain that is registered elsewhere means nothing...
        auto_renew: number(&domain.auto_renew)
            .map(|flag| flag == 1)
            .filter(|_| is_registered),
        nameservers,
        records: is_hosted_here.then(|| records.iter().filter_map(ZoneRecord::for_visitors).collect()),
        delegated: delegated_in(&name, &records),
        name,
    })
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let records = records_in(&retrying(api(access)?), zone).await?;

    Ok(records.into_iter().map(|(_, record)| record).collect())
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let api = retrying_later(api(access)?);
    let found = records_in(&api, zone).await?;

    edit_by_id(&EditedZone { api, zone }, &found, remove, add).await
}

impl RecordsById for EditedZone<'_> {
    type Id = String;

    async fn delete(&self, id: &String) -> Result<(), PublishError> {
        self.api
            .post("/dns/delete/{domain}/{id}")
            .url_parameters([("domain", self.zone), ("id", id.as_str())])
            .json(json!({}))
            .await?;

        Ok(())
    }

    async fn create(&self, record: &ZoneRecord) -> Result<(), PublishError> {
        let mut fields = json!({
            "name": record.label(self.zone),
            "type": record.record_type,
            "content": record.content,
        });
        match (record.record_type.as_str(), record.content.split_once(' ')) {
            ("MX" | "SRV", Some((priority, content))) => {
                fields["prio"] = json!(priority.parse::<u16>().unwrap_or_default());
                fields["content"] = json!(content);
            }
            ("CAA", _) => fields["content"] = json!(record.quoted_content()),
            _ => {}
        }
        if let Some(ttl) = record.ttl {
            fields["ttl"] = json!(ttl.max(SHORTEST_TTL));
        }

        self.api
            .post("/dns/create/{domain}")
            .url_parameters([("domain", self.zone)])
            .json(fields)
            .await?;

        Ok(())
    }
}

fn api(access: &Access) -> Result<PendingRequest, ObserveError> {
    let [key, secret] = access.parts()?;

    Ok(client::base_url(URL)
        .header("x-api-key", key)
        .header("x-secret-api-key", secret)
        .accept_json())
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<(String, ZoneRecord)>, ObserveError> {
    let answer: Records = api
        .get("/dns/retrieve/{domain}")
        .url_parameters([("domain", zone)])
        .await?
        .json()?;

    Ok(answer
        .records
        .into_iter()
        .filter(|record| record.record_type != "SOA")
        .map(|record| {
            let content = match record.record_type.as_str() {
                "MX" | "SRV" => format!("{} {}", number(&record.prio).unwrap_or_default(), record.content),
                _ => record.content,
            };
            let id = record.id.as_str().map_or_else(|| record.id.to_string(), str::to_owned);
            let found = ZoneRecord::new(&record.name, &record.record_type, &content);

            (id, found.with_ttl(number(&record.ttl)))
        })
        .collect())
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::Number(number) => number.as_u64()?.try_into().ok(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}
