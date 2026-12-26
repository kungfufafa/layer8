//! Programs that run apps on servers for someone, and know which domain leads to which app.

pub(super) mod coolify;
pub(super) mod dokploy;
pub(super) mod kubernetes;
pub(super) mod portainer;

use std::collections::HashSet;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::sources::discovery::{ObservedProxy, ObservedRule, ObservedStore, ObservedWorkload, ServerDiscovery};
use crate::sources::dns::{A, resolve_if_any};
use crate::sources::is_public;

/// How many apps are read at a time.
const CONCURRENCY: usize = 4;

/// What the images of databases are called, and the kind of data store that they are.
const STORE_IMAGES: [(&str, &str); 18] = [
    ("clickhouse", "clickhouse"),
    ("dragonfly", "redis"),
    ("elasticsearch", "elasticsearch"),
    ("kafka", "kafka"),
    ("keydb", "redis"),
    ("mariadb", "mariadb"),
    ("memcached", "memcached"),
    ("minio", "object_storage"),
    ("mongo", "mongodb"),
    ("mssql", "sqlserver"),
    ("mysql", "mysql"),
    ("percona", "mysql"),
    ("postgis", "postgresql"),
    ("postgres", "postgresql"),
    ("rabbitmq", "rabbitmq"),
    ("redis", "redis"),
    ("timescaledb", "postgresql"),
    ("valkey", "redis"),
];

/// Words in the names of images that only have to do with a database, such as to look into it or to
/// measure it.
const STORE_TOOLS: [&str; 7] = [
    "admin",
    "backup",
    "commander",
    "exporter",
    "express",
    "insight",
    "operator",
];

/// A server that a panel runs apps on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedHost {
    /// What the panel calls it, which stays the same when it gets another name.
    pub reference: String,
    pub name: String,
    pub address: Option<String>,
    /// The addresses that visitors come in at, when those aren't the ones of the server.
    pub entrances: Vec<String>,
    /// The servers that it consists of, when it's a cluster.
    pub nodes: Option<Vec<ObservedNode>>,
    pub found: ServerDiscovery,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedNode {
    pub name: String,
    pub addresses: Vec<String>,
}

/// An app that a panel runs.
struct App {
    name: String,
    /// Tells it apart from another app with the same name.
    reference: String,
    sites: Vec<Site>,
    framework: Option<String>,
    /// The port that it listens on, unless a site has another one.
    port: Option<u16>,
}

/// Where visitors find an app.
#[derive(Clone, Debug, PartialEq)]
struct Site {
    host: String,
    path: Option<String>,
    is_secure: bool,
    port: Option<u16>,
}

impl App {
    fn port(&self) -> Option<u16> {
        self.sites.iter().find_map(|site| site.port).or(self.port)
    }
}

impl Site {
    /// Reads an address such as `https://example.com:3000/api`, in which the port is the one of the app.
    fn at(url: &str) -> Option<Self> {
        let url = url.trim();
        let url = Url::parse(url).or_else(|_| Url::parse(&format!("http://{url}"))).ok()?;
        let path = url.path().trim_end_matches('/');

        Some(Self {
            host: url.host_str()?.to_lowercase(),
            path: (!path.is_empty()).then(|| path.to_owned()),
            is_secure: url.scheme() == "https",
            port: url.port(),
        })
    }

    /// Reads several addresses, with commas between them.
    fn all(urls: &str) -> Vec<Self> {
        urls.split(',').filter_map(Self::at).collect()
    }
}

/// Puts together what a server would say about itself, when this proxy is in front of its apps.
fn discovery(proxy: Option<&str>, apps: &[App], stores: Vec<ObservedStore>) -> ServerDiscovery {
    let names = service_names(apps);
    let mut rules: Vec<ObservedRule> = Vec::new();

    for (app, name) in apps.iter().zip(&names) {
        for site in &app.sites {
            let rule = ObservedRule {
                match_host: Some(site.host.clone()),
                match_path: site.path.clone(),
                listener_port: if site.is_secure { 443 } else { 80 },
                target_port: site.port.or(app.port),
                target_service: Some(name.clone()),
            };
            let matches = |rule: &ObservedRule| (rule.match_host.clone(), rule.match_path.clone(), rule.listener_port);

            // The inventory follows one way for every address...
            if !rules.iter().any(|known| matches(known) == matches(&rule)) {
                rules.push(rule);
            }
        }
    }

    let terminates_tls = rules.iter().any(|rule| rule.listener_port == 443);
    let proxy = proxy.filter(|_| !rules.is_empty()).map(|program| ObservedProxy {
        program: program.to_owned(),
        config_location: None,
        terminates_tls,
        ports: if terminates_tls { vec![80, 443] } else { vec![80] },
        rules,
    });

    ServerDiscovery {
        scanned: true,
        proxies: proxy.into_iter().collect(),
        workloads: apps
            .iter()
            .zip(names)
            .map(|(app, service_name)| ObservedWorkload {
                service_name,
                framework_kind: app.framework.clone(),
                runtime_kind: "docker".to_owned(),
                listen_address: None,
                listen_port: app.port(),
                socket: None,
                databases: Vec::new(),
            })
            .collect(),
        stores: with_distinct_names(stores),
        ..ServerDiscovery::default()
    }
}

/// An app goes by its first domain, like the ones that are found on a server itself. One that only has a
/// path of a domain, or none at all, keeps the name that it has in the panel.
fn service_names(apps: &[App]) -> Vec<String> {
    let mut taken = HashSet::new();
    let hosts: Vec<Option<&str>> = apps
        .iter()
        .map(|app| {
            let mut whole = app.sites.iter().filter(|site| site.path.is_none());

            whole
                .find(|site| taken.insert(site.host.as_str()))
                .map(|site| site.host.as_str())
        })
        .collect();
    let is_repeated = |name: &str| {
        let named = apps.iter().zip(&hosts).filter(|(_, host)| host.is_none());

        named.filter(|(app, _)| app.name.eq_ignore_ascii_case(name)).count() > 1
    };

    apps.iter()
        .zip(&hosts)
        .map(|(app, host)| match host {
            Some(host) => (*host).to_owned(),
            None if is_repeated(&app.name) => format!("{} ({})", app.name, app.reference),
            None => app.name.clone(),
        })
        .collect()
}

/// Leaves only the container to go by when several projects have a database with the same name.
fn with_distinct_names(mut stores: Vec<ObservedStore>) -> Vec<ObservedStore> {
    let names: Vec<Option<String>> = stores
        .iter()
        .map(|store| store.name.as_ref().map(|name| name.to_lowercase()))
        .collect();

    for (store, name) in stores.iter_mut().zip(&names) {
        if names.iter().filter(|other| *other == name).count() > 1 {
            store.name = None;
        }
    }

    stores
}

/// The address of a server that a panel may only know by its name.
async fn address_at(host: &str) -> Option<String> {
    let host = host.trim().trim_matches(['[', ']']);

    if let Ok(address) = host.parse::<IpAddr>() {
        return (!address.is_loopback()).then(|| host.to_owned());
    }

    let addresses = resolve_if_any(host, A).await.ok()?;

    addresses.into_iter().find(|address| is_public(address))
}

/// The kind of data store that an image such as `docker.io/library/postgres:17` is for.
fn store_kind(image: &str) -> Option<&'static str> {
    let name = image_name(image);

    if STORE_TOOLS.iter().any(|tool| name.contains(tool)) {
        return None;
    }

    STORE_IMAGES
        .iter()
        .find(|(word, _)| name.contains(word))
        .map(|(_, kind)| *kind)
}

/// A port that a panel gives as a number or as text.
fn port_in(value: &Value) -> Option<u16> {
    let port = match value {
        Value::Number(number) => u16::try_from(number.as_u64()?).ok(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };

    port.filter(|port| *port != 0)
}

/// The last part of an image, without its version.
fn image_name(image: &str) -> String {
    let image = image.split('@').next().unwrap_or(image);
    let name = image.rsplit('/').next().unwrap_or(image);

    name.split(':').next().unwrap_or(name).to_lowercase()
}
