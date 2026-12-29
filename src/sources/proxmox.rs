use std::net::{IpAddr, Ipv4Addr};

use laravel::http::client::{Client, PendingRequest};
use laravel::task;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::models::{HostType, Ownership};
use crate::sources::server::{is_inner_network, started, without_prefix};
use crate::sources::{Access, Disk, Observation, ObserveError, ObservedServer, Specs, is_public, retrying};
use crate::support::certificates::Trust;

/// How many servers are asked for their addresses at a time.
const CONCURRENCY: usize = 6;

/// Every answer is wrapped in this.
#[derive(Deserialize)]
struct Answer<T> {
    data: T,
}

/// A node of the cluster, or a virtual machine or container on one.
#[derive(Deserialize)]
struct Resource {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    node: Option<String>,
    name: Option<String>,
    vmid: Option<u64>,
    status: Option<String>,
    /// A template isn't a machine, but what new ones are copied from.
    #[serde(default)]
    template: u8,
    maxcpu: Option<f64>,
    maxmem: Option<u64>,
    mem: Option<u64>,
    maxdisk: Option<u64>,
    disk: Option<u64>,
    uptime: Option<i64>,
}

#[derive(Deserialize)]
struct AgentAnswer<T> {
    result: T,
}

#[derive(Deserialize)]
struct AgentInterface {
    name: String,
    #[serde(rename = "ip-addresses", default)]
    addresses: Vec<AgentAddress>,
}

#[derive(Deserialize)]
struct AgentAddress {
    #[serde(rename = "ip-address")]
    address: String,
    #[serde(rename = "ip-address-type")]
    kind: String,
}

#[derive(Deserialize)]
struct AgentSystem {
    #[serde(rename = "pretty-name")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ContainerInterface {
    name: String,
    inet: Option<String>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let trust = Trust::new(access.fingerprint.clone());
    let api = api(access, &trust);

    let resources: Answer<Vec<Resource>> = match retrying(api.get("/api2/json/cluster/resources")).await {
        Ok(response) => response.json()?,
        Err(error) => {
            return Err(match trust.refused() {
                Some(fingerprint) => ObserveError::Untrusted(fingerprint),
                None => error.into(),
            });
        }
    };
    let mut resources: Vec<_> = resources
        .data
        .into_iter()
        .filter(|resource| matches!(resource.kind.as_str(), "node" | "qemu" | "lxc") && resource.template == 0)
        .collect();

    // Without any permissions, Proxmox still lists its nodes, but not what they have...
    if !resources.iter().any(|resource| resource.maxmem.is_some()) {
        return Err(ObserveError::NothingVisible);
    }

    resources.sort_by_key(|resource| (resource.kind != "node", resource.vmid));
    let servers = task::map(resources, CONCURRENCY, async |resource| {
        Ok::<_, ObserveError>(observe_server(&api, resource).await)
    })
    .await?;

    Ok(Observation {
        servers,
        ..Observation::default()
    })
}

fn api(access: &Access, trust: &Trust) -> PendingRequest {
    let trust = trust.clone();

    Client::new()
        .configure_transport(move |transport| trust.configure(transport))
        .base_url(access.address.clone().unwrap_or_default())
        .header("authorization", format!("PVEAPIToken={}", access.token))
        .accept_json()
        .ensure_successful()
}

async fn observe_server(api: &PendingRequest, resource: Resource) -> ObservedServer {
    let is_node = resource.kind == "node";
    let is_running = resource
        .status
        .as_deref()
        .map(|status| matches!(status, "online" | "running"));
    let (addresses, system) = if is_running == Some(true) {
        inside(api, &resource).await
    } else {
        Default::default()
    };
    let name = match (is_node, resource.name) {
        (false, Some(name)) => name,
        (false, None) => resource.id.clone(),
        (true, _) => resource.node.clone().unwrap_or_else(|| resource.id.clone()),
    };

    ObservedServer {
        name: name.to_lowercase(),
        address: addresses.iter().find(|address| is_public(address)).cloned(),
        reference: Some(resource.id),
        host: resource.node.filter(|_| !is_node).map(|node| format!("node/{node}")),
        host_type: Some(if is_node { HostType::BareMetal } else { HostType::Vm }),
        ownership: Some(Ownership::SelfOwned),
        subscription_ref: None,
        specs: Specs {
            is_running,
            cpus: resource.maxcpu.map(|cpus| cpus.ceil() as u32),
            memory: resource.maxmem,
            memory_used: resource.mem.filter(|_| is_running == Some(true)),
            disks: resource
                .maxdisk
                .filter(|&size| size > 0)
                .map(|size| Disk {
                    mount: None,
                    size,
                    // Proxmox can't look inside the disk of a virtual machine...
                    used: resource.disk.filter(|&used| used > 0),
                })
                .into_iter()
                .collect(),
            system,
            started_at: resource
                .uptime
                .filter(|&uptime| uptime > 0 && is_running == Some(true))
                .map(started),
            addresses,
        },
    }
}

/// Finds out what only the inside of a machine knows, which takes a permission, and an agent in a
/// virtual machine.
async fn inside(api: &PendingRequest, resource: &Resource) -> (Vec<String>, Option<String>) {
    if resource.kind == "lxc" {
        let interfaces: Vec<ContainerInterface> = ask(api, resource, "interfaces").await.unwrap_or_default();
        let addresses = interfaces
            .into_iter()
            .filter(|interface| !is_inner_network(&interface.name))
            .filter_map(|interface| without_prefix(&interface.inet?).parse::<IpAddr>().ok())
            .map(|address| address.to_string())
            .collect();

        return (addresses, None);
    }

    let interfaces: Option<AgentAnswer<Vec<AgentInterface>>> = ask(api, resource, "agent/network-get-interfaces").await;
    let Some(interfaces) = interfaces else {
        return Default::default();
    };
    let addresses = interfaces
        .result
        .into_iter()
        .filter(|interface| !is_inner_network(&interface.name))
        .flat_map(|interface| interface.addresses)
        .filter(|address| address.kind == "ipv4")
        .filter_map(|address| address.address.parse::<Ipv4Addr>().ok())
        .map(|address| address.to_string())
        .collect();
    let system: Option<AgentAnswer<AgentSystem>> = ask(api, resource, "agent/get-osinfo").await;

    (addresses, system.and_then(|system| system.result.name))
}

async fn ask<T: DeserializeOwned>(api: &PendingRequest, resource: &Resource, question: &str) -> Option<T> {
    let answer: Answer<T> = api
        .get(format!("/api2/json/nodes/{{node}}/{{kind}}/{{id}}/{question}"))
        .url_parameters([
            ("node", resource.node.as_deref()?),
            ("kind", &resource.kind),
            ("id", &resource.vmid?.to_string()),
        ])
        .await
        .ok()?
        .json()
        .ok()?;

    Some(answer.data)
}
