use std::collections::{BTreeMap, HashSet};

use laravel::task;
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use super::{App, CONCURRENCY, ObservedHost, Site, address_at, discovery, image_name, store_kind};
use crate::sources::discovery::{ObservedStore, is_open_address};
use crate::sources::own_server::{OwnServer, address_of, host_of};
use crate::sources::traefik::routes_of;
use crate::sources::{Access, Observation, ObserveError};

/// The kinds of environments with containers on a server, reached directly or with an agent.
const DOCKER_KINDS: [u8; 3] = [1, 2, 4];

const IS_UP: u8 = 1;

/// Programs that belong to the server rather than to what it's for.
const HELPERS: [&str; 5] = ["agent", "portainer", "portainer-ce", "portainer-ee", "watchtower"];

/// Proxies that containers are found with by themselves.
const PROXIES: [&str; 2] = ["traefik", "caddy"];

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Environment {
    id: u64,
    name: String,
    #[serde(rename = "Type")]
    kind: u8,
    #[serde(rename = "URL", default)]
    url: String,
    #[serde(rename = "PublicURL", default)]
    public_url: String,
    #[serde(default)]
    status: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Container {
    #[serde(default)]
    names: Vec<String>,
    image: String,
    labels: Option<BTreeMap<String, String>>,
    ports: Option<Vec<Port>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Port {
    private_port: u16,
    public_port: Option<u16>,
    /// The address of the server that the port is published at.
    #[serde(rename = "IP", default)]
    ip: Value,
    #[serde(rename = "Type", default)]
    protocol: Value,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let panel = OwnServer::reading(access, |api| api.header("x-api-key", access.token.clone()));
    let environments: Vec<Environment> = panel.get("/api/endpoints", &[]).await?;
    let own_address = address_of(access).await;

    // Nothing is known about one that can't be reached, which doesn't mean that its apps are gone...
    let environments = environments
        .into_iter()
        .filter(|environment| DOCKER_KINDS.contains(&environment.kind) && environment.status == IS_UP);
    let hosts = task::map(environments, CONCURRENCY, async |environment: Environment| {
        let mut containers: Vec<Container> = panel
            .get(
                &format!("/api/endpoints/{}/docker/containers/json", environment.id),
                &[("all", "true".to_owned())],
            )
            .await?;

        // Several containers can share the work of one app...
        let mut known = HashSet::new();
        containers.retain(|container| known.insert(container.service()));

        let address = match environment.address() {
            Some(host) => address_at(&host).await,
            None => None,
        };
        let address = address.or_else(|| own_address.clone().filter(|_| environment.is_own()));

        Ok::<_, ObserveError>(environment.host(&containers, access, address))
    })
    .await?;

    Ok(Observation {
        hosts,
        ..Observation::default()
    })
}

impl Environment {
    /// Portainer reaches the server that it runs on without an address.
    fn is_own(&self) -> bool {
        self.url.is_empty() || self.url.starts_with("unix:") || self.url.starts_with("npipe:")
    }

    fn address(&self) -> Option<String> {
        [&self.public_url, &self.url].into_iter().find_map(|url| host_in(url))
    }

    fn host(self, containers: &[Container], access: &Access, address: Option<String>) -> ObservedHost {
        let proxy = containers.iter().find_map(|container| {
            let image = image_name(&container.image);

            PROXIES.into_iter().find(|proxy| image.starts_with(proxy))
        });
        let stores = containers
            .iter()
            .filter_map(|container| {
                let mut store = ObservedStore {
                    kind: store_kind(&container.image)?.to_owned(),
                    name: None,
                    container: Some(container.name()?),
                    resources: Vec::new(),
                    open_port: None,
                };
                store.open_port = store.usual_port().and_then(|port| container.open_port(port));

                Some(store)
            })
            .collect();
        let apps: Vec<App> = containers.iter().filter_map(Container::app).collect();

        ObservedHost {
            reference: self.id.to_string(),
            name: match host_of(access) {
                Some(host) if self.is_own() && matches!(self.name.as_str(), "local" | "primary") => host,
                _ => self.name,
            },
            address,
            found: discovery(proxy, &apps, stores),
            ..ObservedHost::default()
        }
    }
}

impl Container {
    fn label(&self, name: &str) -> Option<&str> {
        self.labels.as_ref()?.get(name).map(String::as_str)
    }

    /// The name of the container. Docker Swarm gives them another one every time, unlike the service that
    /// they are for.
    fn name(&self) -> Option<String> {
        let service = self.label("com.docker.swarm.service.name");

        service
            .or_else(|| Some(self.names.first()?.trim_start_matches('/')))
            .map(str::to_owned)
    }

    /// The port of the server that anyone gets in at to a port inside the container.
    fn open_port(&self, inside: u16) -> Option<u16> {
        let mut ports = self.ports.iter().flatten();

        ports.find_map(|port| {
            let is_open = port.ip.as_str().is_some_and(is_open_address) && port.protocol.as_str() != Some("udp");

            port.public_port.filter(|_| is_open && port.private_port == inside)
        })
    }

    /// What several containers have in common when they do the same work.
    fn service(&self) -> Option<String> {
        let project = self.label("com.docker.compose.project");
        let service = self.label("com.docker.compose.service");

        match (project, service) {
            (Some(project), Some(service)) => Some(format!("{project}/{service}")),
            _ => self.name(),
        }
    }

    /// Finds nothing for containers that nobody can visit, such as the ones that other containers use.
    fn app(&self) -> Option<App> {
        let image = image_name(&self.image);
        let is_other = HELPERS.contains(&image.as_str()) || PROXIES.iter().any(|proxy| image.starts_with(proxy));

        if is_other || store_kind(&self.image).is_some() {
            return None;
        }

        let labels = self.labels.iter().flatten();
        let sites: Vec<Site> = routes_of(labels.map(|(name, value)| (name.as_str(), value.as_str())))
            .into_iter()
            .map(|route| Site {
                host: route.host,
                path: route.path,
                is_secure: route.is_secure,
                port: route.port,
            })
            .collect();
        let ports = || self.ports.iter().flatten();
        let published = ports().find_map(|port| port.public_port);

        if sites.is_empty() && published.is_none() {
            return None;
        }

        let name = self.name()?;

        Some(App {
            reference: name.clone(),
            name,
            // Behind a proxy it's the port of the container that counts, and otherwise the one of the server...
            port: if sites.is_empty() {
                published
            } else {
                ports().map(|port| port.private_port).min()
            },
            sites,
            framework: None,
        })
    }
}

fn host_in(url: &str) -> Option<String> {
    let url = if url.contains("://") {
        url.to_owned()
    } else {
        format!("tcp://{url}")
    };

    Some(Url::parse(&url).ok()?.host_str()?.to_owned()).filter(|host| !host.is_empty())
}
