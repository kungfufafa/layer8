pub(super) mod whm;

use std::collections::BTreeSet;
use std::net::IpAddr;

use base64::prelude::{BASE64_STANDARD, Engine};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::models::Source;
use crate::sources::own_server::OwnServer;
use crate::sources::publish::PublishError;
use crate::sources::zone::{delegated_in, is_served, text_parts};
use crate::sources::{
    Access, Observation, ObserveError, ObservedDomain, ObservedRecord, ObservedRouting, RECORD_TYPES, ZoneRecord, clean,
};

/// How many domains are read at a time, on servers that many others use too.
const CONCURRENCY: usize = 3;

/// The names that cPanel gives to its own programs, which aren't part of anyone's infrastructure. It makes
/// them below every subdomain too.
const PROGRAMS: [&str; 8] = [
    "autoconfig",
    "autodiscover",
    "cpanel",
    "cpcalendars",
    "cpcontacts",
    "webdisk",
    "webmail",
    "whm",
];

/// What cPanel only makes directly below a domain. Below a subdomain, these are a person's.
const SERVICES: [&str; 2] = ["ftp", "mail"];

/// The endings of the domains that cPanel lends an account until its own one works.
const TEMPORARY: [&str; 2] = [".cpanel.site", ".cprapid.com"];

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
        .filter(|name| !is_temporary(name))
        .collect();
    let main = domains
        .main_domain
        .as_deref()
        .map(clean)
        .filter(|name| !is_temporary(name))
        .unwrap_or_default();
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
        mail_routings: mail_routings.iter().map(Routing::observed).collect(),
        ..observation_of(domains)
    })
}

/// Reads a domain of an account, which has these other domains besides its main one, along with the records
/// that cPanel made there.
async fn observe_domain(
    panel: &Panel,
    name: String,
    addons: &BTreeSet<String>,
) -> Result<(ObservedDomain, Vec<ObservedRecord>), ObserveError> {
    let records = match panel.lines(&name).await {
        Ok(lines) => records_in(&lines),
        // Its DNS can be managed elsewhere altogether...
        Err(ObserveError::Refused(_)) => Vec::new(),
        Err(error) => return Err(error),
    };
    // cPanel also keeps a zone for domains whose DNS is somewhere else...
    let is_hosted_here = !records.is_empty() && is_served(&name, &records, &[]).await;
    let (own, others) = split_records(&name, &records, addons);
    let for_visitors = |records: Vec<&ZoneRecord>| -> Vec<ObservedRecord> {
        records.into_iter().filter_map(ZoneRecord::for_visitors).collect()
    };
    let made_by_host = if is_hosted_here { for_visitors(own) } else { Vec::new() };

    let domain = ObservedDomain {
        is_registered: false,
        expires_on: None,
        auto_renew: None,
        nameservers: Vec::new(),
        records: is_hosted_here.then(|| for_visitors(others)),
        delegated: delegated_in(&name, &records),
        name,
    };

    Ok((domain, made_by_host))
}

/// Puts the domains of a server together, along with the records that cPanel made in them.
fn observation_of(read: Vec<(ObservedDomain, Vec<ObservedRecord>)>) -> Observation {
    let (domains, made_by_host): (Vec<_>, Vec<_>) = read.into_iter().unzip();

    Observation {
        domains,
        made_by_host: made_by_host.concat(),
        ..Observation::default()
    }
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

/// Splits the records of a zone into those that cPanel made for its own programs, and the others. cPanel
/// also gives every other domain of an account a name under the main one, such as `example-net.example.com`.
pub(super) fn split_records<'a>(
    zone: &str,
    records: &'a [ZoneRecord],
    addons: &BTreeSet<String>,
) -> (Vec<&'a ZoneRecord>, Vec<&'a ZoneRecord>) {
    let zone = Zone {
        name: zone,
        records,
        addons,
    };

    records.iter().partition(|record| zone.is_own(record))
}

fn is_temporary(domain: &str) -> bool {
    TEMPORARY.iter().any(|ending| domain.ends_with(ending))
}

struct Zone<'a> {
    name: &'a str,
    records: &'a [ZoneRecord],
    addons: &'a BTreeSet<String>,
}

impl Zone<'_> {
    fn is_own(&self, record: &ZoneRecord) -> bool {
        let label = record.label(self.name);
        let bare = label.strip_prefix("www.").unwrap_or(label);

        if PROGRAMS.contains(&bare) || SERVICES.contains(&bare) || self.is_alias(bare) {
            return true;
        }

        match label.split_once('.') {
            None if label.is_empty() => false,
            None => label == "localhost" || is_loopback(record) || (label == "ipv6" && record.record_type == "AAAA"),
            Some((first, rest)) if self.is_alias(rest) || self.is_host(rest) => match first {
                "www" => self.leads_to(record, rest),
                // These stay at the server when the subdomain moves elsewhere...
                _ => PROGRAMS.contains(&first) && self.leads_inside(record),
            },
            Some(_) => false,
        }
    }

    fn is_alias(&self, label: &str) -> bool {
        self.addons.iter().any(|addon| {
            addon != self.name
                && (addon == label || addon.split('.').next() == Some(label) || addon.replace('.', "-") == label)
        })
    }

    fn is_host(&self, label: &str) -> bool {
        self.leading(label).next().is_some()
    }

    /// Whether a record says nothing new, because it leads to the same place as another name in the zone.
    fn leads_to(&self, record: &ZoneRecord, label: &str) -> bool {
        record.content == self.name_of(label) || self.leading(label).any(|other| other.content == record.content)
    }

    /// Whether a record leads to a server, or to a name in this zone.
    fn leads_inside(&self, record: &ZoneRecord) -> bool {
        match record.record_type.as_str() {
            "A" | "AAAA" => true,
            "CNAME" => record.content == self.name || record.content.ends_with(&format!(".{}", self.name)),
            _ => false,
        }
    }

    /// The records of a name that lead visitors somewhere.
    fn leading(&self, label: &str) -> impl Iterator<Item = &ZoneRecord> {
        let name = self.name_of(label);

        self.records
            .iter()
            .filter(move |record| record.name == name && RECORD_TYPES.contains(&record.record_type.as_str()))
    }

    fn name_of(&self, label: &str) -> String {
        format!("{label}.{}", self.name)
    }
}

fn is_loopback(record: &ZoneRecord) -> bool {
    matches!(record.record_type.as_str(), "A" | "AAAA")
        && record
            .content
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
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
