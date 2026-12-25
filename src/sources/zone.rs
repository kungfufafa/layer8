//! Everything that the DNS of a domain says, in one shape for all providers.

use std::collections::BTreeSet;

use laravel::task;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::Source;
use crate::sources::dns::{A, AAAA, CAA, CNAME, DnsError, MX, NS, SRV, TXT, resolve, resolve_if_any, unquote};
use crate::sources::{Access, ObservedRecord, PublishError, clean, cloudflare, cpanel, hostinger, proves_ownership};
use crate::support::mail_services;

/// How many questions public DNS is asked at the same time about one domain.
const AT_ONCE: usize = 12;

/// The names that the servers of a domain usually have.
const HOSTS: [&str; 14] = [
    "www",
    "mail",
    "webmail",
    "smtp",
    "imap",
    "pop",
    "ftp",
    "cpanel",
    "whm",
    "webdisk",
    "cpcontacts",
    "cpcalendars",
    "autodiscover",
    "autoconfig",
];

/// Where programs look up the server for email, calendars, and contacts.
const SERVICES: [&str; 5] = [
    "_autodiscover._tcp",
    "_caldav._tcp",
    "_caldavs._tcp",
    "_carddav._tcp",
    "_carddavs._tcp",
];

const TEXTS: [&str; 3] = ["_dmarc", "_acme-challenge", "_cpanel-dcv-test-record"];

/// A name that nobody would choose, which only answers when every name does.
const UNLIKELY: &str = "layer8-tidak-ada";

/// The types that can be added again after they were removed.
const EDITABLE: [&str; 9] = ["A", "AAAA", "ALIAS", "CAA", "CNAME", "MX", "NS", "SRV", "TXT"];

/// One record, written the same way for every provider: names without a dot at the end, texts without
/// quotes, and mail servers with their priority, such as `10 mail.example.com`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneRecord {
    pub name: String,
    #[serde(rename = "type")]
    pub record_type: String,
    pub content: String,
    #[serde(default)]
    pub ttl: Option<u32>,
    #[serde(default)]
    pub proxied: Option<bool>,
}

impl ZoneRecord {
    pub fn new(name: &str, record_type: &str, content: &str) -> Self {
        let record_type = record_type.trim().to_uppercase();
        let content = content.trim();
        let content = match record_type.as_str() {
            "A" | "AAAA" => super::normalize_target(content),
            "CNAME" | "ALIAS" | "NS" => clean(content),
            // The name comes last, after numbers...
            "MX" | "SRV" => {
                let parts = content.split_whitespace().collect::<Vec<_>>().join(" ");
                if parts.ends_with(" .") { parts } else { clean(&parts) }
            }
            "TXT" => unquote(content),
            "CAA" => content.replace('"', ""),
            _ => content.to_owned(),
        };

        Self {
            name: clean(name),
            record_type,
            content,
            ttl: None,
            proxied: None,
        }
    }

    pub fn with_ttl(self, ttl: Option<u32>) -> Self {
        Self { ttl, ..self }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        (&self.name, &self.record_type, &self.content) == (&other.name, &other.record_type, &other.content)
    }

    /// Tells this record apart from all others, also after everything else about the domain has changed.
    pub fn key(&self) -> String {
        let digest = Sha256::digest(format!("{}\n{}\n{}", self.name, self.record_type, self.content));
        let short: String = digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect();

        format!("dns:{short}")
    }

    /// The nameservers of a domain itself are up to its registrar and provider.
    pub fn is_editable(&self, zone: &str) -> bool {
        EDITABLE.contains(&self.record_type.as_str()) && !(self.record_type == "NS" && self.name == zone)
    }

    /// The name that this leads to, if it does. A single dot says that there is no such server.
    pub fn target(&self) -> Option<&str> {
        match self.record_type.as_str() {
            "CNAME" | "ALIAS" | "NS" | "A" | "AAAA" => Some(&self.content),
            "MX" | "SRV" => self.content.rsplit(' ').next().filter(|host| *host != "."),
            _ => None,
        }
    }

    /// The first part of the name, such as `mail` for `mail.example.com`, and nothing for `example.com`.
    pub fn label<'a>(&'a self, zone: &str) -> &'a str {
        let label = self.name.strip_suffix(zone).unwrap_or(&self.name);

        label.strip_suffix('.').unwrap_or(label)
    }

    /// Writes names with a dot at the end, without which some providers add the domain to them.
    pub(super) fn absolute_content(&self) -> String {
        match self.record_type.as_str() {
            "CNAME" | "ALIAS" | "NS" | "MX" | "SRV" if !self.content.ends_with('.') => format!("{}.", self.content),
            _ => self.content.clone(),
        }
    }

    /// The record as part of what leads visitors to a server, if it does.
    pub fn for_visitors(&self) -> Option<ObservedRecord> {
        ObservedRecord::new(&self.name, &self.record_type, &self.content, self.proxied)
    }
}

/// Reads every record of a domain where its DNS is hosted.
pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let mut records = match access.source {
        Source::Cloudflare => cloudflare::read_zone(&access.token, zone).await?,
        Source::Hostinger => hostinger::read_zone(&access.token, zone).await?,
        Source::Cpanel => cpanel::read_zone(access, zone).await?,
        Source::Proxmox => return Err(PublishError::NoZone),
    };
    sort(&mut records, zone);

    Ok(records)
}

/// Removes and adds records of a domain where its DNS is hosted, and leaves all others alone. It takes
/// effect right away.
pub async fn edit_zone(
    access: &Access,
    zone: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    match access.source {
        Source::Cloudflare => cloudflare::edit_zone(&access.token, zone, remove, add).await,
        Source::Hostinger => hostinger::edit_zone(&access.token, zone, remove, add).await,
        Source::Cpanel => cpanel::edit_zone(access, zone, remove, add).await,
        Source::Proxmox => Err(PublishError::NoZone),
    }
}

/// Asks public DNS for the names that domains usually have, because nobody outside can list them all.
pub async fn read_public_zone(zone: &str) -> Result<Vec<ZoneRecord>, DnsError> {
    let below = |label: &str| format!("{label}.{zone}");
    let any = below(UNLIKELY);
    let (everywhere, mut records) = task::try_join!(resolve_host(&any), read_apex(zone))?;

    let keys = mail_services::dkim_keys().map(|key| below(&format!("{key}._domainkey")));
    let names = |labels: &[&str]| labels.iter().map(|label| below(label)).collect::<Vec<_>>();
    let texts: Vec<String> = names(&TEXTS).into_iter().chain(keys).collect();

    let hosts = task::map(names(&HOSTS), AT_ONCE, async |name: String| {
        let found = resolve_host(&name).await?;

        // The name itself may not be there, when any other name leads to the same place...
        Ok::<_, DnsError>(if is_covered(&found, &everywhere) {
            Vec::new()
        } else {
            found
        })
    });
    let services = task::map(names(&SERVICES), AT_ONCE, async |name: String| {
        let (servers, texts) = task::try_join!(resolve_if_any(&name, SRV), resolve_if_any(&name, TXT))?;

        Ok::<_, DnsError>([records_of(&name, "SRV", servers), records_of(&name, "TXT", texts)].concat())
    });
    let texts = task::map(texts, AT_ONCE, async |name: String| {
        let aliases = resolve_if_any(&name, CNAME).await?;

        if !aliases.is_empty() {
            return Ok(records_of(&name, "CNAME", aliases));
        }

        Ok::<_, DnsError>(records_of(&name, "TXT", resolve_if_any(&name, TXT).await?))
    });

    let (hosts, services, texts) = task::try_join!(hosts, services, texts)?;
    records.extend(everywhere.into_iter().map(|record| ZoneRecord {
        name: below("*"),
        ..record
    }));
    records.extend([hosts, services, texts].into_iter().flatten().flatten());
    sort(&mut records, zone);

    Ok(records)
}

async fn read_apex(zone: &str) -> Result<Vec<ZoneRecord>, DnsError> {
    let types = [
        ("A", A),
        ("AAAA", AAAA),
        ("MX", MX),
        ("NS", NS),
        ("TXT", TXT),
        ("CAA", CAA),
    ];
    let found = task::map(types, types.len(), async |(label, record_type)| {
        Ok::<_, DnsError>(records_of(zone, label, resolve(zone, record_type).await?))
    })
    .await?;

    Ok(found.into_iter().flatten().collect())
}

async fn resolve_host(name: &str) -> Result<Vec<ZoneRecord>, DnsError> {
    let aliases = resolve_if_any(name, CNAME).await?;

    if !aliases.is_empty() {
        return Ok(records_of(name, "CNAME", aliases));
    }

    let (older, newer) = task::try_join!(resolve_if_any(name, A), resolve_if_any(name, AAAA))?;

    Ok([records_of(name, "A", older), records_of(name, "AAAA", newer)].concat())
}

fn records_of(name: &str, record_type: &str, contents: Vec<String>) -> Vec<ZoneRecord> {
    contents
        .iter()
        .map(|content| ZoneRecord::new(name, record_type, content))
        .collect()
}

fn is_covered(found: &[ZoneRecord], everywhere: &[ZoneRecord]) -> bool {
    !everywhere.is_empty()
        && found.iter().all(|record| {
            everywhere
                .iter()
                .any(|other| (&other.record_type, &other.content) == (&record.record_type, &record.content))
        })
}

/// Finds the names that aliases of a domain lead to although they don't exist, so that visitors get an
/// error, or someone else's website once that person registers the name.
pub async fn find_dead_ends(zone: &str, records: &[ZoneRecord]) -> Vec<String> {
    let targets: BTreeSet<String> = records
        .iter()
        .filter(|record| matches!(record.record_type.as_str(), "CNAME" | "ALIAS"))
        .filter(|record| record.for_visitors().is_some() && !proves_ownership(&record.content))
        .map(|record| record.content.clone())
        .filter(|target| target != zone && !records.iter().any(|record| record.name == *target))
        .collect();

    let found = task::map(targets, AT_ONCE, async |target: String| {
        let addresses = task::try_join!(resolve(&target, A), resolve(&target, AAAA));
        // Not getting an answer doesn't mean that there is none...
        let is_dead = matches!(addresses, Ok((older, newer)) if older.is_empty() && newer.is_empty());

        Ok::<_, ()>(is_dead.then_some(target))
    })
    .await;

    found.unwrap_or_default().into_iter().flatten().collect()
}

/// The domain itself comes first, then its names by alphabet.
fn sort(records: &mut Vec<ZoneRecord>, zone: &str) {
    records.sort_by(|a, b| {
        let order = |record: &ZoneRecord| (record.name != zone, record.name.clone(), record.record_type.clone());

        order(a).cmp(&order(b)).then_with(|| a.content.cmp(&b.content))
    });
    records.dedup_by(|a, b| a.is_same(b));
}
