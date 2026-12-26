use std::collections::BTreeMap;
use std::net::IpAddr;

use laravel::http::client::Error;
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{App, ObservedHost, ObservedNode, Site, discovery, store_kind};
use crate::sources::discovery::ObservedStore;
use crate::sources::own_server::OwnServer;
use crate::sources::{Access, Observation, ObserveError, is_public};

/// Namespaces with programs that keep a cluster itself going.
const SYSTEM_NAMESPACES: [&str; 6] = [
    "cert-manager",
    "cnpg",
    "ingress-nginx",
    "local-path-storage",
    "tigera-operator",
    "traefik",
];

#[derive(Deserialize)]
struct List<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
}

#[derive(Deserialize)]
struct Metadata {
    name: String,
    #[serde(default)]
    namespace: String,
}

#[derive(Deserialize)]
struct Node {
    metadata: Metadata,
    status: NodeStatus,
}

#[derive(Deserialize)]
struct NodeStatus {
    #[serde(default)]
    addresses: Vec<NodeAddress>,
}

#[derive(Deserialize)]
struct NodeAddress {
    #[serde(rename = "type")]
    kind: String,
    address: String,
}

#[derive(Deserialize)]
struct Service {
    metadata: Metadata,
    spec: ServiceSpec,
}

#[derive(Deserialize)]
struct ServiceSpec {
    selector: Option<BTreeMap<String, String>>,
    #[serde(default)]
    ports: Vec<ServicePort>,
}

#[derive(Deserialize)]
struct ServicePort {
    name: Option<String>,
    port: u16,
}

/// Something that keeps a number of containers running.
#[derive(Deserialize)]
struct Workload {
    metadata: Metadata,
    spec: WorkloadSpec,
}

#[derive(Deserialize)]
struct WorkloadSpec {
    template: Template,
}

#[derive(Deserialize)]
struct Template {
    metadata: TemplateMetadata,
    spec: TemplateSpec,
}

#[derive(Deserialize)]
struct TemplateMetadata {
    #[serde(default)]
    labels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct TemplateSpec {
    #[serde(default)]
    containers: Vec<Container>,
}

#[derive(Deserialize)]
struct Container {
    #[serde(default)]
    image: String,
}

/// Tells which service gets the requests for a host.
#[derive(Deserialize)]
struct Ingress {
    metadata: Metadata,
    spec: IngressSpec,
    #[serde(default)]
    status: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IngressSpec {
    ingress_class_name: Option<String>,
    #[serde(default)]
    tls: Vec<IngressTls>,
    #[serde(default)]
    rules: Vec<IngressRule>,
}

#[derive(Deserialize)]
struct IngressTls {
    #[serde(default)]
    hosts: Vec<String>,
}

#[derive(Deserialize)]
struct IngressRule {
    host: Option<String>,
    http: Option<IngressPaths>,
}

#[derive(Deserialize)]
struct IngressPaths {
    #[serde(default)]
    paths: Vec<IngressPath>,
}

#[derive(Deserialize)]
struct IngressPath {
    path: Option<String>,
    backend: IngressBackend,
}

#[derive(Deserialize)]
struct IngressBackend {
    service: Option<Backend>,
}

#[derive(Deserialize)]
struct Backend {
    name: String,
    port: Option<BackendPort>,
}

#[derive(Deserialize)]
struct BackendPort {
    name: Option<String>,
    number: Option<u16>,
}

/// Where requests come in, in the newer way that takes the place of an ingress.
#[derive(Deserialize)]
struct Gateway {
    metadata: Metadata,
    spec: GatewaySpec,
    #[serde(default)]
    status: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GatewaySpec {
    gateway_class_name: String,
    #[serde(default)]
    listeners: Vec<GatewayListener>,
}

#[derive(Deserialize)]
struct GatewayListener {
    protocol: String,
}

#[derive(Deserialize)]
struct Route {
    metadata: Metadata,
    spec: RouteSpec,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RouteSpec {
    #[serde(default)]
    parent_refs: Vec<Reference>,
    #[serde(default)]
    hostnames: Vec<String>,
    #[serde(default)]
    rules: Vec<RouteRule>,
}

#[derive(Deserialize)]
struct Reference {
    name: String,
    namespace: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RouteRule {
    #[serde(default)]
    matches: Vec<Value>,
    #[serde(default)]
    backend_refs: Vec<RouteBackend>,
}

#[derive(Deserialize)]
struct RouteBackend {
    name: String,
    namespace: Option<String>,
    port: Option<u16>,
}

/// The sites of every service, by its namespace and name.
type Sites = BTreeMap<(String, String), Vec<Site>>;

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let cluster = OwnServer::reading(access, |api| api.token(&access.token));

    // Nothing else is asked before the cluster turned out to be trusted...
    let nodes: List<Node> = cluster.get("/api/v1/nodes", &[]).await?;
    let (services, deployments, sets, ingresses, gateways, routes) = task::try_join!(
        cluster.get::<List<Service>>("/api/v1/services", &[]),
        cluster.get::<List<Workload>>("/apis/apps/v1/deployments", &[]),
        cluster.get::<List<Workload>>("/apis/apps/v1/statefulsets", &[]),
        cluster.get::<List<Ingress>>("/apis/networking.k8s.io/v1/ingresses", &[]),
        if_installed::<Gateway>(&cluster, "/apis/gateway.networking.k8s.io/v1/gateways"),
        if_installed::<Route>(&cluster, "/apis/gateway.networking.k8s.io/v1/httproutes"),
    )?;
    let workloads: Vec<Workload> = deployments.items.into_iter().chain(sets.items).collect();

    let mut sites = Sites::new();
    for ingress in &ingresses.items {
        ingress.add_to(&mut sites, &services.items);
    }
    for route in &routes.items {
        route.add_to(&mut sites, &gateways.items);
    }

    let apps: Vec<App> = services
        .items
        .iter()
        .filter_map(|service| {
            let sites = sites.remove(&service.metadata.key()).unwrap_or_default();

            service.app(sites, &workloads)
        })
        .collect();
    let stores = workloads
        .iter()
        .filter(|workload| !workload.metadata.is_system())
        .filter_map(Workload::store)
        .collect();
    let proxy = ingresses
        .items
        .iter()
        .find_map(|ingress| ingress.spec.ingress_class_name.as_deref())
        .or_else(|| {
            let mut gateways = gateways.items.iter();

            gateways.next().map(|gateway| gateway.spec.gateway_class_name.as_str())
        });

    let host = ObservedHost {
        reference: "cluster".to_owned(),
        name: "kubernetes".to_owned(),
        address: None,
        entrances: entrances(&ingresses.items, &gateways.items, &nodes.items),
        nodes: Some(nodes.items.iter().map(Node::observed).collect()),
        found: discovery(Some(proxy.unwrap_or("ingress")), &apps, stores),
    };

    Ok(Observation {
        hosts: vec![host],
        ..Observation::default()
    })
}

/// Asks for something that a cluster can do without.
async fn if_installed<T: DeserializeOwned>(cluster: &OwnServer, path: &str) -> Result<List<T>, ObserveError> {
    match cluster.get(path, &[]).await {
        Err(ObserveError::Request(Error::Status(response))) if matches!(response.status().as_u16(), 403 | 404) => {
            Ok(List { items: Vec::new() })
        }
        answer => answer,
    }
}

/// The addresses that requests come in at, which are the ones of the servers when nothing else is set up.
fn entrances(ingresses: &[Ingress], gateways: &[Gateway], nodes: &[Node]) -> Vec<String> {
    let addresses = |status: &Value, path: &str, name: &str| -> Vec<String> {
        let found = status.pointer(path).and_then(Value::as_array).into_iter().flatten();

        found
            .filter_map(|address| address[name].as_str())
            .filter(|address| address.parse::<IpAddr>().is_ok())
            .map(str::to_owned)
            .collect()
    };
    let mut found: Vec<String> = ingresses
        .iter()
        .flat_map(|ingress| addresses(&ingress.status, "/loadBalancer/ingress", "ip"))
        .chain(
            gateways
                .iter()
                .flat_map(|gateway| addresses(&gateway.status, "/addresses", "value")),
        )
        .collect();

    if found.is_empty() {
        found = nodes.iter().flat_map(|node| node.observed().addresses).collect();
    }
    if found.iter().any(|address| is_public(address)) {
        found.retain(|address| is_public(address));
    }
    found.sort();
    found.dedup();

    found
}

/// Whether a name such as `*.example.com` stands for a host.
fn covers(name: &str, host: &str) -> bool {
    let above = host.split_once('.').map(|(_, above)| above);

    name.eq_ignore_ascii_case(host)
        || name
            .strip_prefix("*.")
            .is_some_and(|parent| above.is_some_and(|above| above.eq_ignore_ascii_case(parent)))
}

impl Metadata {
    fn key(&self) -> (String, String) {
        (self.namespace.clone(), self.name.clone())
    }

    fn is_system(&self) -> bool {
        self.namespace.starts_with("kube-")
            || self.namespace.ends_with("-system")
            || SYSTEM_NAMESPACES.contains(&self.namespace.as_str())
    }

    /// The name with the namespace in front of it, because another namespace can have the same one.
    fn full_name(&self) -> String {
        if self.namespace == "default" {
            self.name.clone()
        } else {
            format!("{}/{}", self.namespace, self.name)
        }
    }
}

impl Node {
    fn observed(&self) -> ObservedNode {
        let addresses = self.status.addresses.iter();

        ObservedNode {
            name: self.metadata.name.clone(),
            addresses: addresses
                .filter(|address| matches!(address.kind.as_str(), "InternalIP" | "ExternalIP"))
                .map(|address| address.address.clone())
                .collect(),
        }
    }
}

impl Service {
    /// Finds nothing for services that belong to the cluster itself or lead to a database, unless someone
    /// can visit them.
    fn app(&self, sites: Vec<Site>, workloads: &[Workload]) -> Option<App> {
        let behind = workloads
            .iter()
            .find(|workload| workload.metadata.namespace == self.metadata.namespace && self.selects(workload));
        let is_app = !self.metadata.is_system() && behind.is_some_and(|workload| workload.store().is_none());

        (is_app || !sites.is_empty()).then(|| App {
            name: self.metadata.full_name(),
            reference: self.metadata.name.clone(),
            port: self.spec.ports.first().map(|port| port.port),
            sites,
            framework: None,
        })
    }

    fn selects(&self, workload: &Workload) -> bool {
        let labels = &workload.spec.template.metadata.labels;

        self.spec.selector.as_ref().is_some_and(|selector| {
            !selector.is_empty() && selector.iter().all(|(name, value)| labels.get(name) == Some(value))
        })
    }
}

impl Workload {
    fn store(&self) -> Option<ObservedStore> {
        let mut containers = self.spec.template.spec.containers.iter();

        Some(ObservedStore {
            kind: containers
                .find_map(|container| store_kind(&container.image))?
                .to_owned(),
            name: None,
            container: Some(self.metadata.full_name()),
            resources: Vec::new(),
            open_port: None,
        })
    }
}

impl Ingress {
    fn add_to(&self, sites: &mut Sites, services: &[Service]) {
        for rule in &self.spec.rules {
            let Some(host) = rule.host.as_deref().map(str::to_lowercase) else {
                continue;
            };
            let paths = rule.http.iter().flat_map(|http| &http.paths);

            for path in paths {
                let Some(backend) = &path.backend.service else {
                    continue;
                };
                let key = (self.metadata.namespace.clone(), backend.name.clone());
                let service = services.iter().find(|service| service.metadata.key() == key);
                let site = Site {
                    host: host.clone(),
                    path: path.path.clone().filter(|path| !matches!(path.as_str(), "" | "/")),
                    is_secure: self.has_certificate(&host),
                    port: backend.port(service),
                };

                sites.entry(key).or_default().push(site);
            }
        }
    }

    fn has_certificate(&self, host: &str) -> bool {
        self.spec.tls.iter().any(|tls| {
            // Without any hosts, it's the certificate for all of them...
            tls.hosts.is_empty() || tls.hosts.iter().any(|name| covers(name, host))
        })
    }
}

impl Backend {
    fn port(&self, service: Option<&Service>) -> Option<u16> {
        let port = self.port.as_ref()?;

        port.number.or_else(|| {
            let mut ports = service?.spec.ports.iter();

            Some(ports.find(|known| known.name == port.name)?.port)
        })
    }
}

impl Route {
    fn add_to(&self, sites: &mut Sites, gateways: &[Gateway]) {
        let is_secure = self.spec.parent_refs.iter().any(|parent| {
            let namespace = parent.namespace.as_ref().unwrap_or(&self.metadata.namespace);

            gateways.iter().any(|gateway| {
                gateway.metadata.name == parent.name
                    && gateway.metadata.namespace == *namespace
                    && gateway
                        .spec
                        .listeners
                        .iter()
                        .any(|listener| listener.protocol == "HTTPS")
            })
        });

        for rule in &self.spec.rules {
            let Some(backend) = rule.backend_refs.first() else {
                continue;
            };
            let namespace = backend.namespace.as_ref().unwrap_or(&self.metadata.namespace);
            let paths: Vec<Option<String>> = if rule.matches.is_empty() {
                vec![None]
            } else {
                let paths = rule.matches.iter();

                paths
                    .map(|found| found.pointer("/path/value").and_then(Value::as_str))
                    .map(|path| path.filter(|path| *path != "/").map(str::to_owned))
                    .collect()
            };

            for host in &self.spec.hostnames {
                let all = sites.entry((namespace.clone(), backend.name.clone())).or_default();

                all.extend(paths.iter().map(|path| Site {
                    host: host.to_lowercase(),
                    path: path.clone(),
                    is_secure,
                    port: backend.port,
                }));
            }
        }
    }
}
