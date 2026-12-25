//! Everything that the DNS of a domain says, in one shape for all providers.

use std::collections::BTreeSet;

use laravel::task;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::Source;
use crate::sources::dns::{A, AAAA, CAA, CNAME, DnsError, MX, NS, SRV, TXT, resolve, resolve_if_any, unquote};
use crate::sources::{
    Access, ObservedRecord, PublishError, TUNNEL_SUFFIX, clean, cloudflare, clouds, cpanel, hostinger,
    proves_ownership, registrars,
};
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

/// The longest text that fits in one part of a TXT record.
const TEXT_PART: usize = 255;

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

/// A record for providers that keep the numbers in it apart from the name that it leads to.
#[derive(Debug, Default)]
pub(super) struct Parts {
    /// What is left, with a dot at the end of a name.
    pub data: String,
    pub priority: Option<u16>,
    pub weight: Option<u16>,
    pub port: Option<u16>,
    pub flags: Option<u8>,
    pub tag: Option<String>,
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

    pub(super) fn from_parts(name: &str, record_type: &str, parts: &Parts) -> Self {
        let Parts {
            data,
            priority,
            weight,
            port,
            flags,
            tag,
        } = parts;
        let number = |number: &Option<u16>| number.unwrap_or_default();
        let content = match record_type {
            "MX" => format!("{} {data}", number(priority)),
            "SRV" => format!("{} {} {} {data}", number(priority), number(weight), number(port)),
            "CAA" => format!(
                "{} {} {data}",
                flags.unwrap_or_default(),
                tag.as_deref().unwrap_or("issue")
            ),
            _ => data.clone(),
        };

        Self::new(name, record_type, &content)
    }

    pub(super) fn parts(&self) -> Parts {
        let content = self.absolute_content();
        let words: Vec<&str> = content.split(' ').collect();

        match (self.record_type.as_str(), words.as_slice()) {
            ("MX", [priority, host]) => Parts {
                data: (*host).to_owned(),
                priority: priority.parse().ok(),
                ..Parts::default()
            },
            ("SRV", [priority, weight, port, host]) => Parts {
                data: (*host).to_owned(),
                priority: priority.parse().ok(),
                weight: weight.parse().ok(),
                port: port.parse().ok(),
                ..Parts::default()
            },
            ("CAA", [flags, tag, value @ ..]) => Parts {
                data: value.join(" "),
                flags: flags.parse().ok(),
                tag: Some((*tag).to_owned()),
                ..Parts::default()
            },
            _ => Parts {
                data: content,
                ..Parts::default()
            },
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

    /// Writes texts in quotes too, like in the file that DNS was once managed with.
    pub(super) fn quoted_content(&self) -> String {
        match (
            self.record_type.as_str(),
            self.content.splitn(3, ' ').collect::<Vec<_>>().as_slice(),
        ) {
            ("TXT", _) => {
                let parts = text_parts(&self.content).into_iter();
                let quoted = parts.map(|part| format!("\"{}\"", part.replace('"', "\\\"")));

                quoted.collect::<Vec<_>>().join(" ")
            }
            ("CAA", [flags, tag, value]) => format!("{flags} {tag} \"{value}\""),
            _ => self.absolute_content(),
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
        Source::Cpanel | Source::Whm => cpanel::read_zone(access, zone).await?,
        Source::Digitalocean => clouds::digitalocean::read_zone(access, zone).await?,
        Source::Vultr => clouds::vultr::read_zone(access, zone).await?,
        Source::Linode => clouds::linode::read_zone(access, zone).await?,
        Source::Hetzner => clouds::hetzner::read_zone(access, zone).await?,
        Source::Contabo => clouds::contabo::read_zone(access, zone).await?,
        Source::Namecheap => registrars::namecheap::read_zone(access, zone).await?,
        Source::Godaddy => registrars::godaddy::read_zone(access, zone).await?,
        Source::Porkbun => registrars::porkbun::read_zone(access, zone).await?,
        Source::Proxmox
        | Source::Idcloudhost
        | Source::Mikrotik
        | Source::Opnsense
        | Source::Pfsense
        | Source::Coolify
        | Source::Dokploy
        | Source::Portainer
        | Source::Kubernetes => return Err(PublishError::NoZone),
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
        Source::Cpanel | Source::Whm => cpanel::edit_zone(access, zone, remove, add).await,
        Source::Digitalocean => clouds::digitalocean::edit_zone(access, zone, remove, add).await,
        Source::Vultr => clouds::vultr::edit_zone(access, zone, remove, add).await,
        Source::Linode => clouds::linode::edit_zone(access, zone, remove, add).await,
        Source::Hetzner => clouds::hetzner::edit_zone(access, zone, remove, add).await,
        Source::Contabo => clouds::contabo::edit_zone(access, zone, remove, add).await,
        Source::Namecheap => Err(registrars::namecheap::refuse_changes()),
        Source::Godaddy => registrars::godaddy::edit_zone(access, zone, remove, add).await,
        Source::Porkbun => registrars::porkbun::edit_zone(access, zone, remove, add).await,
        Source::Proxmox
        | Source::Idcloudhost
        | Source::Mikrotik
        | Source::Opnsense
        | Source::Pfsense
        | Source::Coolify
        | Source::Dokploy
        | Source::Portainer
        | Source::Kubernetes => Err(PublishError::NoZone),
    }
}

/// The DNS of one domain at a provider that gives every record an ID.
pub(super) trait RecordsById: Sync {
    type Id: Sync;

    fn delete(&self, id: &Self::Id) -> impl Future<Output = Result<(), PublishError>> + Send;

    fn create(&self, record: &ZoneRecord) -> impl Future<Output = Result<(), PublishError>> + Send;
}

/// Changes a zone one record at a time. A name can't have two aliases, so what has to go is removed first,
/// and put back when the provider then refuses what should take its place.
pub(super) async fn edit_by_id<Zone: RecordsById>(
    zone: &Zone,
    found: &[(Zone::Id, ZoneRecord)],
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let is_in = |records: &[ZoneRecord], record: &ZoneRecord| records.iter().any(|other| other.is_same(record));
    let (gone, kept): (Vec<_>, Vec<_>) = found.iter().partition(|(_, record)| is_in(remove, record));

    for (index, (id, _)) in gone.iter().enumerate() {
        if let Err(error) = zone.delete(id).await {
            put_back(zone, &gone[..index]).await;

            return Err(error);
        }
    }

    for record in add {
        if kept.iter().any(|(_, other)| other.is_same(record)) {
            continue;
        }

        if let Err(error) = zone.create(record).await {
            put_back(zone, &gone).await;

            return Err(error);
        }
    }

    Ok(())
}

async fn put_back<Zone: RecordsById>(zone: &Zone, removed: &[&(Zone::Id, ZoneRecord)]) {
    for (_, record) in removed {
        if let Err(error) = zone.create(record).await {
            tracing::error!(%error, ?record, "a removed DNS record couldn't be put back");
        }
    }
}

/// Whether the world asks a provider about a domain: at nameservers with one of these endings, or at the
/// ones that the zone itself names. Many providers also keep zones that nobody reads.
pub(super) async fn is_served(zone: &str, records: &[ZoneRecord], endings: &[&str]) -> bool {
    let is_named = |nameserver: &str| {
        records
            .iter()
            .any(|record| record.record_type == "NS" && record.name == zone && record.content == nameserver)
    };

    resolve_if_any(zone, NS).await.is_ok_and(|asked| {
        asked
            .iter()
            .map(|nameserver| clean(nameserver))
            .any(|nameserver| is_named(&nameserver) || endings.iter().any(|ending| nameserver.ends_with(ending)))
    })
}

/// The names below a zone that its own NS records hand on to another zone.
pub fn delegated_in<'a>(zone: &str, records: impl IntoIterator<Item = &'a ZoneRecord>) -> Vec<String> {
    let below = format!(".{}", clean(zone));
    let names: BTreeSet<&str> = records
        .into_iter()
        .filter(|record| record.record_type == "NS" && record.name.ends_with(&below))
        .map(|record| record.name.as_str())
        .collect();

    names.into_iter().map(str::to_owned).collect()
}

/// The whole name of a record, of which most providers leave out the domain.
pub(super) fn full_name(label: &str, zone: &str) -> String {
    match label {
        "" | "@" => zone.to_owned(),
        label => clean(&format!("{label}.{zone}")),
    }
}

pub(super) fn text_parts(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().collect();

    letters.chunks(TEXT_PART).map(|part| part.iter().collect()).collect()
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
        // A tunnel only exists inside Cloudflare, so its name never has an address...
        .filter(|record| !record.content.ends_with(TUNNEL_SUFFIX))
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
