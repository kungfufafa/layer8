//! Reads from public DNS where the email of a domain goes, and who may send email in its name.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::time::Instant;

use laravel::prelude::*;
use laravel::{db, task};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, ToSocketAddrs};

use crate::sources::clean;
use crate::sources::dns::{A, AAAA, DnsError, MX, NS, TXT, resolve, resolve_if_any};
use crate::support::mail_services::dkim_keys;
use crate::support::spf::{self, SpfTerm, has_version, is_spf};

/// Receivers give up on an SPF record that takes more lookups.
const MAX_SPF_LOOKUPS: usize = 10;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct MailRecords {
    /// Whether the domain's nameservers don't answer.
    pub is_broken: bool,
    pub nameservers: Vec<String>,
    /// The servers that receive its email, first choice first.
    pub servers: Vec<MailServer>,
    pub spf: Option<Spf>,
    pub dmarc: Option<String>,
    /// The names of the DKIM keys that were found.
    pub dkim: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailServer {
    pub host: String,
    pub addresses: Vec<String>,
    /// How long it took to say hello. Nothing when it didn't, which can also be because the network
    /// around Layer8 blocks email.
    pub greeting_ms: Option<i32>,
}

/// The record that lists who may send email for a domain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spf {
    pub text: String,
    /// The domains whose lists it takes over, also through each other.
    pub includes: BTreeSet<String>,
    pub fault: Option<SpfFault>,
}

/// Why receivers ignore an SPF record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum SpfFault {
    /// There is more than one.
    Repeated,
    InvalidTerm(String),
    /// The domain that it includes has no list.
    EmptyInclude(String),
    TooManyLookups,
}

/// Reads everything about the email of a domain, except what only its mail servers know.
pub async fn read_mail_records(domain: &str) -> Result<MailRecords, DnsError> {
    let (nameservers, exchanges) = match task::try_join!(resolve(domain, NS), resolve(domain, MX)) {
        Ok(found) => found,
        Err(DnsError::Broken(_)) => {
            return Ok(MailRecords {
                is_broken: true,
                ..MailRecords::default()
            });
        }
        Err(error) => return Err(error),
    };
    let mut nameservers: Vec<_> = nameservers.iter().map(|host| clean(host)).collect();
    nameservers.sort();
    let servers = parse_exchanges(&exchanges);

    if servers.is_empty() {
        return Ok(MailRecords {
            nameservers,
            ..MailRecords::default()
        });
    }

    let policy = format!("_dmarc.{domain}");
    let (spf, policies, keys) = task::try_join!(
        read_spf(domain),
        resolve_if_any(&policy, TXT),
        task::map(dkim_keys(), 4, async |key: &str| {
            let texts = resolve_if_any(&format!("{key}._domainkey.{domain}"), TXT).await?;

            Ok::<_, DnsError>(texts.iter().any(|text| has_key(text)).then(|| key.to_owned()))
        })
    )?;

    Ok(MailRecords {
        is_broken: false,
        nameservers,
        servers,
        spf,
        dmarc: policies.into_iter().find(|text| has_version(text, "v=dmarc1")),
        dkim: keys.into_iter().flatten().collect(),
    })
}

/// Finds a mail server, and says hello to it.
pub async fn read_mail_server(host: &str) -> Result<MailServer, DnsError> {
    let (mut addresses, newer) = task::try_join!(resolve_if_any(host, A), resolve_if_any(host, AAAA))?;
    addresses.extend(newer);

    let greeting_ms = match addresses.first().and_then(|address| address.parse::<IpAddr>().ok()) {
        Some(address) => greet((address, 25)).await,
        None => None,
    };

    Ok(MailServer {
        host: host.to_owned(),
        addresses,
        greeting_ms,
    })
}

/// How long a mail server takes to say hello, which others wait for before they hand over an email.
pub async fn greet(address: impl ToSocketAddrs) -> Option<i32> {
    let started = Instant::now();
    let stream = task::timeout(10.seconds(), TcpStream::connect(address))
        .await
        .ok()?
        .ok()?;
    let mut stream = BufReader::new(stream);
    let mut greeting = String::new();

    task::timeout(20.seconds(), (&mut stream).take(1000).read_line(&mut greeting))
        .await
        .ok()?
        .ok()?;
    let greeting_ms = i32::try_from(started.elapsed().as_millis()).ok();
    stream.write_all(b"QUIT\r\n").await.ok();

    greeting_ms.filter(|_| greeting.starts_with("220"))
}

/// The hosts of MX records such as `10 mail.example.com.`, of which the lowest number comes first.
fn parse_exchanges(records: &[String]) -> Vec<MailServer> {
    let mut exchanges: Vec<(u16, String)> = records
        .iter()
        .filter_map(|record| {
            let (preference, host) = record.split_once(' ')?;

            Some((preference.parse().ok()?, clean(host)))
        })
        // A single dot says that the domain never receives email...
        .filter(|(_, host)| !host.is_empty())
        .collect();
    exchanges.sort();

    exchanges
        .into_iter()
        .map(|(_, host)| MailServer {
            host,
            ..MailServer::default()
        })
        .collect()
}

async fn read_spf(domain: &str) -> Result<Option<Spf>, DnsError> {
    let mut records = spf_records(domain).await?;
    let is_repeated = records.len() > 1;

    if records.is_empty() {
        return Ok(None);
    }

    let mut spf = Spf {
        text: records.swap_remove(0),
        includes: BTreeSet::new(),
        fault: is_repeated.then_some(SpfFault::Repeated),
    };
    let mut lookups = 0;
    let mut pending = vec![spf.text.clone()];

    while let Some(text) = pending.pop() {
        let terms: Vec<(&str, SpfTerm)> = spf::terms(&text).map(|term| (term, SpfTerm::parse(term))).collect();
        lookups += terms.iter().filter(|(_, meaning)| meaning.takes_lookup()).count();

        if let Some((term, _)) = terms.iter().find(|(_, meaning)| *meaning == SpfTerm::Invalid) {
            spf.fault.get_or_insert(SpfFault::InvalidTerm((*term).to_owned()));
        }

        if lookups > MAX_SPF_LOOKUPS {
            spf.fault.get_or_insert(SpfFault::TooManyLookups);
            break;
        }

        for include in terms.iter().filter_map(|(_, meaning)| meaning.includes()) {
            if spf.includes.contains(include) {
                continue;
            }

            match spf_records(include).await?.pop() {
                Some(text) => pending.push(text),
                None => {
                    spf.fault.get_or_insert(SpfFault::EmptyInclude(include.to_owned()));
                }
            }

            spf.includes.insert(include.to_owned());
        }
    }

    Ok(Some(spf))
}

async fn spf_records(domain: &str) -> Result<Vec<String>, DnsError> {
    let mut texts = resolve_if_any(domain, TXT).await?;
    texts.retain(|text| is_spf(text));

    Ok(texts)
}

/// Whether a DKIM record holds a key, which is empty once it was taken back.
pub fn has_key(text: &str) -> bool {
    text.split(';')
        .filter_map(|tag| tag.split_once('='))
        .any(|(name, value)| name.trim() == "p" && !value.trim().is_empty())
}
