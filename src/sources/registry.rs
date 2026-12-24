//! Asks the registries of domains and IP addresses what is registered, and since when.

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;

use laravel::http::client::{self, Error};
use laravel::prelude::*;
use laravel::task;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, ToSocketAddrs};

use crate::sources::{clean, retrying};

/// Which registry to ask about which domains, for all that answer in a format for programs.
const REGISTRIES: &str = "https://data.iana.org/rdap/dns.json";

/// Passes on questions about addresses in other parts of the world.
const ADDRESS_REGISTRY: &str = "https://rdap.arin.net/registry/ip";

/// Knows where the other registries answer.
const WHOIS: &str = "whois.iana.org";

/// How much text a registry gets to answer with.
const MOST_BYTES: u64 = 64 * 1024;
const MOST_CHARACTERS: usize = 1000;

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("the registry doesn't answer")]
    Request(#[from] Error),
    #[error("the registry doesn't answer")]
    Whois(#[from] io::Error),
    #[error("domains under .{0} have no registry that can be asked")]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Registered(Box<Registration>),
    NotRegistered,
    /// What a registry said in words of its own.
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Registration {
    pub registered_on: Option<Date>,
    pub expires_on: Option<Date>,
    pub changed_on: Option<Date>,
    pub registrar: Option<String>,
    pub status: Vec<String>,
    pub nameservers: Vec<String>,
    /// The organization that an address belongs to.
    pub holder: Option<String>,
    pub country: Option<String>,
    /// The first and last address that were registered together.
    pub range: Option<String>,
}

pub struct Registries {
    /// Where each registry answers, by the last part of its domains.
    addresses: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Directory {
    services: Vec<(Vec<String>, Vec<String>)>,
}

impl Registries {
    pub async fn find() -> Result<Self, RegistryError> {
        let directory: Directory = retrying(client::get(REGISTRIES)).await?.json()?;
        let addresses = directory
            .services
            .into_iter()
            .filter_map(|(endings, urls)| Some((endings, urls.into_iter().next()?)))
            .flat_map(|(endings, url)| endings.into_iter().map(move |ending| (ending, url.clone())))
            .collect();

        Ok(Self { addresses })
    }

    pub async fn look_up(&self, domain: &str) -> Result<Lookup, RegistryError> {
        let ending = domain.rsplit('.').next().unwrap_or(domain);

        if let Some(address) = self.addresses.get(ending) {
            return ask(&format!("{}/domain/{domain}", address.trim_end_matches('/'))).await;
        }

        let answer = ask_whois((WHOIS, 43), ending).await?;
        let server = answer.lines().find_map(|line| line.strip_prefix("whois:"));
        let server = server.ok_or_else(|| RegistryError::Unknown(ending.to_owned()))?;

        Ok(parse_whois(&ask_whois((server.trim(), 43), domain).await?))
    }
}

pub async fn look_up_address(address: IpAddr) -> Result<Lookup, RegistryError> {
    ask(&format!("{ADDRESS_REGISTRY}/{address}")).await
}

async fn ask(url: &str) -> Result<Lookup, RegistryError> {
    let request = retrying(client::get(url).header("accept", "application/rdap+json, application/json"));

    // The registry of .com breaks off the connection after a 404, which then only counts by its headers...
    match request.total_timeout(30.seconds()).stream().await {
        Ok(response) => {
            let answer = response.into_response().await?.json()?;

            Ok(Lookup::Registered(Box::new(Registration::read(&answer))))
        }
        Err(Error::Status(response)) if response.status() == 404 => Ok(Lookup::NotRegistered),
        Err(error) => Err(error.into()),
    }
}

/// Asks a server that answers in plain text, and then hangs up.
pub async fn ask_whois(address: impl ToSocketAddrs, question: &str) -> io::Result<String> {
    task::timeout(15.seconds(), async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(format!("{question}\r\n").as_bytes()).await?;

        let mut answer = Vec::new();
        stream.take(MOST_BYTES).read_to_end(&mut answer).await?;

        Ok(String::from_utf8_lossy(&answer).into_owned())
    })
    .await
    .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

/// Reads what most registries answer in the same form. Others are left in their own words, without the
/// people that can be contacted.
pub fn parse_whois(text: &str) -> Lookup {
    let mut found = Registration::default();
    let lines = || {
        text.lines()
            .map(str::trim)
            .take_while(|line| !line.starts_with(">>>"))
            .filter(|line| !line.is_empty() && !line.starts_with(['%', '#']))
    };

    for (name, value) in lines().filter_map(|line| line.split_once(':')) {
        let value = value.trim();

        match name.to_lowercase().as_str() {
            "creation date" | "created" => found.registered_on = day(value),
            "registry expiry date" | "expiry date" | "expires" => found.expires_on = day(value),
            "updated date" | "changed" => found.changed_on = day(value),
            "registrar" => found.registrar = Some(value.to_owned()),
            "domain status" => found.status.extend(value.split(' ').next().map(str::to_owned)),
            "name server" | "nserver" => found.nameservers.push(clean(value)),
            _ => {}
        }
    }

    if found.registered_on.is_some() || found.expires_on.is_some() {
        return Lookup::Registered(Box::new(found));
    }

    let is_contact = |line: &str| {
        let line = line.to_lowercase();

        line.contains('@')
            || ["registrant", "admin", "tech", "billing", "phone", "address"]
                .iter()
                .any(|name| line.starts_with(name))
    };
    let words: Vec<&str> = lines().filter(|line| !is_contact(line)).collect();

    Lookup::Text(words.join("\n").chars().take(MOST_CHARACTERS).collect())
}

impl Registration {
    fn read(answer: &Value) -> Self {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let list = |name: &str| answer[name].as_array().into_iter().flatten();
        let happened = |action: &str| {
            list("events")
                .find(|event| event["eventAction"] == action)
                .and_then(|event| day(event["eventDate"].as_str()?))
        };
        let party = |role: &str| {
            list("entities")
                .find(|entity| {
                    entity["roles"]
                        .as_array()
                        .is_some_and(|roles| roles.contains(&role.into()))
                })
                .and_then(name_of)
        };
        let is_address = answer["objectClassName"] == "ip network";

        Self {
            registered_on: happened("registration"),
            expires_on: happened("expiration"),
            changed_on: happened("last changed"),
            registrar: party("registrar"),
            status: list("status").filter_map(text).collect(),
            nameservers: list("nameservers")
                .filter_map(|nameserver| nameserver["ldhName"].as_str().map(clean))
                .collect(),
            holder: is_address
                .then(|| party("registrant").or_else(|| text(&answer["name"])))
                .flatten(),
            country: text(&answer["country"]),
            range: is_address
                .then(|| {
                    Some(format!(
                        "{} - {}",
                        answer["startAddress"].as_str()?,
                        answer["endAddress"].as_str()?
                    ))
                })
                .flatten(),
        }
    }
}

/// The name on the card of a company, which lists such as `["fn", {}, "text", "Example"]` make up.
fn name_of(entity: &Value) -> Option<String> {
    let card = entity["vcardArray"][1].as_array()?;
    let name = card.iter().find(|line| line[0] == "fn")?[3].as_str()?;

    (!name.is_empty()).then(|| name.to_owned())
}

/// The day of a time such as `2027-03-08T19:12:48Z`.
fn day(time: &str) -> Option<Date> {
    time.get(..10)?.parse().ok()
}
