//! What an AI can ask the outside world while it chats, because what is recorded can be old. It only
//! reads, and gets no way to run commands of its own: the texts that it reads can come from anyone.

use std::collections::BTreeSet;
use std::net::IpAddr;

use laravel::{ai, task};
use serde_json::{Value, json};

use crate::actions::refresh_inventory;
use crate::ai::agents::Assistant;
use crate::ai::briefing::describe_difference;
use crate::graph::Graph;
use crate::models::{Change, Domain, EntityKey, EntityType, Lifecycle};
use crate::rules::is_host_name;
use crate::sources::{
    Finding, Lookup, Probe, Prober, Registries, RegistryError, is_public, look_up_address, read_records,
};
use crate::support::zones::registrable_domain;

/// How many domains are looked up when an AI asks about all of them.
const MOST_DOMAINS: usize = 50;

/// How many questions are asked at the same time.
const AT_ONCE: usize = 5;

/// Ask the registries right now since when domains are registered, when they expire, with which registrar,
/// and which nameservers they have, next to what is recorded. For a public IP address, it tells which
/// company it belongs to.
#[ai::tool]
pub async fn look_up_registrations(
    assistant: &Assistant,
    /// Domains such as example.com, or IP addresses. Leave it empty for all domains in the inventory.
    #[validate(max_items(50))]
    names: Vec<String>,
) -> Value {
    let graph = assistant.graph();
    let is_everything = names.is_empty();
    let mut names: BTreeSet<String> = if is_everything {
        let domains = graph.domains.iter();

        domains
            .filter(|domain| domain.lifecycle != Lifecycle::Decommissioned)
            .map(|domain| domain.name.clone())
            .collect()
    } else {
        names.iter().map(|name| clean(name)).collect()
    };
    let not_checked: Vec<String> = names.iter().skip(MOST_DOMAINS).cloned().collect();
    names.retain(|name| !not_checked.contains(name));

    let registries = Registries::find().await;
    let checked = task::map(names, AT_ONCE, async |name| {
        Ok::<_, ()>(look_up(&graph, &registries, &name).await)
    })
    .await
    .unwrap_or_default();

    json!({ "today": graph.today, "checked": checked, "not_checked": not_checked })
}

/// Ask public DNS right now which records names have: A, AAAA, CNAME, MX, NS, and TXT.
#[ai::tool]
pub async fn look_up_dns(
    _: &Assistant,
    /// Full names such as www.example.com, or _dmarc.example.com for the DMARC policy.
    #[validate(min_items(1), max_items(20))]
    names: Vec<String>,
) -> Value {
    let read = async |name: String| {
        let name = clean(&name);

        if !is_host_name(&name) {
            return Ok::<_, ()>(json!({ "name": name, "failure": "This isn't a full name, such as www.example.com." }));
        }

        Ok(match read_records(&name).await {
            Ok(records) => json!({ "name": name, "records": records }),
            Err(error) => json!({ "name": name, "failure": error.to_string() }),
        })
    };

    task::map(names, AT_ONCE, read).await.unwrap_or_default().into()
}

/// Visit websites right now: whether they answer, how fast, with which status, and which SSL certificate
/// they show.
#[ai::tool]
pub async fn visit_websites(
    assistant: &Assistant,
    /// Only hostnames, such as www.example.com.
    #[validate(min_items(1), max_items(20))]
    hosts: Vec<String>,
) -> Value {
    let prober = Prober::new(None);
    let visit = async |host: String| {
        let host = clean(&host);

        if !is_host_name(&host) {
            return Ok::<_, ()>(json!({ "host": host, "failure": "This isn't a hostname, such as www.example.com." }));
        }

        let probe = Probe::Host {
            name: host.clone(),
            is_secure: false,
        };
        let mut visit = match prober.check(&probe).await {
            Finding::Answered(answer) => json!({ "status": answer.status, "response_ms": answer.response_ms }),
            Finding::Silent(reason) => json!({ "failure": reason }),
            Finding::Unclear => json!({ "failure": "Layer8 couldn't look." }),
        };
        visit["host"] = json!(host);
        visit["certificate"] = json!(prober.certificate(&host).map(|certificate| json!({
            "issuer": certificate.issuer,
            "issued_at": assistant.time(certificate.issued_at),
            "expires_at": assistant.time(certificate.expires_at),
        })));

        Ok(visit)
    };
    let visits = task::map(hosts, AT_ONCE, visit).await.unwrap_or_default();
    let is_silent = visits.iter().all(|visit| visit["status"].is_null());

    json!({
        "visits": visits,
        "layer8_has_internet": !is_silent || prober.is_online().await,
    })
}

/// Read all linked provider accounts and connected servers again right now, like Layer8 does by itself
/// every hour. Certain corrections are saved right away, unless that was turned off. Returns those, what
/// couldn't be read, and the differences that someone still has to decide about.
#[ai::tool]
pub async fn read_accounts_and_servers(assistant: &Assistant) -> laravel::Result<Value> {
    let latest = Change::query().latest(Change::id).value(Change::id).await?.unwrap_or(0);

    refresh_inventory().await?;
    assistant.refresh().await?;

    let graph = assistant.graph();
    let changes = Change::query()
        .filter(Change::id.gt(latest))
        .order_by(Change::id)
        .pluck(Change::summary)
        .await?;
    let differences = graph.compare().differences;

    Ok(json!({
        "accounts": graph.accounts.iter().map(|account| json!({
            "name": account.name,
            "provider": account.source,
            "read_at": account.synced_at.and_then(|at| assistant.time(at)),
            "failure": account.failure,
        })).collect::<Vec<_>>(),
        "servers": graph.connections.iter().map(|connection| {
            let server = EntityType::ComputeNode.key(connection.compute_node_id);

            json!({
                "item": server.to_string(),
                "name": graph.label(server),
                "read_at": connection.read_at.and_then(|at| assistant.time(at)),
                "failure": connection.failure,
            })
        }).collect::<Vec<_>>(),
        "corrected": changes,
        "differences": differences
            .iter()
            .filter(|difference| difference.ignored_id.is_none())
            .map(describe_difference)
            .collect::<Vec<_>>(),
    }))
}

async fn look_up(graph: &Graph, registries: &Result<Registries, RegistryError>, name: &str) -> Value {
    if let Ok(address) = name.parse::<IpAddr>() {
        if !is_public(name) {
            return json!({ "name": name, "failure": "This address is only used inside a private network." });
        }

        return answer(name, look_up_address(address).await);
    }

    let Some(name) = registrable_domain(name).filter(|name| is_host_name(name)) else {
        return json!({ "name": name, "failure": "This isn't a domain that can be registered." });
    };
    let found = match registries {
        Ok(registries) => registries.look_up(name).await,
        Err(error) => return json!({ "name": name, "failure": error.to_string() }),
    };
    let mut found = answer(name, found);

    if let Some(domain) = graph.domains.iter().find(|domain| domain.name == name) {
        found["item"] = json!(EntityKey::from(domain).to_string());
        found["recorded"] = recorded(graph, domain);
    }

    found
}

fn answer(name: &str, found: Result<Lookup, RegistryError>) -> Value {
    match found {
        Ok(Lookup::Registered(registration)) => json!({ "name": name, "registry": registration }),
        Ok(Lookup::NotRegistered) => json!({ "name": name, "registry": "not registered" }),
        Ok(Lookup::Text(text)) => json!({ "name": name, "registry_says": text }),
        Err(error) => json!({ "name": name, "failure": error.to_string() }),
    }
}

fn recorded(graph: &Graph, domain: &Domain) -> Value {
    let care = graph.domain_care(domain);

    json!({
        "registered_on": care.registered_on,
        "expires_on": care.expires_on,
        "registrar": care.registrar,
        "nameservers": domain.nameservers,
    })
}

fn clean(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}
