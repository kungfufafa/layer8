use laravel::http::client;
use laravel::task;
use serde::Deserialize;

use super::{CONCURRENCY, Machine, gigabytes, megabytes, observation};
use crate::models::HostType;
use crate::sources::{Access, Observation, ObserveError, retrying};

const URL: &str = "https://api.idcloudhost.com/v1";

#[derive(Deserialize)]
struct Location {
    slug: String,
}

#[derive(Deserialize)]
struct VirtualMachine {
    uuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    hostname: String,
    status: String,
    vcpu: Option<u32>,
    /// In megabytes.
    memory: Option<u64>,
    #[serde(default)]
    storage: Vec<Storage>,
    os_name: Option<String>,
    os_version: Option<String>,
    private_ipv4: Option<String>,
}

#[derive(Deserialize)]
struct Storage {
    /// In gigabytes.
    size: u64,
}

/// A public address, which exists apart from the machine that it leads to.
#[derive(Deserialize)]
struct FloatingAddress {
    address: String,
    assigned_to: Option<String>,
    #[serde(default)]
    is_deleted: bool,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = retrying(
        client::base_url(URL)
            .header("apikey", access.token.clone())
            .accept_json(),
    );
    let locations: Vec<Location> = api.get("/config/locations").await?.json()?;

    // Every location has a list of its own...
    let machines = task::map(locations, CONCURRENCY, async |location: Location| {
        let place = [("location", location.slug.as_str())];
        let machines: Vec<VirtualMachine> = api
            .get("/{location}/user-resource/vm/list")
            .url_parameters(place)
            .await?
            .json()?;
        let addresses: Vec<FloatingAddress> = api
            .get("/{location}/network/ip_addresses")
            .url_parameters(place)
            .await?
            .json()?;

        Ok::<_, ObserveError>(
            machines
                .into_iter()
                .map(|machine| machine.machine(&addresses))
                .collect::<Vec<_>>(),
        )
    })
    .await?;

    Ok(observation(
        &machines.into_iter().flatten().collect::<Vec<_>>(),
        Vec::new(),
    ))
}

impl VirtualMachine {
    fn machine(self, addresses: &[FloatingAddress]) -> Machine {
        let public = addresses
            .iter()
            .filter(|address| !address.is_deleted && address.assigned_to.as_ref() == Some(&self.uuid))
            .map(|address| address.address.clone());
        let system: Vec<String> = [self.os_name, self.os_version].into_iter().flatten().collect();

        Machine {
            host_type: HostType::CloudInstance,
            is_running: self.status == "running",
            cpus: self.vcpu,
            memory: self.memory.map(megabytes),
            disk: Some(gigabytes(self.storage.iter().map(|storage| storage.size).sum())),
            system: Some(system.join(" ")),
            addresses: public
                .chain(self.private_ipv4.filter(|address| !address.is_empty()))
                .collect(),
            plan: None,
            name: [self.name, self.hostname]
                .into_iter()
                .find(|name| !name.trim().is_empty())
                .unwrap_or_else(|| self.uuid.clone()),
            id: self.uuid,
        }
    }
}
