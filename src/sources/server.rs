use std::collections::HashSet;

use laravel::db;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::SyncFailure;
use crate::sources::discovery::{self, ServerDiscovery};
use crate::sources::health::keep_open_ports;
use crate::sources::is_public;
use crate::support::ssh::{self, Login};

/// Prints one fact per line, with tools that every Linux server has.
const SCRIPT: &str = r#"
export LC_ALL=C
echo "hostname $(hostname 2>/dev/null || cat /proc/sys/kernel/hostname)"
echo "cpus $(getconf _NPROCESSORS_ONLN 2>/dev/null || grep -c ^processor /proc/cpuinfo)"
awk '/^MemTotal:/ { print "memory", $2 } /^MemAvailable:/ { print "available", $2 }' /proc/meminfo
awk '{ print "uptime", $1 }' /proc/uptime
if [ -r /etc/os-release ]; then echo "system $(. /etc/os-release && echo "$PRETTY_NAME")"; fi
if command -v systemd-detect-virt >/dev/null; then echo "virtualization $(systemd-detect-virt)"; fi
ip -o -4 addr show scope global 2>/dev/null | awk '{ print "address", $2, $4 }'
{ df -Pkl 2>/dev/null || df -Pk; } | awk 'NR > 1 { print "disk", $1, $2, $3, $NF }'
"#;

/// The size in bytes of what is too small to keep anything on, such as the disk with the settings that
/// a provider starts a server with.
const SMALLEST_DISK: u64 = 100 * 1024 * 1024;

/// Networks inside a server, such as the ones between its containers.
const INNER_NETWORKS: [&str; 7] = ["lo", "docker", "br-", "veth", "virbr", "cni", "flannel"];

/// What a server has, as far as it's known, with sizes in bytes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct Specs {
    pub is_running: Option<bool>,
    pub cpus: Option<u32>,
    pub memory: Option<u64>,
    pub memory_used: Option<u64>,
    pub disks: Vec<Disk>,
    pub system: Option<String>,
    pub started_at: Option<Timestamp>,
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    /// Where it's mounted, or `None` when only its size is known.
    pub mount: Option<String>,
    pub size: u64,
    pub used: Option<u64>,
}

/// What a server told about itself.
#[derive(Clone, Debug)]
pub struct Reading {
    pub hostname: String,
    pub is_physical: bool,
    pub specs: Specs,
    pub discovery: ServerDiscovery,
    pub host_key: String,
}

pub async fn read_server(login: &Login, private_key: &str) -> Result<Reading, SyncFailure> {
    let full_script = format!("{SCRIPT}\n{}", discovery::script());
    let output = ssh::run(login, private_key, &full_script).await?;

    let mut reading = parse(&output.text, output.host_key).ok_or_else(|| {
        tracing::warn!(
            host = login.host,
            output = output.text,
            "a server gave an answer that couldn't be read"
        );
        SyncFailure::Unexpected
    })?;
    let mut addresses = reading.specs.addresses.clone();
    // Many clouds only give a server a private address, and pass on what comes in at its public one...
    if !addresses.iter().any(|address| is_public(address)) {
        addresses = vec![login.host.clone()];
    }
    keep_open_ports(&mut reading.discovery.stores, &addresses).await;

    Ok(reading)
}

/// Returns `None` when this doesn't come from a Linux server.
fn parse(text: &str, host_key: String) -> Option<Reading> {
    let marker = format!("{}\n", discovery::MARKER);
    let (specs_text, discovery) = match text.split_once(&marker) {
        Some((specs_part, discovery_part)) => (specs_part, discovery::parse_discovery(discovery_part)),
        None => (text, ServerDiscovery::default()),
    };

    let mut reading = Reading {
        hostname: String::new(),
        is_physical: false,
        specs: Specs {
            is_running: Some(true),
            ..Specs::default()
        },
        discovery,
        host_key,
    };
    let specs = &mut reading.specs;
    let mut available = None;
    let mut devices = HashSet::new();

    for (name, value) in specs_text.lines().filter_map(|line| line.split_once(' ')) {
        let value = value.trim();

        match name {
            "hostname" => reading.hostname = value.to_lowercase(),
            "cpus" => specs.cpus = value.parse().ok(),
            "memory" => specs.memory = kilobytes(value),
            "available" => available = kilobytes(value),
            "system" => specs.system = Some(value.to_owned()).filter(|system| !system.is_empty()),
            "virtualization" => reading.is_physical = value == "none",
            "uptime" => specs.started_at = value.parse::<f64>().ok().map(|seconds| started(seconds as i64)),
            "address" => {
                if let Some((network, address)) = value.split_once(' ')
                    && !is_inner_network(network)
                {
                    specs.addresses.push(without_prefix(address));
                }
            }
            "disk" => {
                let fields: Vec<&str> = value.split_whitespace().collect();

                if let [device, size, used, mount] = fields[..]
                    && is_storage(device, mount)
                    && devices.insert(device)
                    && let Some(size) = kilobytes(size)
                    && size >= SMALLEST_DISK
                {
                    specs.disks.push(Disk {
                        mount: Some(mount.to_owned()),
                        size,
                        used: kilobytes(used),
                    });
                }
            }
            _ => {}
        }
    }

    specs.memory_used = specs
        .memory
        .zip(available)
        .map(|(memory, available)| memory.saturating_sub(available));

    (specs.memory.is_some() && !reading.hostname.is_empty()).then_some(reading)
}

/// When something started that has been running for this many seconds.
pub(super) fn started(seconds: i64) -> Timestamp {
    (laravel::now() - seconds.seconds()).timestamp()
}

pub(super) fn is_inner_network(name: &str) -> bool {
    INNER_NETWORKS.iter().any(|prefix| name.starts_with(prefix))
}

/// Turns an address such as `192.0.2.10/24` into the address alone.
pub(super) fn without_prefix(address: &str) -> String {
    address.split('/').next().unwrap_or_default().to_owned()
}

fn is_storage(device: &str, mount: &str) -> bool {
    let is_system = ["/boot", "/snap", "/etc"].iter().any(|path| mount.starts_with(path));

    mount == "/" || (device.starts_with("/dev/") && !device.starts_with("/dev/loop") && !is_system)
}

fn kilobytes(text: &str) -> Option<u64> {
    text.parse::<u64>().ok().map(|size| size * 1024)
}
