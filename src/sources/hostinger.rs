use laravel::http::client::{Error, PendingRequest};
use laravel::numeric::Decimal;
use laravel::task;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::models::{BillingCycle, HostType, Ownership, ServiceKind};
use crate::sources::publish::{PublishError, RecordChange, Step};
use crate::sources::{
    Disk, Observation, ObservedDomain, ObservedRecord, ObservedServer, ObservedSubscription, Specs, ZoneRecord, api,
    clean, general_type, normalize_target, writing_api,
};

const URL: &str = "https://developers.hostinger.com";

/// The nameservers of domains whose DNS is managed at Hostinger. For other domains, Hostinger
/// still lists records, but nobody uses them.
const NAMESERVERS: [&str; 3] = [".dns-parking.com", ".hostinger.com", ".main-hosting.eu"];

#[derive(Deserialize)]
struct PortfolioDomain {
    domain: Option<String>,
    status: String,
    expires_at: Option<Timestamp>,
}

#[derive(Deserialize)]
struct DomainDetails {
    #[serde(default)]
    name_servers: Value,
}

#[derive(Deserialize)]
struct RecordGroup {
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    records: Vec<Record>,
    ttl: Option<u32>,
}

#[derive(Deserialize)]
struct Record {
    content: String,
    #[serde(default)]
    is_disabled: bool,
}

#[derive(Deserialize)]
struct VirtualMachine {
    id: u64,
    hostname: String,
    state: String,
    subscription_id: Option<String>,
    ipv4: Option<Vec<Address>>,
    cpus: Option<u32>,
    /// In megabytes, as is the disk.
    memory: Option<u64>,
    disk: Option<u64>,
    template: Option<Template>,
}

#[derive(Deserialize)]
struct Template {
    name: String,
}

#[derive(Deserialize)]
struct Address {
    address: String,
}

#[derive(Deserialize)]
struct Subscription {
    id: String,
    name: String,
    status: String,
    billing_period: u16,
    billing_period_unit: String,
    currency_code: String,
    renewal_price: i64,
    is_auto_renewed: bool,
    expires_at: Option<Timestamp>,
    next_billing_at: Option<Timestamp>,
}

pub async fn observe(token: &str) -> Result<Observation, Error> {
    let api = api(URL, token);

    let portfolio: Vec<PortfolioDomain> = api.get("/api/domains/v1/portfolio").await?.json()?;
    let owned = portfolio.into_iter().filter_map(|domain| {
        let is_registered = matches!(domain.status.as_str(), "active" | "expired");

        Some((domain.domain.filter(|_| is_registered)?, domain.expires_at))
    });
    // Hostinger allows few requests per minute...
    let domains: Vec<_> = task::map(owned, 2, async |(name, expires_at)| {
        observe_domain(&api, clean(&name), expires_at).await
    })
    .await?
    .into_iter()
    .flatten()
    .collect();

    let machines: Vec<VirtualMachine> = api.get("/api/vps/v1/virtual-machines").await?.json()?;
    let servers: Vec<_> = machines
        .into_iter()
        .filter(|machine| !matches!(machine.state.as_str(), "destroying" | "destroyed"))
        .map(observed_server)
        .collect();

    let subscriptions: Vec<Subscription> = api.get("/api/billing/v1/subscriptions").await?.json()?;
    let mut subscriptions: Vec<_> = subscriptions
        .into_iter()
        .filter(|subscription| !matches!(subscription.status.as_str(), "cancelled" | "transferred" | "future"))
        .map(|subscription| observed_subscription(subscription, &servers))
        .collect();
    match_domains(&mut subscriptions, &domains);

    Ok(Observation {
        domains,
        servers,
        subscriptions,
        ..Observation::default()
    })
}

fn observed_server(machine: VirtualMachine) -> ObservedServer {
    let bytes = |megabytes: u64| megabytes * 1024 * 1024;
    let addresses: Vec<_> = machine
        .ipv4
        .into_iter()
        .flatten()
        .map(|address| address.address)
        .collect();

    ObservedServer {
        name: clean(&machine.hostname),
        address: addresses.first().cloned(),
        reference: Some(machine.id.to_string()),
        host: None,
        host_type: Some(HostType::Vps),
        ownership: Some(Ownership::Paid),
        subscription_ref: machine.subscription_id,
        specs: Specs {
            is_running: Some(machine.state == "running"),
            cpus: machine.cpus,
            memory: machine.memory.map(bytes),
            disks: machine
                .disk
                .map(|size| Disk {
                    mount: None,
                    size: bytes(size),
                    used: None,
                })
                .into_iter()
                .collect(),
            system: machine.template.map(|template| template.name),
            addresses,
            ..Specs::default()
        },
    }
}

/// Reads a domain, unless it's no longer registered at Hostinger. The portfolio can still list those.
async fn observe_domain(
    api: &PendingRequest,
    name: String,
    expires_at: Option<Timestamp>,
) -> Result<Option<ObservedDomain>, Error> {
    let answer = api
        .get("/api/domains/v1/portfolio/{domain}")
        .url_parameters([("domain", name.as_str())])
        .await;
    let details: DomainDetails = match answer {
        Err(Error::Status(response)) if response.status() == 404 => return Ok(None),
        answer => answer?.json()?,
    };
    let nameservers: Vec<String> = details
        .name_servers
        .as_object()
        .into_iter()
        .flat_map(|nameservers| nameservers.values())
        .filter_map(Value::as_str)
        .map(clean)
        .filter(|nameserver| !nameserver.is_empty())
        .collect();

    let is_hosted_here = nameservers
        .iter()
        .any(|nameserver| NAMESERVERS.iter().any(|suffix| nameserver.ends_with(suffix)));

    let records = if is_hosted_here {
        Some(records_of(api, &name).await?)
    } else {
        None
    };

    Ok(Some(ObservedDomain {
        name,
        is_registered: true,
        expires_on: expires_at.and_then(date),
        // Its subscription tells it already, and two reports could keep correcting each other...
        auto_renew: None,
        nameservers,
        records,
    }))
}

pub async fn publish(token: &str, change: &RecordChange) -> Result<(), PublishError> {
    let api = writing_api(URL, token);
    let groups = zone(&api, &change.zone).await?;
    let records: Vec<(&RecordGroup, &Record)> = groups
        .iter()
        .filter(|group| {
            group.hostname(&change.zone) == change.hostname && general_type(&group.record_type) == change.record_type
        })
        .flat_map(|group| group.records.iter().map(move |record| (group, record)))
        .filter(|(_, record)| !record.is_disabled)
        .collect();
    let targets: Vec<_> = records
        .iter()
        .map(|(_, record)| normalize_target(&record.content))
        .collect();

    let domain = [("domain", change.zone.as_str())];
    let content = change.after.as_ref().map(|target| match change.record_type.as_str() {
        "CNAME" => format!("{target}."),
        _ => target.clone(),
    });

    match change.step(&targets)? {
        Step::Add => {
            let is_whole_domain = change.hostname == change.zone;
            let name = change
                .hostname
                .strip_suffix(&format!(".{}", change.zone))
                .unwrap_or("@");
            let record_type = match change.record_type.as_str() {
                "CNAME" if is_whole_domain => "ALIAS",
                record_type => record_type,
            };

            api.post("/api/dns/v1/zones/{domain}/records")
                .url_parameters(domain)
                .json(json!({ "name": name, "type": record_type, "content": content }))
                .await?;
        }
        Step::Replace(index) => {
            let (group, record) = records[index];
            api.patch("/api/dns/v1/zones/{domain}/records")
                .url_parameters(domain)
                .json(json!({
                    "name": group.name,
                    "type": group.record_type,
                    "content": record.content,
                    "new_content": content,
                }))
                .await?;
        }
        Step::Remove(index) => {
            let (group, record) = records[index];
            api.delete("/api/dns/v1/zones/{domain}")
                .url_parameters(domain)
                .json(json!({
                    "filters": [{ "name": group.name, "type": group.record_type, "content": record.content }],
                }))
                .await?;
        }
        Step::Keep(_) | Step::Nothing => {}
    }

    Ok(())
}

pub async fn read_zone(token: &str, domain: &str) -> Result<Vec<ZoneRecord>, PublishError> {
    let groups = zone(&api(URL, token), domain).await?;

    Ok(groups
        .iter()
        .flat_map(|group| group.in_zone(domain))
        .map(|(_, record)| record)
        .collect())
}

pub async fn edit_zone(
    token: &str,
    domain: &str,
    remove: &[ZoneRecord],
    add: &[ZoneRecord],
) -> Result<(), PublishError> {
    let api = writing_api(URL, token);
    let groups = zone(&api, domain).await?;
    let filters: Vec<Value> = groups
        .iter()
        .flat_map(|group| group.in_zone(domain).map(move |(record, found)| (group, record, found)))
        .filter(|(_, _, found)| remove.iter().any(|removed| removed.is_same(found)))
        .map(|(group, record, _)| json!({ "name": group.name, "type": group.record_type, "content": record.content }))
        .collect();

    if !filters.is_empty() {
        api.delete("/api/dns/v1/zones/{domain}")
            .url_parameters([("domain", domain)])
            .json(json!({ "filters": filters }))
            .await?;
    }

    for record in add {
        let label = record.label(domain);
        let mut fields = json!({
            "name": if label.is_empty() { "@" } else { label },
            "type": record.record_type,
            "content": record.absolute_content(),
        });
        if let Some(ttl) = record.ttl {
            fields["ttl"] = json!(ttl);
        }

        api.post("/api/dns/v1/zones/{domain}/records")
            .url_parameters([("domain", domain)])
            .json(fields)
            .await?;
    }

    Ok(())
}

async fn zone(api: &PendingRequest, domain: &str) -> Result<Vec<RecordGroup>, Error> {
    api.get("/api/dns/v1/zones/{domain}")
        .url_parameters([("domain", domain)])
        .await?
        .json()
}

impl RecordGroup {
    fn hostname(&self, domain: &str) -> String {
        match self.name.as_str() {
            "@" | "" => domain.to_owned(),
            name => clean(&format!("{name}.{domain}")),
        }
    }

    /// Every record that is in use, next to how it's written for all providers.
    fn in_zone(&self, domain: &str) -> impl Iterator<Item = (&Record, ZoneRecord)> {
        let hostname = self.hostname(domain);

        self.records
            .iter()
            .filter(|record| !record.is_disabled)
            .map(move |record| {
                let found = ZoneRecord::new(&hostname, &self.record_type, &record.content).with_ttl(self.ttl);

                (record, found)
            })
    }
}

async fn records_of(api: &PendingRequest, domain: &str) -> Result<Vec<ObservedRecord>, Error> {
    let groups = zone(api, domain).await?;

    Ok(groups
        .iter()
        .flat_map(|group| {
            let hostname = group.hostname(domain);

            group
                .records
                .iter()
                .filter(|record| !record.is_disabled)
                .filter_map(move |record| ObservedRecord::new(&hostname, &group.record_type, &record.content, None))
        })
        .collect())
}

fn observed_subscription(subscription: Subscription, servers: &[ObservedServer]) -> ObservedSubscription {
    let server = servers
        .iter()
        .find(|server| server.subscription_ref.as_deref() == Some(&subscription.id));
    let (billing_cycle, cycle_months) = cycle(subscription.billing_period, &subscription.billing_period_unit);
    let ends_at = if subscription.is_auto_renewed {
        subscription.next_billing_at
    } else {
        subscription.expires_at.or(subscription.next_billing_at)
    };

    ObservedSubscription {
        plan_name: match server {
            Some(server) => format!("{} ({})", subscription.name, server.name),
            None => subscription.name.clone(),
        },
        service_kind: if server.is_some() {
            ServiceKind::Vps
        } else {
            service_kind(&subscription.name)
        },
        reference: subscription.id,
        domain: None,
        billing_cycle,
        cycle_months,
        price: Decimal::from(subscription.renewal_price) / Decimal::from(100),
        currency: subscription.currency_code.to_uppercase(),
        expires_on: ends_at.and_then(date),
        auto_renew: subscription.is_auto_renewed,
    }
}

/// Finds out which domain a subscription such as ".COM Domain" is for. Hostinger doesn't tell, but it
/// bills for a domain on the day it expires, or up to a few weeks earlier when it renews by itself.
fn match_domains(subscriptions: &mut [ObservedSubscription], domains: &[ObservedDomain]) {
    for days in [0, 45] {
        let mut pairs = Vec::new();

        for (index, subscription) in subscriptions.iter().enumerate() {
            let is_open = subscription.service_kind == ServiceKind::Domain && subscription.domain.is_none();
            let ending = subscription.plan_name.to_lowercase();
            let ending = ending.split_whitespace().find_map(|word| word.strip_prefix('.'));

            for domain in domains.iter().filter(|_| is_open) {
                let is_taken = subscriptions
                    .iter()
                    .any(|subscription| subscription.domain.as_ref() == Some(&domain.name));

                if !is_taken
                    && domain.name.split_once('.').map(|(_, ending)| ending) == ending
                    && let (Some(billed_on), Some(expires_on)) = (subscription.expires_on, domain.expires_on)
                    && (0..=days).contains(&(expires_on - billed_on).get_days())
                {
                    pairs.push((index, &domain.name));
                }
            }
        }

        for &(index, domain) in &pairs {
            let rivals = pairs.iter().filter(|pair| pair.0 == index || pair.1 == domain);

            if rivals.count() == 1 {
                subscriptions[index].domain = Some(domain.clone());
            }
        }
    }
}

/// Guesses what a subscription is for, because Hostinger only names it.
fn service_kind(name: &str) -> ServiceKind {
    let name = name.to_lowercase();

    if name.starts_with('.') || name.contains("domain") {
        ServiceKind::Domain
    } else if name.contains("mail") {
        ServiceKind::Email
    } else if name.contains("hosting") {
        ServiceKind::SharedHosting
    } else {
        ServiceKind::Other
    }
}

fn cycle(period: u16, unit: &str) -> (Option<BillingCycle>, Option<u16>) {
    let months = match unit {
        "month" => period,
        "year" => period * 12,
        _ => return (None, None),
    };

    match months {
        1 => (Some(BillingCycle::Monthly), None),
        3 => (Some(BillingCycle::Quarterly), None),
        12 => (Some(BillingCycle::Yearly), None),
        _ => (Some(BillingCycle::MultiYear), Some(months)),
    }
}

fn date(time: Timestamp) -> Option<Date> {
    time.in_tz("UTC").ok().map(|time| time.date())
}
