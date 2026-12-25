//! What Cloudflare runs itself, in front of servers or instead of them.

use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};

use crate::sources::ObservedStore;

/// What the names of tunnels end with, after their ID.
pub const TUNNEL_SUFFIX: &str = ".cfargotunnel.com";

/// What an account at Cloudflare holds besides DNS.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedEdge {
    pub tunnels: Vec<ObservedTunnel>,
    pub programs: Vec<ObservedProgram>,
    /// Which requests are answered by a program, before they get to a server.
    pub routes: Vec<ObservedRoute>,
    pub stores: Vec<ObservedStore>,
    /// What the token isn't allowed to read, so that nothing is known about it.
    pub unread: Vec<EdgePart>,
}

/// Something at Cloudflare that takes a permission of its own to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgePart {
    Tunnels,
    Workers,
    Routes,
    Pages,
    Buckets,
    Databases,
    Namespaces,
}

/// A connection that a server keeps open to Cloudflare, over which visitors reach it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedTunnel {
    pub id: String,
    pub name: String,
    pub status: TunnelStatus,
    pub connectors: Vec<ObservedConnector>,
    /// Where its requests go, or `None` when only the server that it runs on knows.
    pub ingress: Option<Vec<ObservedIngress>>,
    /// Whether it also opens a private network, which isn't seen from any hostname.
    pub is_private_network: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelStatus {
    Healthy,
    /// Some of its connections are lost, but it still works.
    Degraded,
    Down,
    /// It was never started.
    Inactive,
    #[serde(other)]
    Unknown,
}

/// A running copy of the program that keeps a tunnel open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedConnector {
    /// The public address that it connects from, which can be the one of a router.
    pub address: Option<String>,
    pub version: Option<String>,
    /// The data centers that it's connected to, such as `CGK`.
    pub places: Vec<String>,
}

/// A rule of a tunnel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedIngress {
    pub hostname: Option<String>,
    pub path: Option<String>,
    /// Where the requests go as seen from the server, such as `http://localhost:8080`.
    pub service: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramKind {
    Worker,
    Pages,
}

/// An app that runs at Cloudflare instead of on a server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedProgram {
    pub kind: ProgramKind,
    pub name: String,
    /// `web`, or `worker` or `scheduler` for one that nobody visits.
    pub role: String,
    pub data: Vec<UsedData>,
    /// The Workers that it calls.
    pub calls: Vec<String>,
}

/// Something in one of the stores at Cloudflare.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UsedData {
    pub store: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedRoute {
    pub host: String,
    /// The start of the path, or `None` for everything.
    pub path: Option<String>,
    /// The program that answers, or `None` to pass the requests on to the server after all.
    pub program: Option<(ProgramKind, String)>,
}

/// What a tunnel sends requests to.
#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    Web {
        host: String,
        port: u16,
    },
    Socket(String),
    /// Something that isn't a website, such as SSH or a database.
    Other {
        host: String,
        port: Option<u16>,
    },
    /// The tunnel answers by itself, such as with an error for unknown hosts.
    Itself,
}

impl ObservedEdge {
    pub fn has_read(&self, part: EdgePart) -> bool {
        !self.unread.contains(&part)
    }

    /// Whether a program answers every request for a host, so that none gets to a server.
    pub fn answers(&self, host: &str) -> bool {
        self.routes
            .iter()
            .any(|route| route.path.is_none() && route.program.is_some() && route.host.eq_ignore_ascii_case(host))
    }
}

impl ObservedIngress {
    /// Leaves out what isn't filled in, and any password in the address of the service.
    pub(super) fn new(hostname: Option<&str>, path: Option<&str>, service: Option<&str>) -> Option<Self> {
        let filled = |text: Option<&str>| text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let service = filled(service)?;
        let service = match service.split_once("://") {
            Some((scheme, rest)) => {
                let authority = rest.split('/').next().unwrap_or_default();
                let login = authority.rfind('@').map_or(0, |at| at + 1);

                format!("{scheme}://{}", &rest[login..])
            }
            None => service,
        };

        Some(Self {
            hostname: filled(hostname).map(|hostname| hostname.to_lowercase()),
            path: filled(path),
            service,
        })
    }
}

impl ProgramKind {
    /// The kind of runtime that its workloads have.
    pub fn runtime(self) -> &'static str {
        match self {
            Self::Worker => "cloudflare_worker",
            Self::Pages => "cloudflare_pages",
        }
    }
}

impl Destination {
    /// Reads the service of a tunnel rule, such as `http://localhost:8080` or `http_status:404`.
    pub fn of(service: &str) -> Self {
        let service = service.trim();

        if let Some(path) = service.strip_prefix("unix:").or(service.strip_prefix("unix+tls:")) {
            return Self::Socket(path.to_owned());
        }

        let Some((scheme, rest)) = service.split_once("://") else {
            return Self::Itself;
        };
        let authority = rest.split('/').next().unwrap_or_default();
        let is_bare_address = authority.parse::<Ipv6Addr>().is_ok();
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !is_bare_address && port.parse::<u16>().is_ok() => (host, port.parse().ok()),
            _ => (authority, None),
        };
        let host = host.trim_matches(['[', ']']).to_lowercase();

        match scheme.to_lowercase().as_str() {
            "http" => Self::Web {
                host,
                port: port.unwrap_or(80),
            },
            "https" => Self::Web {
                host,
                port: port.unwrap_or(443),
            },
            _ => Self::Other { host, port },
        }
    }
}

/// Whether a name or address means the machine itself.
pub fn is_local_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "0.0.0.0" | "::")
}
