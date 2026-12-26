use std::collections::BTreeMap;

use laravel::task;
use serde::Deserialize;
use serde_json::Value;

use super::{App, CONCURRENCY, ObservedHost, Site, address_at, discovery, port_in};
use crate::sources::discovery::{ObservedResource, ObservedStore};
use crate::sources::own_server::{OwnServer, address_of, host_of};
use crate::sources::{Access, Observation, ObserveError};

/// The proxy that Dokploy puts on every server.
const PROXY: &str = "traefik";

/// Where the makers of Dokploy run it for others, which isn't a server of anyone who uses it.
const CLOUD: &str = "app.dokploy.com";

/// What Dokploy calls its kinds of databases, and what they are called here.
const DATABASES: [(&str, &str); 6] = [
    ("postgres", "postgresql"),
    ("mysql", "mysql"),
    ("mariadb", "mariadb"),
    ("mongo", "mongodb"),
    ("redis", "redis"),
    ("libsql", "sqlite"),
];

#[derive(Deserialize)]
struct Project {
    #[serde(default)]
    environments: Vec<Environment>,
}

/// Lists of apps and databases, of which each kind has a name of its own for the ID.
#[derive(Deserialize)]
struct Environment {
    #[serde(flatten)]
    parts: BTreeMap<String, Value>,
}

/// An app that is one container, or several of them. Answers can hold passwords too, of which nothing is
/// read that isn't named here.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Application {
    name: String,
    app_name: Option<String>,
    server_id: Option<String>,
    #[serde(default)]
    domains: Vec<Domain>,
    build_type: Option<String>,
}

#[derive(Deserialize)]
struct Domain {
    host: String,
    #[serde(default)]
    https: bool,
    port: Option<u16>,
    path: Option<String>,
    #[serde(default = "yes")]
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Database {
    name: String,
    app_name: Option<String>,
    server_id: Option<String>,
    database_name: Option<String>,
    /// The port of the server that anyone gets in at, when there is one.
    #[serde(default)]
    external_port: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Server {
    server_id: String,
    name: String,
    ip_address: String,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let panel = OwnServer::reading(access, |api| api.header("x-api-key", access.token.clone()));

    // Nothing else is asked before the panel turned out to be trusted...
    let projects: Vec<Project> = panel.get("/api/project.all", &[]).await?;
    let (servers, address): (Vec<Server>, Value) =
        task::try_join!(panel.get("/api/server.all", &[]), panel.get("/api/settings.getIp", &[]),)?;
    let ids = |list: &str, id: &str| -> Vec<String> {
        projects
            .iter()
            .flat_map(|project| &project.environments)
            .filter_map(|environment| environment.parts.get(list)?.as_array())
            .flatten()
            .filter_map(|part| part[id].as_str().map(str::to_owned))
            .collect()
    };

    let kinds = [
        ("application", ids("applications", "applicationId")),
        ("compose", ids("compose", "composeId")),
    ];
    let wanted: Vec<(&'static str, String)> = kinds
        .into_iter()
        .flat_map(|(kind, ids)| ids.into_iter().map(move |id| (kind, id)))
        .collect();
    let applications = task::map(wanted, CONCURRENCY, async |(kind, id): (&'static str, String)| {
        let parameter = format!("{kind}Id");
        let application: Application = panel
            .get(&format!("/api/{kind}.one"), &[(parameter.as_str(), id)])
            .await?;

        Ok::<_, ObserveError>(application)
    })
    .await?;

    let wanted: Vec<(&'static str, &'static str, String)> = DATABASES
        .into_iter()
        .flat_map(|(name, kind)| {
            ids(name, &format!("{name}Id"))
                .into_iter()
                .map(move |id| (name, kind, id))
        })
        .collect();
    let databases = task::map(
        wanted,
        CONCURRENCY,
        async |(name, kind, id): (&'static str, &'static str, String)| {
            let parameter = format!("{name}Id");
            let database: Database = panel
                .get(&format!("/api/{name}.one"), &[(parameter.as_str(), id)])
                .await?;

            Ok::<_, ObserveError>((kind, database))
        },
    )
    .await?;

    let on_server = |server: Option<&str>| {
        let apps: Vec<App> = applications
            .iter()
            .filter(|application| application.server_id.as_deref() == server)
            .map(Application::app)
            .collect();
        let stores = databases
            .iter()
            .filter(|(_, database)| database.server_id.as_deref() == server)
            .map(|(kind, database)| database.store(kind))
            .collect();

        discovery(Some(PROXY), &apps, stores)
    };
    let reported = address
        .as_str()
        .filter(|address| !address.is_empty())
        .map(str::to_owned);
    let address = match reported {
        Some(address) => Some(address),
        None => address_of(access).await,
    };
    let name = host_of(access).unwrap_or_else(|| "dokploy".to_owned());
    // Dokploy doesn't list the server that it runs on itself...
    let own = (name != CLOUD).then(|| ObservedHost {
        reference: "dokploy".to_owned(),
        name,
        address,
        found: on_server(None),
        ..ObservedHost::default()
    });
    let servers = task::map(servers, CONCURRENCY, async |server: Server| {
        Ok::<_, ObserveError>((address_at(&server.ip_address).await, server))
    })
    .await?;
    let others = servers.into_iter().map(|(address, server)| ObservedHost {
        found: on_server(Some(&server.server_id)),
        reference: server.server_id,
        name: server.name,
        address,
        ..ObservedHost::default()
    });

    Ok(Observation {
        hosts: own.into_iter().chain(others).collect(),
        ..Observation::default()
    })
}

impl Application {
    fn app(&self) -> App {
        App {
            name: self.name.clone(),
            reference: self.app_name.clone().unwrap_or_default(),
            sites: self
                .domains
                .iter()
                .filter(|domain| domain.enabled)
                .map(|domain| Site {
                    host: domain.host.trim().to_lowercase(),
                    path: domain.path.clone().filter(|path| !matches!(path.as_str(), "" | "/")),
                    is_secure: domain.https,
                    port: domain.port,
                })
                .collect(),
            framework: (self.build_type.as_deref() == Some("static")).then(|| "static".to_owned()),
            port: None,
        }
    }
}

impl Database {
    fn store(&self, kind: &str) -> ObservedStore {
        ObservedStore {
            kind: kind.to_owned(),
            name: Some(self.name.clone()),
            container: Some(self.app_name.clone().unwrap_or_else(|| self.name.clone())),
            resources: self
                .database_name
                .iter()
                .filter(|name| !name.is_empty())
                .map(|name| ObservedResource {
                    name: name.clone(),
                    kind: "database".to_owned(),
                })
                .collect(),
            open_port: port_in(&self.external_port),
        }
    }
}

fn yes() -> bool {
    true
}
