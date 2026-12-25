use laravel::http::client;
use laravel::task;
use serde::Deserialize;

use super::{CONCURRENCY, Machine, Reserved, gigabytes, if_readable, megabytes, observation, scheme, target};
use crate::models::HostType;
use crate::sources::{Access, BalancedPort, Observation, ObserveError, ObservedBalancer, retrying};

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

#[derive(Deserialize)]
struct LoadBalancer {
    uuid: String,
    display_name: Option<String>,
    private_address: Option<String>,
    #[serde(default)]
    is_deleted: bool,
    #[serde(default)]
    forwarding_rules: Vec<ForwardingRule>,
    #[serde(default)]
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct ForwardingRule {
    protocol: Option<String>,
    source_port: u16,
    target_port: u16,
}

#[derive(Deserialize)]
struct Target {
    target_uuid: Option<String>,
    target_ip_address: Option<String>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let api = retrying(
        client::base_url(URL)
            .header("apikey", access.token.clone())
            .accept_json(),
    );
    let locations: Vec<Location> = api.get("/config/locations").await?.json()?;

    // Every location has a list of its own...
    let places = task::map(locations, CONCURRENCY, async |location: Location| {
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
        let balancers = if_readable(async {
            let request = api.get("/{location}/network/load_balancers").url_parameters(place);

            Ok(request.await?.json::<Vec<LoadBalancer>>()?)
        });
        let balancers = balancers.await?;
        let machines: Vec<Machine> = machines
            .into_iter()
            .map(|machine| machine.machine(&addresses))
            .collect();

        Ok::<_, ObserveError>((machines, addresses, balancers))
    })
    .await?;

    let mut machines = Vec::new();
    let mut addresses = Vec::new();
    let mut balancers = Some(Vec::new());
    for (found, kept, offered) in places {
        machines.extend(found);
        addresses.extend(kept.into_iter().filter(|address| !address.is_deleted));
        // What one place couldn't tell isn't known for all of them...
        balancers = balancers.zip(offered).map(|(mut all, offered)| {
            all.extend(offered.into_iter().filter(|balancer| !balancer.is_deleted));
            all
        });
    }
    let balancers = balancers.map(|balancers| {
        let balancers = balancers.into_iter();

        balancers
            .map(|balancer| balancer.observed(&addresses, &machines))
            .collect()
    });
    let reserved = addresses.into_iter().map(|address| Reserved {
        address: address.address,
        server: address.assigned_to,
    });

    Ok(observation(machines, Vec::new(), reserved.collect(), balancers))
}

impl LoadBalancer {
    /// Its public address is one that is kept apart from it and assigned to it.
    fn observed(self, addresses: &[FloatingAddress], machines: &[Machine]) -> ObservedBalancer {
        let public = addresses
            .iter()
            .filter(|address| address.assigned_to.as_ref() == Some(&self.uuid))
            .map(|address| address.address.clone());
        let ports = self.forwarding_rules.iter().map(|rule| {
            let protocol = rule.protocol.as_deref().unwrap_or("tcp").to_lowercase();
            let targets = self.targets.iter().filter_map(|found| {
                let server = found.target_uuid.as_deref();
                let address = found.target_ip_address.as_deref();

                target(machines, server, address, scheme(&protocol), rule.target_port)
            });

            BalancedPort {
                targets: targets.collect(),
                protocol,
                port: rule.source_port,
            }
        });

        ObservedBalancer {
            name: self
                .display_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| self.uuid.clone()),
            addresses: public
                .chain(self.private_address.filter(|address| !address.is_empty()))
                .collect(),
            ports: ports.collect(),
            id: self.uuid,
        }
    }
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
