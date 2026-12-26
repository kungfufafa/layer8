use std::collections::BTreeMap;

use laravel::task;
use serde::Deserialize;
use serde_json::Value;

use super::{App, CONCURRENCY, ObservedHost, Site, address_at, discovery, port_in, store_kind};
use crate::sources::discovery::{ObservedResource, ObservedStore};
use crate::sources::own_server::{OwnServer, address_of, host_of};
use crate::sources::{Access, Observation, ObserveError, is_public};

/// The address of the server that Coolify itself runs on, as seen from inside its container.
const OWN_ADDRESS: &str = "host.docker.internal";

/// Answers can hold passwords and whole configurations, of which nothing is read that isn't named here.
#[derive(Deserialize)]
struct Server {
    uuid: String,
    name: String,
    ip: String,
}

#[derive(Deserialize)]
struct ServerDetails {
    #[serde(default)]
    proxy: Value,
    settings: Option<Settings>,
    #[serde(default)]
    resources: Vec<Resource>,
}

#[derive(Deserialize)]
struct Settings {
    public_ipv4: Option<String>,
}

/// An app, service, or database on a server.
#[derive(Deserialize)]
struct Resource {
    uuid: String,
}

#[derive(Deserialize)]
struct Application {
    uuid: String,
    name: String,
    fqdn: Option<String>,
    build_pack: Option<String>,
    ports_exposes: Option<String>,
    /// The domains of an app that consists of several containers, as text in JSON.
    docker_compose_domains: Option<String>,
}

#[derive(Deserialize)]
struct Service {
    uuid: String,
    name: String,
}

#[derive(Deserialize)]
struct ServiceDetails {
    #[serde(default)]
    applications: Vec<ServicePart>,
    #[serde(default)]
    databases: Vec<ServiceDatabase>,
}

#[derive(Deserialize)]
struct ServicePart {
    fqdn: Option<String>,
}

#[derive(Deserialize)]
struct ServiceDatabase {
    name: String,
    image: Option<String>,
    #[serde(flatten)]
    access: PublicAccess,
}

/// Whether Coolify lets anyone in to a database at a port of its server.
#[derive(Deserialize)]
struct PublicAccess {
    #[serde(default)]
    is_public: Value,
    #[serde(default)]
    public_port: Value,
}

#[derive(Deserialize)]
struct Database {
    uuid: String,
    name: String,
    #[serde(default)]
    database_type: String,
    postgres_db: Option<String>,
    mysql_database: Option<String>,
    mariadb_database: Option<String>,
    mongo_initdb_database: Option<String>,
    clickhouse_db: Option<String>,
    #[serde(flatten)]
    access: PublicAccess,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let panel = OwnServer::reading(access, |api| api.token(&access.token));

    // Nothing else is asked before the panel turned out to be trusted...
    let servers: Vec<Server> = panel.get("/api/v1/servers", &[]).await?;
    let (applications, services, databases): (Vec<Application>, Vec<Service>, Vec<Database>) = task::try_join!(
        panel.get("/api/v1/applications", &[]),
        panel.get("/api/v1/services", &[]),
        panel.get("/api/v1/databases", &[]),
    )?;
    let services = task::map(services, CONCURRENCY, async |service: Service| {
        let details: ServiceDetails = panel.get_one("/api/v1/services/{id}", &service.uuid).await?;

        Ok::<_, ObserveError>((service, details))
    })
    .await?;
    let details = task::map(servers, CONCURRENCY, async |server: Server| {
        let details: ServerDetails = panel
            .get(
                &format!("/api/v1/servers/{}", server.uuid),
                &[("resources", "true".to_owned())],
            )
            .await?;
        let address = if server.ip == OWN_ADDRESS {
            None
        } else {
            address_at(&server.ip).await
        };

        Ok::<_, ObserveError>((server, details, address))
    })
    .await?;
    let own_address = address_of(access).await;

    let hosts = details
        .into_iter()
        .map(|(server, details, address)| {
            let is_here = |uuid: &str| details.resources.iter().any(|resource| resource.uuid == uuid);
            let apps: Vec<App> = applications
                .iter()
                .filter(|application| is_here(&application.uuid))
                .map(Application::app)
                .chain(
                    services
                        .iter()
                        .filter(|(service, _)| is_here(&service.uuid))
                        .map(|(service, details)| App {
                            name: service.name.clone(),
                            reference: service.uuid.clone(),
                            sites: details
                                .applications
                                .iter()
                                .flat_map(|part| Site::all(part.fqdn.as_deref().unwrap_or_default()))
                                .collect(),
                            framework: None,
                            port: None,
                        }),
                )
                .collect();
            let stores =
                databases
                    .iter()
                    .filter(|database| is_here(&database.uuid))
                    .filter_map(Database::store)
                    .chain(services.iter().filter(|(service, _)| is_here(&service.uuid)).flat_map(
                        |(service, details)| details.databases.iter().filter_map(|database| database.store(service)),
                    ))
                    .collect();
            let proxy = details.proxy["type"].as_str().map(str::to_lowercase);
            let is_own = server.ip == OWN_ADDRESS;
            let public = details
                .settings
                .and_then(|settings| settings.public_ipv4)
                .filter(|address| is_public(address));

            ObservedHost {
                found: discovery(proxy.as_deref().filter(|proxy| *proxy != "none"), &apps, stores),
                reference: server.uuid,
                // The server that Coolify is on always starts out with this name...
                name: match host_of(access) {
                    Some(host) if is_own && server.name == "localhost" => host,
                    _ => server.name,
                },
                address: if is_own {
                    public.clone().or_else(|| own_address.clone())
                } else {
                    // Coolify can reach a server through a private network, which visitors can't...
                    address.or(public.clone())
                },
                entrances: public.into_iter().collect(),
                nodes: None,
            }
        })
        .collect();

    Ok(Observation {
        hosts,
        ..Observation::default()
    })
}

impl Application {
    fn app(&self) -> App {
        let parts: BTreeMap<String, Value> = self
            .docker_compose_domains
            .as_deref()
            .and_then(|domains| serde_json::from_str(domains).ok())
            .unwrap_or_default();
        let of_parts = parts.values().filter_map(|part| part["domain"].as_str());
        let sites = [self.fqdn.as_deref().unwrap_or_default()]
            .into_iter()
            .chain(of_parts)
            .flat_map(Site::all)
            .collect();

        App {
            name: self.name.clone(),
            reference: self.uuid.clone(),
            sites,
            framework: (self.build_pack.as_deref() == Some("static")).then(|| "static".to_owned()),
            port: self
                .ports_exposes
                .as_deref()
                .and_then(|ports| ports.split(',').next()?.trim().parse().ok()),
        }
    }
}

impl ServiceDatabase {
    fn store(&self, service: &Service) -> Option<ObservedStore> {
        Some(ObservedStore {
            kind: store_kind(self.image.as_deref()?)?.to_owned(),
            name: Some(format!("{}/{}", service.name, self.name)),
            container: Some(format!("{}-{}", self.name, service.uuid)),
            resources: Vec::new(),
            open_port: self.access.open_port(),
        })
    }
}

impl Database {
    fn store(&self) -> Option<ObservedStore> {
        let kind = match self.database_type.trim_start_matches("standalone-") {
            "postgresql" => "postgresql",
            "mysql" => "mysql",
            "mariadb" => "mariadb",
            "mongodb" => "mongodb",
            "redis" | "keydb" | "dragonfly" => "redis",
            "clickhouse" => "clickhouse",
            _ => return None,
        };
        let names = [
            &self.postgres_db,
            &self.mysql_database,
            &self.mariadb_database,
            &self.mongo_initdb_database,
            &self.clickhouse_db,
        ];

        Some(ObservedStore {
            kind: kind.to_owned(),
            name: Some(self.name.clone()),
            // Coolify calls the container the same...
            container: Some(self.uuid.clone()),
            resources: names
                .into_iter()
                .flatten()
                .filter(|name| !name.is_empty())
                .map(|name| ObservedResource {
                    name: name.clone(),
                    kind: "database".to_owned(),
                })
                .collect(),
            open_port: self.access.open_port(),
        })
    }
}

impl PublicAccess {
    fn open_port(&self) -> Option<u16> {
        let is_public = self.is_public == true || self.is_public == 1;

        port_in(&self.public_port).filter(|_| is_public)
    }
}
