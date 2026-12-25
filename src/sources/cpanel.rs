use std::collections::BTreeSet;

use base64::prelude::{BASE64_STANDARD, Engine};
use laravel::http::client::{Client, PendingRequest};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::sources::dns::{NS, resolve_if_any};
use crate::sources::publish::{PublishError, RecordChange, Step};
use crate::sources::{
    Access, Observation, ObserveError, ObservedDomain, ObservedRecord, ObservedRouting, ZoneRecord, clean, retrying,
    retrying_later,
};
use crate::support::certificates::Trust;

/// How many domains are read at a time, on servers that many others use too.
const CONCURRENCY: usize = 3;

/// The longest text that fits in one part of a TXT record.
const TEXT_PART: usize = 255;

/// The names that cPanel gives to its own programs, which aren't part of anyone's infrastructure.
pub(super) const OWN_NAMES: [&str; 10] = [
    "autoconfig",
    "autodiscover",
    "cpanel",
    "cpcalendars",
    "cpcontacts",
    "ftp",
    "mail",
    "webdisk",
    "webmail",
    "whm",
];

/// Every answer is wrapped in this, also when something went wrong.
#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    status: u8,
    errors: Option<Vec<String>>,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
struct Domains {
    main_domain: Option<String>,
    #[serde(default)]
    addon_domains: Vec<String>,
    #[serde(default)]
    parked_domains: Vec<String>,
}

#[derive(Deserialize)]
struct Routing {
    domain: String,
    #[serde(default)]
    mxcheck: String,
    #[serde(default)]
    detected: String,
}

/// A line of a zone file. Everything in it is encoded, because it can hold any bytes.
#[derive(Deserialize)]
struct Line {
    line_index: u32,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    record_type: String,
    #[serde(default)]
    dname_b64: String,
    #[serde(default)]
    data_b64: Vec<String>,
    ttl: Option<u32>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let trust = Trust::new(access.fingerprint.clone());
    let api = retrying(api(access, &trust));

    let domains: Domains = ask(&api, &trust, "DomainInfo/list_domains", &[]).await?;
    let addons: BTreeSet<String> = domains
        .addon_domains
        .iter()
        .chain(&domains.parked_domains)
        .map(|name| clean(name))
        .collect();
    let main = domains.main_domain.as_deref().map(clean).unwrap_or_default();
    let names: Vec<String> = [main.clone()]
        .into_iter()
        .chain(addons.iter().cloned())
        .filter(|name| !name.is_empty())
        .collect();

    if names.is_empty() {
        return Err(ObserveError::NothingVisible);
    }

    let mail_routings: Vec<Routing> = ask(&api, &trust, "Email/list_mxs", &[])
        .await
        .inspect_err(|error| tracing::warn!(%error, "the email routing of a cPanel account couldn't be read"))
        .unwrap_or_default();

    let domains = task::map(names, CONCURRENCY, async |name: String| {
        let lines = read_lines(&api, &trust, &name).await;
        let records = match lines {
            Ok(lines) => records_in(&lines),
            // Its DNS can be managed elsewhere altogether...
            Err(ObserveError::Refused(_)) => Vec::new(),
            Err(error) => return Err(error),
        };
        let nameservers = nameservers_of(&name, &records);
        let is_hosted_here = !nameservers.is_empty() && is_asked(&name, &nameservers).await;

        Ok(ObservedDomain {
            is_registered: false,
            expires_on: None,
            nameservers: Vec::new(),
            records: is_hosted_here.then(|| {
                records
                    .iter()
                    .filter(|record| !is_own_name(record, &name, &addons))
                    .filter_map(ZoneRecord::for_visitors)
                    .collect::<Vec<ObservedRecord>>()
            }),
            name,
        })
    })
    .await?;

    Ok(Observation {
        domains,
        mail_routings: mail_routings
            .iter()
            .map(|routing| ObservedRouting {
                domain: clean(&routing.domain),
                is_local: match routing.mxcheck.as_str() {
                    "auto" | "" => routing.detected == "local",
                    chosen => chosen == "local",
                },
            })
            .collect(),
        ..Observation::default()
    })
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let trust = Trust::new(access.fingerprint.clone());

    Ok(records_in(
        &read_lines(&retrying(api(access, &trust)), &trust, zone).await?,
    ))
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let trust = Trust::new(access.fingerprint.clone());
    let api = retrying_later(api(access, &trust));

    // Not every version takes several changes at once, so whatever is left goes one by one...
    for attempt in 0..=remove.len() + add.len() {
        let lines = read_lines(&api, &trust, zone).await?;
        let found: Vec<(u32, ZoneRecord)> = lines
            .iter()
            .filter_map(|line| Some((line.line_index, line.record()?)))
            .collect();

        let removals = found
            .iter()
            .filter(|(_, record)| remove.iter().any(|removed| removed.is_same(record)))
            .map(|(index, _)| ("remove", index.to_string()));
        let additions = add
            .iter()
            .filter(|added| !found.iter().any(|(_, record)| record.is_same(added)))
            .map(|added| ("add", line_of(added).to_string()));
        let mut changes: Vec<(&str, String)> = removals.chain(additions).collect();

        if changes.is_empty() {
            return Ok(());
        }
        if attempt > 0 {
            changes.truncate(1);
        }

        let serial = lines.iter().find_map(Line::serial).ok_or(PublishError::NoZone)?;
        changes.extend([("zone", zone.to_owned()), ("serial", serial)]);
        let _: Value = ask(&api, &trust, "DNS/mass_edit_zone", &changes).await?;
    }

    Ok(())
}

pub async fn publish(access: &Access, change: &RecordChange) -> Result<(), PublishError> {
    let record = |target: &String| ZoneRecord::new(&change.hostname, &change.record_type, target);
    let current: Vec<ZoneRecord> = read_zone(access, &change.zone)
        .await?
        .into_iter()
        .filter(|record| record.name == change.hostname && record.record_type == change.record_type)
        .collect();
    let targets: Vec<String> = current.iter().map(|record| record.content.clone()).collect();
    let after: Vec<ZoneRecord> = change.after.iter().map(record).collect();

    match change.step(&targets)? {
        Step::Add => edit_zone(access, &change.zone, &[], &after).await,
        Step::Replace(index) => {
            let after: Vec<_> = after
                .into_iter()
                .map(|record| record.with_ttl(current[index].ttl))
                .collect();

            edit_zone(access, &change.zone, &current[index..=index], &after).await
        }
        Step::Remove(index) => edit_zone(access, &change.zone, &current[index..=index], &[]).await,
        Step::Keep(_) | Step::Nothing => Ok(()),
    }
}

pub async fn route_mail(access: &Access, domain: &str, is_local: bool) -> Result<(), PublishError> {
    let trust = Trust::new(access.fingerprint.clone());
    let routing = if is_local { "local" } else { "remote" };
    let choice = [("domain", domain.to_owned()), ("mxcheck", routing.to_owned())];
    let api = retrying_later(api(access, &trust));
    let _: Value = ask(&api, &trust, "Email/set_always_accept", &choice).await?;

    Ok(())
}

fn api(access: &Access, trust: &Trust) -> PendingRequest {
    let trust = trust.clone();

    Client::new()
        .configure_transport(move |transport| trust.configure(transport))
        .base_url(access.address.clone().unwrap_or_default())
        .header("authorization", format!("cpanel {}", access.token))
        .accept_json()
}

async fn ask<T: DeserializeOwned>(
    api: &PendingRequest,
    trust: &Trust,
    function: &str,
    parameters: &[(&str, String)],
) -> Result<T, ObserveError> {
    let answer = api.get(format!("/execute/{function}")).query(parameters.to_vec()).await;
    let answer: Answer = match answer {
        Ok(response) => response.json()?,
        Err(error) => return Err(trust.refused().map_or_else(|| error.into(), ObserveError::Untrusted)),
    };

    if answer.status != 1 {
        let errors = answer.errors.unwrap_or_default();
        return Err(ObserveError::Refused(errors.join(" ")));
    }

    serde_json::from_value(answer.data).map_err(|error| ObserveError::Refused(error.to_string()))
}

async fn read_lines(api: &PendingRequest, trust: &Trust, zone: &str) -> Result<Vec<Line>, ObserveError> {
    ask(api, trust, "DNS/parse_zone", &[("zone", zone.to_owned())]).await
}

fn records_in(lines: &[Line]) -> Vec<ZoneRecord> {
    lines
        .iter()
        .filter_map(Line::record)
        .filter(|record| record.record_type != "SOA")
        .collect()
}

fn nameservers_of(zone: &str, records: &[ZoneRecord]) -> Vec<String> {
    records
        .iter()
        .filter(|record| record.record_type == "NS" && record.name == zone)
        .map(|record| record.content.clone())
        .collect()
}

/// Whether the world asks these nameservers about a domain. cPanel also keeps a zone for domains whose DNS
/// is somewhere else, which nobody reads.
async fn is_asked(domain: &str, nameservers: &[String]) -> bool {
    resolve_if_any(domain, NS)
        .await
        .is_ok_and(|asked| asked.iter().any(|name| nameservers.contains(&clean(name))))
}

/// Whether cPanel made up the name of a record. It also gives every other domain of an account a name
/// under the main one, such as `example-net.example.com`.
fn is_own_name(record: &ZoneRecord, zone: &str, addons: &BTreeSet<String>) -> bool {
    let label = record.label(zone);
    let label = label.strip_prefix("www.").unwrap_or(label);

    OWN_NAMES.contains(&label)
        || addons.iter().any(|addon| {
            addon != zone
                && (addon == label || addon.split('.').next() == Some(label) || addon.replace('.', "-") == label)
        })
}

fn line_of(record: &ZoneRecord) -> Value {
    let content = record.absolute_content();
    let data: Vec<String> = match record.record_type.as_str() {
        "TXT" => {
            let letters: Vec<char> = content.chars().collect();
            letters.chunks(TEXT_PART).map(|part| part.iter().collect()).collect()
        }
        "CAA" => content.splitn(3, ' ').map(str::to_owned).collect(),
        _ => content.split(' ').map(str::to_owned).collect(),
    };

    json!({
        "dname": format!("{}.", record.name),
        "ttl": record.ttl.unwrap_or(14_400),
        "record_type": record.record_type,
        "data": data,
    })
}

impl Line {
    fn record(&self) -> Option<ZoneRecord> {
        if self.kind != "record" {
            return None;
        }

        let parts: Vec<String> = self.data_b64.iter().map(|part| decode(part)).collect();
        let content = parts.join(if self.record_type == "TXT" { "" } else { " " });

        Some(ZoneRecord::new(&decode(&self.dname_b64), &self.record_type, &content).with_ttl(self.ttl))
    }

    /// The version of the zone, which has to be sent along with a change to it.
    fn serial(&self) -> Option<String> {
        (self.record_type == "SOA").then(|| self.data_b64.get(2).map(|serial| decode(serial)))?
    }
}

fn decode(text: &str) -> String {
    let bytes = BASE64_STANDARD.decode(text).unwrap_or_default();

    String::from_utf8_lossy(&bytes).into_owned()
}
