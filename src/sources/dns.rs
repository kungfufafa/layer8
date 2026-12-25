//! Asks public DNS what a name points at right now.

use std::collections::BTreeMap;

use laravel::http::client::{self, Error};
use laravel::prelude::*;
use laravel::task;
use serde::Deserialize;

use crate::sources::clean;

/// Public resolvers that can be asked over HTTPS, because servers don't always let other DNS requests out.
const RESOLVERS: [&str; 2] = ["https://cloudflare-dns.com/dns-query", "https://dns.google/resolve"];

pub const A: u16 = 1;
pub const NS: u16 = 2;
pub const CNAME: u16 = 5;
pub const MX: u16 = 15;
pub const TXT: u16 = 16;
pub const AAAA: u16 = 28;
pub const SRV: u16 = 33;
pub const CAA: u16 = 257;

#[derive(Debug, thiserror::Error)]
pub enum DnsError {
    #[error(transparent)]
    Request(#[from] Error),
    /// The resolvers work, but the nameservers of the name don't.
    #[error("the nameservers of {0} don't answer")]
    Broken(String),
}

#[derive(Deserialize)]
struct Reply {
    #[serde(rename = "Status")]
    status: u16,
    #[serde(rename = "Answer", default)]
    answers: Vec<Answer>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "type")]
    record_type: u16,
    data: String,
}

/// Every common record of a name, by type.
pub async fn read_records(name: &str) -> Result<BTreeMap<&'static str, Vec<String>>, DnsError> {
    let types = [
        ("A", A),
        ("AAAA", AAAA),
        ("CNAME", CNAME),
        ("MX", MX),
        ("NS", NS),
        ("TXT", TXT),
    ];
    let found = task::map(types, types.len(), async |(label, record_type)| {
        let records = resolve(name, record_type).await?;
        let write = |record: String| {
            if record_type == TXT {
                unquote(&record)
            } else {
                clean(&record)
            }
        };

        Ok::<_, DnsError>((label, records.into_iter().map(write).collect::<Vec<_>>()))
    })
    .await?;
    let mut records: BTreeMap<_, _> = found.into_iter().filter(|(_, records)| !records.is_empty()).collect();

    // Next to an alias, these are the records of the name that it leads to...
    if records.contains_key("CNAME") {
        records.retain(|label, _| matches!(*label, "A" | "AAAA" | "CNAME"));
    }

    Ok(records)
}

pub async fn resolve(name: &str, record_type: u16) -> Result<Vec<String>, DnsError> {
    let mut failure = DnsError::Broken(name.to_owned());

    for resolver in RESOLVERS {
        match ask(resolver, name, record_type).await {
            // Without such a name, there are no records either...
            Ok(reply) if matches!(reply.status, 0 | 3) => {
                return Ok(reply
                    .answers
                    .into_iter()
                    .filter(|answer| answer.record_type == record_type)
                    .map(|answer| answer.data)
                    .collect());
            }
            Ok(_) => {}
            Err(error) => failure = error.into(),
        }
    }

    Err(failure)
}

/// Finds nothing for a name that has nameservers of its own which don't answer.
pub async fn resolve_if_any(name: &str, record_type: u16) -> Result<Vec<String>, DnsError> {
    match resolve(name, record_type).await {
        Err(DnsError::Broken(_)) => Ok(Vec::new()),
        found => Ok(found?
            .into_iter()
            .map(|data| if record_type == TXT { unquote(&data) } else { data })
            .collect()),
    }
}

async fn ask(resolver: &str, name: &str, record_type: u16) -> Result<Reply, Error> {
    client::get(resolver)
        .query([("name", name), ("type", &record_type.to_string())])
        .header("accept", "application/dns-json")
        .timeout(5.seconds())
        .ensure_successful()
        .await?
        .json()
}

/// Joins the parts that a long text is split into. Not every resolver writes them in quotes.
pub(super) fn unquote(data: &str) -> String {
    if !data.starts_with('"') {
        return data.to_owned();
    }

    data.split('"').skip(1).step_by(2).collect()
}
