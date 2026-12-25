use laravel::http::client::{self, PendingRequest};
use laravel::lang;
use laravel::task;
use laravel::time::civil::Date;
use roxmltree::{Document, Node};

use super::CONCURRENCY;
use crate::sources::zone::{delegated_in, full_name};
use crate::sources::{Access, Observation, ObserveError, ObservedDomain, PublishError, ZoneRecord, clean, retrying};

const URL: &str = "https://api.namecheap.com/xml.response";

/// How many domains are listed at once.
const PAGE: usize = 100;

struct Domain {
    name: String,
    expires_on: Option<Date>,
    auto_renew: Option<bool>,
    is_hosted_here: bool,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = api(access)?;
    let mut found: Vec<Domain> = Vec::new();

    for page in 1.. {
        let page = page.to_string();
        let (domains, total) = ask(
            &api,
            "namecheap.domains.getList",
            &[("PageSize", &PAGE.to_string()), ("Page", &page)],
            |answer| {
                (
                    all(answer, "Domain").filter_map(Domain::read).collect::<Vec<_>>(),
                    total(answer),
                )
            },
        )
        .await?;
        let is_empty = domains.is_empty();
        found.extend(domains);

        if is_empty || found.len() >= total {
            break;
        }
    }

    let domains = task::map(found, CONCURRENCY, async |domain: Domain| {
        let (nameservers, records) = if domain.is_hosted_here {
            (Vec::new(), records_in(&api, &domain.name).await?)
        } else {
            (nameservers_of(&api, &domain.name).await?, Vec::new())
        };

        Ok::<_, ObserveError>(ObservedDomain {
            is_registered: true,
            expires_on: domain.expires_on,
            auto_renew: domain.auto_renew,
            nameservers,
            records: domain
                .is_hosted_here
                .then(|| records.iter().filter_map(ZoneRecord::for_visitors).collect()),
            delegated: delegated_in(&domain.name, &records),
            name: domain.name,
        })
    })
    .await?;

    Ok(Observation {
        domains,
        ..Observation::default()
    })
}

pub async fn read_zone(access: &Access, zone: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    Ok(records_in(&api(access)?, zone).await?)
}

/// Changing one record means sending all of them again, while the list of them leaves out some, so those
/// would be lost.
pub fn refuse_changes() -> PublishError {
    PublishError::Refused(lang::get!(
        "It can only replace all records at once, and doesn't tell about some of them, such as SRV. Change it there."
    ))
}

fn api(access: &Access) -> Result<PendingRequest, ObserveError> {
    let [user, key, address] = access.parts()?;

    Ok(retrying(client::base_url(URL)).query([
        ("ApiUser", user),
        ("ApiKey", key),
        ("UserName", user),
        ("ClientIp", address),
    ]))
}

async fn records_in(api: &PendingRequest, zone: &str) -> Result<Vec<ZoneRecord>, ObserveError> {
    ask(api, "namecheap.domains.dns.getHosts", &split(zone), |answer| {
        all(answer, "host")
            .filter(|host| host.attribute("IsActive") != Some("false"))
            .filter_map(|host| {
                let record_type = host.attribute("Type")?;
                let address = host.attribute("Address")?;
                let content = match record_type {
                    "MX" => format!("{} {address}", host.attribute("MXPref").unwrap_or("0")),
                    _ => address.to_owned(),
                };
                let ttl = host.attribute("TTL").and_then(|ttl| ttl.parse().ok());

                Some(ZoneRecord::new(&full_name(host.attribute("Name")?, zone), record_type, &content).with_ttl(ttl))
            })
            .collect()
    })
    .await
}

async fn nameservers_of(api: &PendingRequest, domain: &str) -> Result<Vec<String>, ObserveError> {
    ask(api, "namecheap.domains.dns.getList", &split(domain), |answer| {
        all(answer, "Nameserver")
            .filter_map(|nameserver| nameserver.text())
            .map(clean)
            .collect()
    })
    .await
}

fn ask<T>(
    api: &PendingRequest,
    command: &str,
    parameters: &[(&str, &str)],
    read: impl FnOnce(&Document) -> T + Send,
) -> impl Future<Output = Result<T, ObserveError>> + Send {
    let request = api.get("").query([("Command", command)]).query(parameters.to_vec());

    async move {
        let response = request.await?;
        let answer = response.text();
        let answer = Document::parse(&answer).map_err(|error| ObserveError::Refused(error.to_string()))?;

        match all(&answer, "Error").next() {
            Some(error) => Err(failure(&error)),
            None => Ok(read(&answer)),
        }
    }
}

/// Everything that is wrong with the key, the user, or the address that is asked from has a number that
/// starts like this.
fn failure(error: &Node) -> ObserveError {
    let reason = error.text().unwrap_or_default().trim();

    if error
        .attribute("Number")
        .is_some_and(|number| number.starts_with("101"))
    {
        return ObserveError::NotAllowed(reason.to_owned());
    }

    ObserveError::Refused(reason.to_owned())
}

fn all<'a, 'input>(answer: &'a Document<'input>, name: &'a str) -> impl Iterator<Item = Node<'a, 'input>> {
    answer.descendants().filter(move |node| node.tag_name().name() == name)
}

fn total(answer: &Document) -> usize {
    all(answer, "TotalItems")
        .next()
        .and_then(|total| total.text()?.trim().parse().ok())
        .unwrap_or_default()
}

fn split(domain: &str) -> [(&'static str, &str); 2] {
    let (name, ending) = domain.split_once('.').unwrap_or((domain, ""));

    [("SLD", name), ("TLD", ending)]
}

impl Domain {
    fn read(node: Node) -> Option<Self> {
        Some(Self {
            name: clean(node.attribute("Name")?),
            expires_on: node
                .attribute("Expires")
                .and_then(|date| Date::strptime("%m/%d/%Y", date).ok()),
            auto_renew: node
                .attribute("AutoRenew")
                .and_then(|flag| flag.to_ascii_lowercase().parse().ok()),
            is_hosted_here: node.attribute("IsOurDNS") == Some("true"),
        })
    }
}
