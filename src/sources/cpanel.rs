pub(super) mod whm;

use std::collections::BTreeSet;

use base64::prelude::{BASE64_STANDARD, Engine};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::models::Source;
use crate::sources::own_server::OwnServer;
use crate::sources::publish::PublishError;
use crate::sources::zone::{delegated_in, is_served, text_parts};
use crate::sources::{Access, Observation, ObserveError, ObservedDomain, ObservedRouting, ZoneRecord, clean};

/// How many domains are read at a time, on servers that many others use too.
const CONCURRENCY: usize = 3;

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

/// The account of one customer on a server, or with WHM the whole server.
struct Panel {
    server: OwnServer,
    is_whole_server: bool,
}

/// Every answer of an account is wrapped in this, also when something went wrong.
#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    status: u8,
    errors: Option<Vec<String>>,
    #[serde(default)]
    data: Value,
}

/// The same for a whole server.
#[derive(Deserialize)]
struct ServerAnswer {
    metadata: Outcome,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
struct Outcome {
    #[serde(default)]
    result: u8,
    #[serde(default)]
    reason: String,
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

/// What WHM passes on from an account.
#[derive(Deserialize)]
struct AccountAnswer {
    uapi: Answer,
}

#[derive(Deserialize)]
struct Owner {
    user: Option<String>,
}

#[derive(Deserialize)]
struct ZoneFile {
    #[serde(default)]
    payload: Vec<Line>,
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
    let panel = Panel::reading(access);

    let domains: Domains = panel.ask("DomainInfo", "list_domains", &[]).await?;
    let addons: BTreeSet<String> = domains
        .addon_domains
        .iter()
        .chain(&domains.parked_domains)
        .map(|name| clean(name))
        .collect();
    let main = domains.main_domain.as_deref().map(clean).unwrap_or_default();
    let names: Vec<String> = [main]
        .into_iter()
        .chain(addons.iter().cloned())
        .filter(|name| !name.is_empty())
        .collect();

    if names.is_empty() {
        return Err(ObserveError::NothingVisible);
    }

    let mail_routings: Vec<Routing> = panel
        .ask("Email", "list_mxs", &[])
        .await
        .inspect_err(|error| tracing::warn!(%error, "the email routing of a cPanel account couldn't be read"))
        .unwrap_or_default();

    let domains = task::map(names, CONCURRENCY, async |name: String| {
        observe_domain(&panel, name, &addons).await
    })
    .await?;

    Ok(Observation {
        domains,
        mail_routings: mail_routings.iter().map(Routing::observed).collect(),
        ..Observation::default()
    })
}

/// Reads a domain of an account, which has these other domains besides its main one.
async fn observe_domain(
    panel: &Panel,
    name: String,
    addons: &BTreeSet<String>,
) -> Result<ObservedDomain, ObserveError> {
    let records = match panel.lines(&name).await {
        Ok(lines) => records_in(&lines),
        // Its DNS can be managed elsewhere altogether...
        Err(ObserveError::Refused(_)) => Vec::new(),
        Err(error) => return Err(error),
    };
    // cPanel also keeps a zone for domains whose DNS is somewhere else...
    let is_hosted_here = !records.is_empty() && is_served(&name, &records, &[]).await;

    Ok(ObservedDomain {
        is_registered: false,
        expires_on: None,
        auto_renew: None,
        nameservers: Vec::new(),
        records: is_hosted_here.then(|| {
            records
                .iter()
                .filter(|record| !is_own_name(record, &name, addons))
                .filter_map(ZoneRecord::for_visitors)
                .collect()
        }),
        delegated: delegated_in(&name, &records),
        name,
    })
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    Ok(records_in(&Panel::reading(access).lines(zone).await?))
}

pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let panel = Panel::writing(access);

    // Not every version takes several changes at once, so whatever is left goes one by one...
    for attempt in 0..=remove.len() + add.len() {
        let lines = panel.lines(zone).await?;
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
        panel.change_lines(&changes).await?;
    }

    Ok(())
}

pub async fn route_mail(access: &Access, domain: &str, is_local: bool) -> Result<(), PublishError> {
    let panel = Panel::writing(access);
    let routing = if is_local { "local" } else { "remote" };
    let choice = [("domain", domain.to_owned()), ("mxcheck", routing.to_owned())];
    let _: Value = if panel.is_whole_server {
        let owner: Owner = panel.ask_server("getdomainowner", &choice[..1]).await?;
        let user = owner.user.ok_or(PublishError::NoZone)?;

        panel.ask_account(&user, "Email", "set_always_accept", &choice).await?
    } else {
        panel.ask("Email", "set_always_accept", &choice).await?
    };

    Ok(())
}

impl Panel {
    fn reading(access: &Access) -> Self {
        Self {
            server: OwnServer::reading(access, |api| api.header("authorization", authorization(access))),
            is_whole_server: access.source == Source::Whm,
        }
    }

    fn writing(access: &Access) -> Self {
        Self {
            server: OwnServer::writing(access, |api| api.header("authorization", authorization(access))),
            is_whole_server: access.source == Source::Whm,
        }
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        module: &str,
        function: &str,
        parameters: &[(&str, String)],
    ) -> Result<T, ObserveError> {
        let answer: Answer = self
            .server
            .get(&format!("/execute/{module}/{function}"), parameters)
            .await?;

        answer.read()
    }

    async fn ask_server<T: DeserializeOwned>(
        &self,
        function: &str,
        parameters: &[(&str, String)],
    ) -> Result<T, ObserveError> {
        let version = ("api.version", "1".to_owned());
        let parameters: Vec<_> = [version].into_iter().chain(parameters.iter().cloned()).collect();
        let answer: ServerAnswer = self.server.get(&format!("/json-api/{function}"), &parameters).await?;

        if answer.metadata.result != 1 {
            return Err(answer.metadata.failure());
        }

        read(answer.data)
    }

    /// Asks a whole server to pass a question on to one of its accounts.
    async fn ask_account<T: DeserializeOwned>(
        &self,
        user: &str,
        module: &str,
        function: &str,
        parameters: &[(&str, String)],
    ) -> Result<T, ObserveError> {
        let question = [
            ("cpanel.user", user),
            ("cpanel.module", module),
            ("cpanel.function", function),
        ];
        let parameters: Vec<_> = question
            .map(|(name, value)| (name, value.to_owned()))
            .into_iter()
            .chain(parameters.iter().cloned())
            .collect();
        let answer: AccountAnswer = self.ask_server("uapi_cpanel", &parameters).await?;

        answer.uapi.read()
    }

    async fn lines(&self, zone: &str) -> Result<Vec<Line>, ObserveError> {
        let zone = [("zone", zone.to_owned())];

        if self.is_whole_server {
            let answer: ZoneFile = self.ask_server("parse_dns_zone", &zone).await?;

            return Ok(answer.payload);
        }

        self.ask("DNS", "parse_zone", &zone).await
    }

    async fn change_lines(&self, changes: &[(&str, String)]) -> Result<(), ObserveError> {
        let _: Value = if self.is_whole_server {
            self.ask_server("mass_edit_dns_zone", changes).await?
        } else {
            self.ask("DNS", "mass_edit_zone", changes).await?
        };

        Ok(())
    }
}

impl Outcome {
    /// Every function needs a privilege of its own, and a token can have some without the others.
    fn failure(self) -> ObserveError {
        let reason = self.reason.to_lowercase();

        if ["permission", "privilege", "denied"]
            .iter()
            .any(|word| reason.contains(word))
        {
            ObserveError::NotAllowed(self.reason)
        } else {
            ObserveError::Refused(self.reason)
        }
    }
}

impl Answer {
    fn read<T: DeserializeOwned>(self) -> Result<T, ObserveError> {
        if self.status != 1 {
            return Err(ObserveError::Refused(self.errors.unwrap_or_default().join(" ")));
        }

        read(self.data)
    }
}

impl Routing {
    fn observed(&self) -> ObservedRouting {
        ObservedRouting {
            domain: clean(&self.domain),
            is_local: match self.mxcheck.as_str() {
                "auto" | "" => self.detected == "local",
                chosen => chosen == "local",
            },
        }
    }
}

fn authorization(access: &Access) -> String {
    let program = if access.source == Source::Whm { "whm" } else { "cpanel" };

    format!("{program} {}", access.token)
}

fn read<T: DeserializeOwned>(data: Value) -> Result<T, ObserveError> {
    serde_json::from_value(data).map_err(|error| ObserveError::Refused(error.to_string()))
}

fn records_in(lines: &[Line]) -> Vec<ZoneRecord> {
    lines
        .iter()
        .filter_map(Line::record)
        .filter(|record| record.record_type != "SOA")
        .collect()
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
        "TXT" => text_parts(&content),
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
