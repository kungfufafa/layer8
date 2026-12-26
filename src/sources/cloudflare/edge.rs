//! Reads what runs at Cloudflare itself: tunnels, Workers, Pages, and what those keep data in.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::http::client::{Error, PendingRequest};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::all_pages;
use crate::sources::{
    EdgePart, ObservedConnector, ObservedEdge, ObservedIngress, ObservedProgram, ObservedResource, ObservedRoute,
    ObservedStore, ObservedTunnel, ProgramKind, TunnelStatus, UsedData,
};

/// How many tunnels, Workers, or zones are asked about at the same time.
const AT_ONCE: usize = 4;

/// What Cloudflare answers about buckets as long as nobody has turned them on.
const BUCKETS_ARE_OFF: u64 = 10042;

#[derive(Deserialize)]
struct Answer<T> {
    result: T,
}

#[derive(Deserialize)]
struct Account {
    id: String,
}

#[derive(Deserialize)]
struct Tunnel {
    id: String,
    name: String,
    status: Option<TunnelStatus>,
    config_src: Option<String>,
}

#[derive(Deserialize)]
struct Client {
    version: Option<String>,
    #[serde(default)]
    conns: Vec<Connection>,
}

#[derive(Deserialize)]
struct Connection {
    colo_name: Option<String>,
    origin_ip: Option<String>,
}

#[derive(Deserialize)]
struct Script {
    #[serde(rename = "id")]
    name: String,
    handlers: Option<Vec<String>>,
    /// Left out by older versions of the API.
    routes: Option<Vec<Route>>,
}

#[derive(Clone, Deserialize)]
struct Route {
    pattern: String,
    script: Option<String>,
}

#[derive(Deserialize)]
struct WorkerDomain {
    hostname: String,
    service: String,
}

#[derive(Deserialize)]
struct Project {
    name: String,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    deployment_configs: Value,
}

#[derive(Deserialize)]
struct Bucket {
    name: String,
}

#[derive(Deserialize)]
struct Database {
    uuid: String,
    name: String,
}

#[derive(Deserialize)]
struct Namespace {
    id: String,
    title: String,
}

/// Something that a program uses, of which often only the ID is known at first.
#[derive(Debug, PartialEq)]
enum Binding {
    Bucket(String),
    Database(String),
    Namespace(String),
    Queue(String),
    Worker(String),
}

/// Reads everything that the token lets it see. What it doesn't is listed instead, because DNS alone
/// is worth reading too.
pub(super) async fn observe(
    api: &PendingRequest,
    mut accounts: BTreeSet<String>,
    zones: Vec<String>,
) -> Result<Option<ObservedEdge>, Error> {
    if zones.is_empty() {
        let found: Option<Vec<Account>> =
            if_readable(all_pages(&api.get("/accounts").query([("per_page", "50")])).await)?;
        accounts.extend(found.unwrap_or_default().into_iter().map(|account| account.id));
    }

    if accounts.is_empty() {
        return Ok(None);
    }

    let (found, zone_routes) = task::try_join!(
        task::map(accounts, 2, async |account: String| observe_account(api, &account)
            .await),
        task::map(zones, AT_ONCE, async |zone: String| {
            let request = api
                .get("/zones/{zone}/workers/routes")
                .url_parameters([("zone", zone.as_str())]);

            if_readable(all_pages::<Route>(&request).await)
        }),
    )?;

    let mut edge = ObservedEdge::default();
    let mut unread = BTreeSet::new();
    let mut routes = Vec::new();
    let mut domains = Vec::new();
    let mut knows_routes = true;

    for account in found {
        edge.tunnels.extend(account.tunnels);
        edge.programs.extend(account.programs);
        edge.stores.extend(account.stores);
        unread.extend(account.unread);
        routes.extend(account.routes);
        domains.extend(account.domains);
        knows_routes &= account.knows_routes;
    }

    // The list of Workers often has their routes too...
    if zone_routes.iter().any(Option::is_none) && !knows_routes {
        unread.insert(EdgePart::Routes);
    }

    routes.extend(zone_routes.into_iter().flatten().flatten());
    edge.routes = in_order(&routes, domains);
    edge.stores = merged(edge.stores);
    edge.unread = unread.into_iter().collect();

    Ok(Some(edge))
}

#[derive(Default)]
struct FoundInAccount {
    tunnels: Vec<ObservedTunnel>,
    programs: Vec<ObservedProgram>,
    stores: Vec<ObservedStore>,
    routes: Vec<Route>,
    /// The hostnames that belong to a program as a whole.
    domains: Vec<(String, ProgramKind, String)>,
    knows_routes: bool,
    unread: Vec<EdgePart>,
}

async fn observe_account(api: &PendingRequest, account: &str) -> Result<FoundInAccount, Error> {
    let list = |path: &str, per_page: &str| {
        api.get(path)
            .url_parameters([("account", account)])
            .query([("per_page", per_page)])
    };
    let tunnels = list("/accounts/{account}/cfd_tunnel", "100").query([("is_deleted", "false")]);
    let scripts = list("/accounts/{account}/workers/scripts", "100");
    let domains = list("/accounts/{account}/workers/domains", "100");
    // More than 10 of them at once are refused...
    let projects = list("/accounts/{account}/pages/projects", "10");
    let databases = list("/accounts/{account}/d1/database", "1000");
    let namespaces = list("/accounts/{account}/storage/kv/namespaces", "1000");

    let (tunnels, scripts, domains, projects, databases, namespaces, buckets) = task::try_join!(
        async { if_readable(all_pages::<Tunnel>(&tunnels).await) },
        async { if_readable(all_pages::<Script>(&scripts).await) },
        async { if_readable(all_pages::<WorkerDomain>(&domains).await) },
        async { if_readable(all_pages::<Project>(&projects).await) },
        async { if_readable(all_pages::<Database>(&databases).await) },
        async { if_readable(all_pages::<Namespace>(&namespaces).await) },
        read_buckets(api, account),
    )?;

    let unread = [
        (EdgePart::Tunnels, tunnels.is_none()),
        (EdgePart::Workers, scripts.is_none()),
        (EdgePart::Pages, projects.is_none()),
        (EdgePart::Buckets, buckets.is_none()),
        (EdgePart::Databases, databases.is_none()),
        (EdgePart::Namespaces, namespaces.is_none()),
    ];
    let unread = unread.into_iter().filter(|(_, is_unread)| *is_unread);

    let mut found = FoundInAccount {
        unread: unread.map(|(part, _)| part).collect(),
        knows_routes: scripts
            .as_ref()
            .is_some_and(|scripts| scripts.iter().all(|script| script.routes.is_some())),
        ..FoundInAccount::default()
    };
    let names = Names {
        databases: by_id(
            databases
                .iter()
                .flatten()
                .map(|database| (&database.uuid, &database.name)),
        ),
        namespaces: by_id(
            namespaces
                .iter()
                .flatten()
                .map(|namespace| (&namespace.id, &namespace.title)),
        ),
    };

    let scripts = scripts.unwrap_or_default();
    found.routes = scripts
        .iter()
        .filter_map(|script| script.routes.clone())
        .flatten()
        .collect();
    found.domains = domains
        .into_iter()
        .flatten()
        .map(|domain| (domain.hostname, ProgramKind::Worker, domain.service))
        .collect();

    let (tunnels, workers) = task::try_join!(
        task::map(tunnels.unwrap_or_default(), AT_ONCE, async |tunnel: Tunnel| {
            read_tunnel(api, account, tunnel).await
        }),
        task::map(scripts, AT_ONCE, async |script: Script| {
            let bindings = read_bindings(api, account, &script.name).await?;

            Ok::<_, Error>(names.program(ProgramKind::Worker, &script.name, role_of(&script), bindings))
        }),
    )?;
    found.tunnels = tunnels;
    found.programs = workers;

    for project in projects.unwrap_or_default() {
        let bindings = bindings_of_project(&project.deployment_configs["production"]);
        found
            .programs
            .push(names.program(ProgramKind::Pages, &project.name, "web", bindings));
        found.domains.extend(
            project
                .domains
                .into_iter()
                .filter(|domain| !domain.ends_with(".pages.dev"))
                .map(|domain| (domain, ProgramKind::Pages, project.name.clone())),
        );
    }

    // Buckets and databases hold data of their own, and the rest only matters to the programs that use it...
    let named = |store: &str, names: Vec<String>| names.into_iter().map(|name| used(store, name)).collect::<Vec<_>>();
    let mut data = named("r2", buckets.unwrap_or_default());
    data.extend(named("d1", names.databases.into_values().collect()));
    data.extend(found.programs.iter().flat_map(|program| program.data.clone()));
    found.stores = stores_of(data);

    Ok(found)
}

async fn read_tunnel(api: &PendingRequest, account: &str, tunnel: Tunnel) -> Result<ObservedTunnel, Error> {
    let about = |path: &str| {
        api.get(path)
            .url_parameters([("account", account), ("tunnel", tunnel.id.as_str())])
    };
    let status = tunnel.status.unwrap_or(TunnelStatus::Unknown);
    let is_running = matches!(status, TunnelStatus::Healthy | TunnelStatus::Degraded);
    let is_kept_here = tunnel.config_src.as_deref() != Some("local");

    let clients = about("/accounts/{account}/cfd_tunnel/{tunnel}/connections");
    let configuration = about("/accounts/{account}/cfd_tunnel/{tunnel}/configurations");
    let (clients, configuration) = task::try_join!(
        async {
            if is_running {
                if_readable(read::<Vec<Client>>(&clients).await)
            } else {
                Ok(None)
            }
        },
        async {
            if is_kept_here {
                if_readable(read::<Value>(&configuration).await)
            } else {
                Ok(None)
            }
        },
    )?;
    let config = configuration.map(|configuration| configuration["config"].clone());

    Ok(ObservedTunnel {
        id: tunnel.id.to_lowercase(),
        name: tunnel.name,
        status,
        connectors: clients.into_iter().flatten().map(connector_of).collect(),
        is_private_network: config
            .as_ref()
            .is_some_and(|config| config["warp-routing"]["enabled"] == Value::Bool(true)),
        ingress: config.map(|config| {
            let rules = config["ingress"].as_array().cloned().unwrap_or_default();

            rules.iter().filter_map(ingress_of).collect()
        }),
    })
}

fn connector_of(client: Client) -> ObservedConnector {
    let places: BTreeSet<_> = client
        .conns
        .iter()
        // A data center such as `sin08` is one of several in the same city...
        .filter_map(|connection| {
            Some(
                connection
                    .colo_name
                    .as_ref()?
                    .trim_end_matches(char::is_numeric)
                    .to_uppercase(),
            )
        })
        .collect();

    ObservedConnector {
        address: client.conns.into_iter().find_map(|connection| connection.origin_ip),
        version: client.version,
        places: places.into_iter().collect(),
    }
}

fn ingress_of(rule: &Value) -> Option<ObservedIngress> {
    ObservedIngress::new(
        rule["hostname"].as_str(),
        rule["path"].as_str(),
        rule["service"].as_str(),
    )
}

async fn read_bindings(api: &PendingRequest, account: &str, script: &str) -> Result<Vec<Binding>, Error> {
    let request = api
        .get("/accounts/{account}/workers/scripts/{script}/settings")
        .url_parameters([("account", account), ("script", script)]);
    let settings = if_readable(read::<Value>(&request).await)?.unwrap_or_default();
    let bindings = settings["bindings"].as_array().cloned().unwrap_or_default();

    // The others can hold passwords, so nothing else of them is kept...
    Ok(bindings
        .iter()
        .filter_map(|binding| {
            let text = |field: &str| binding[field].as_str().map(str::to_owned);

            Some(match binding["type"].as_str()? {
                "r2_bucket" => Binding::Bucket(text("bucket_name")?),
                "d1" => Binding::Database(text("database_id").or_else(|| text("id"))?),
                "kv_namespace" => Binding::Namespace(text("namespace_id")?),
                "queue" => Binding::Queue(text("queue_name")?),
                "service" => Binding::Worker(text("service")?),
                _ => return None,
            })
        })
        .collect())
}

/// Reads what a Pages project uses, which has a list for every kind.
fn bindings_of_project(config: &Value) -> Vec<Binding> {
    type Bind = fn(String) -> Binding;

    let kinds: [(&str, &str, Bind); 5] = [
        ("r2_buckets", "name", Binding::Bucket),
        ("d1_databases", "id", Binding::Database),
        ("kv_namespaces", "namespace_id", Binding::Namespace),
        ("queue_producers", "name", Binding::Queue),
        ("services", "service", Binding::Worker),
    ];

    kinds
        .iter()
        .flat_map(|(list, field, binding)| {
            let entries = config[*list]
                .as_object()
                .into_iter()
                .flat_map(|entries| entries.values());

            entries.filter_map(|entry| Some(binding(entry[*field].as_str()?.to_owned())))
        })
        .collect()
}

/// What databases and namespaces are called, which programs only know by their ID.
struct Names {
    databases: HashMap<String, String>,
    namespaces: HashMap<String, String>,
}

impl Names {
    fn program(&self, kind: ProgramKind, name: &str, role: &str, bindings: Vec<Binding>) -> ObservedProgram {
        let mut data = BTreeSet::new();
        let mut calls = BTreeSet::new();

        for binding in bindings {
            match binding {
                Binding::Bucket(name) => {
                    data.insert(used("r2", name));
                }
                Binding::Database(id) => data.extend(self.databases.get(&id).map(|name| used("d1", name.clone()))),
                Binding::Namespace(id) => {
                    data.extend(self.namespaces.get(&id).map(|name| used("workers_kv", name.clone())))
                }
                Binding::Queue(name) => {
                    data.insert(used("queues", name));
                }
                Binding::Worker(other) => {
                    calls.insert(other);
                }
            }
        }

        ObservedProgram {
            kind,
            name: name.to_owned(),
            role: role.to_owned(),
            data: data.into_iter().collect(),
            calls: calls.into_iter().filter(|other| other != name).collect(),
        }
    }
}

fn used(store: &str, name: String) -> UsedData {
    UsedData {
        store: store.to_owned(),
        name,
    }
}

fn by_id<'a>(pairs: impl Iterator<Item = (&'a String, &'a String)>) -> HashMap<String, String> {
    pairs.map(|(id, name)| (id.clone(), name.clone())).collect()
}

fn stores_of(data: Vec<UsedData>) -> Vec<ObservedStore> {
    let mut stores: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for UsedData { store, name } in data {
        stores.entry(store).or_default().insert(name);
    }

    stores
        .into_iter()
        .map(|(kind, names)| {
            let resource = match kind.as_str() {
                "r2" => "bucket",
                "d1" => "database",
                "workers_kv" => "kv_namespace",
                _ => "queue",
            };

            ObservedStore {
                kind,
                name: None,
                container: None,
                resources: names
                    .into_iter()
                    .map(|name| ObservedResource {
                        name,
                        kind: resource.to_owned(),
                    })
                    .collect(),
                open_port: None,
            }
        })
        .collect()
}

/// One token can see several accounts, each with the same kinds of stores.
fn merged(stores: Vec<ObservedStore>) -> Vec<ObservedStore> {
    stores_of(
        stores
            .into_iter()
            .flat_map(|store| {
                let kind = store.kind;

                store
                    .resources
                    .into_iter()
                    .map(move |resource| used(&kind, resource.name))
            })
            .collect(),
    )
}

/// What a Worker is there for: visitors, a queue, or a schedule.
fn role_of(script: &Script) -> &'static str {
    let handlers = script.handlers.as_deref().unwrap_or_default();
    let handles = |name: &str| handlers.iter().any(|handler| handler == name);

    if handlers.is_empty() || handles("fetch") {
        "web"
    } else if handles("scheduled") && !handles("queue") {
        "scheduler"
    } else {
        "worker"
    }
}

/// A host, and the start of the path unless it's about everything.
type Place = (String, Option<String>);

/// A route wins from a hostname that belongs to a program as a whole, like at Cloudflare.
fn in_order(routes: &[Route], domains: Vec<(String, ProgramKind, String)>) -> Vec<ObservedRoute> {
    let mut found: BTreeMap<Place, Option<(ProgramKind, String)>> = BTreeMap::new();

    for Route { pattern, script } in routes {
        for place in places_of(pattern) {
            let program = script.clone().filter(|script| !script.is_empty());
            found
                .entry(place)
                .or_insert_with(|| program.map(|name| (ProgramKind::Worker, name)));
        }
    }

    for (host, kind, name) in domains {
        found.entry((host.to_lowercase(), None)).or_insert(Some((kind, name)));
    }

    found
        .into_iter()
        .map(|((host, path), program)| ObservedRoute { host, path, program })
        .collect()
}

/// The hosts and the path that a pattern such as `*example.com/api/*` is about.
fn places_of(pattern: &str) -> Vec<Place> {
    let pattern = pattern.split_once("://").map_or(pattern, |(_, rest)| rest);
    let (host, path) = match pattern.find('/') {
        Some(at) => pattern.split_at(at),
        None => (pattern, "/"),
    };
    let host = host.split(':').next().unwrap_or_default().to_lowercase();
    let path = match path {
        "/*" | "*" => None,
        path => Some(
            path.strip_suffix("/*")
                .or(path.strip_suffix('*'))
                .unwrap_or(path)
                .to_owned(),
        ),
    };

    match host.strip_prefix('*') {
        // This is the domain itself together with everything in front of it...
        Some(domain) if !domain.starts_with('.') && !domain.is_empty() => {
            vec![(domain.to_owned(), path.clone()), (format!("*.{domain}"), path)]
        }
        _ => vec![(host, path)],
    }
}

async fn read_buckets(api: &PendingRequest, account: &str) -> Result<Option<Vec<String>>, Error> {
    let mut names = Vec::new();
    let mut cursor: Option<String> = None;

    loop {
        let mut request = api
            .get("/accounts/{account}/r2/buckets")
            .url_parameters([("account", account)])
            .query([("per_page", "1000")]);

        if let Some(cursor) = &cursor {
            request = request.query([("cursor", cursor.as_str())]);
        }

        let answer: Value = match request.await {
            Ok(response) => response.json()?,
            Err(error) if is_about(&error, BUCKETS_ARE_OFF) => return Ok(Some(Vec::new())),
            Err(error) => return if_readable(Err(error)),
        };
        let buckets: Vec<Bucket> = serde_json::from_value(answer["result"]["buckets"].clone()).unwrap_or_default();
        names.extend(buckets.into_iter().map(|bucket| bucket.name));

        let next = answer["result_info"]["cursor"].as_str().filter(|next| !next.is_empty());

        if next.is_none() || next == cursor.as_deref() {
            return Ok(Some(names));
        }

        cursor = next.map(str::to_owned);
    }
}

async fn read<T: DeserializeOwned>(request: &PendingRequest) -> Result<T, Error> {
    let answer: Answer<T> = request.clone().await?.json()?;

    Ok(answer.result)
}

/// Whether Cloudflare refused a request for a certain reason.
fn is_about(error: &Error, code: u64) -> bool {
    let answer = error.response().and_then(|response| response.json::<Value>().ok());

    answer.is_some_and(|answer| {
        let errors = answer["errors"].as_array();

        errors.is_some_and(|errors| errors.iter().any(|error| error["code"] == code))
    })
}

/// Leaves out what the token isn't allowed to read, or what can't be made sense of, instead of giving
/// up on all the rest.
fn if_readable<T>(result: Result<T, Error>) -> Result<Option<T>, Error> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(Error::Status(response)) if response.client_error() && response.status() != 429 => Ok(None),
        Err(Error::Decode(error)) => {
            tracing::warn!(%error, "Cloudflare answered in an unknown way");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
