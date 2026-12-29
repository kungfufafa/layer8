use laravel::model::{BelongsTo, HasMany, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{Ip, Lifecycle, Workload};

#[model(hooks)]
#[derive(Deserialize)]
pub struct Hop {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub category: HopCategory,
    #[default]
    pub kind: String,
    pub tls_mode: Option<TlsMode>,
    pub config_location: Option<String>,
    pub managed_by: Option<String>,
    pub runbook_url: Option<String>,
    pub incident_url: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub listeners: HasMany<HopListener>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Hop: name);

impl Hop {
    /// Whether this is a provider that visitors come in at, wherever the server is.
    pub fn is_edge(&self) -> bool {
        self.kind == "cdn"
    }

    /// Whether a server opened this connection to a provider by itself, so that nobody has to reach it.
    pub fn is_tunnel(&self) -> bool {
        self.kind == "tunnel"
    }

    /// What the provider calls the tunnel.
    pub fn tunnel_id(&self) -> Option<&str> {
        self.attributes["tunnel_id"].as_str()
    }

    /// Whether this spreads the requests to a port over several servers.
    pub fn is_load_balancer(&self) -> bool {
        self.kind == "load_balancer"
    }

    /// What the provider calls the load balancer, when it was read from there.
    pub fn load_balancer_id(&self) -> Option<&str> {
        self.attributes["load_balancer_id"].as_str()
    }
}

#[model(hooks)]
#[derive(Deserialize)]
pub struct HopListener {
    pub id: u64,
    #[default]
    pub slug: String,
    pub hop_id: u64,
    pub ip_id: Option<u64>,
    pub port: Option<u16>,
    #[default]
    pub protocol: String,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub hop: BelongsTo<Hop>,
    #[belongs_to]
    pub ip: BelongsTo<Option<Ip>>,
    #[has_many(foreign_key = "listener_id")]
    pub rules: HasMany<HopRule>,
    #[has_many(foreign_key = "listener_id")]
    pub certificates: HasMany<Certificate>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(HopListener: hop_id -> Hop, port);

#[model(hooks)]
#[derive(Deserialize)]
pub struct HopRule {
    pub id: u64,
    #[default]
    pub slug: String,
    pub listener_id: u64,
    pub match_host: Option<String>,
    pub match_path: Option<String>,
    pub target_hop_id: Option<u64>,
    pub target_workload_id: Option<u64>,
    pub target_port: Option<u16>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub listener: BelongsTo<HopListener>,
    #[belongs_to]
    pub target_hop: BelongsTo<Option<Hop>>,
    #[belongs_to]
    pub target_workload: BelongsTo<Option<Workload>>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(HopRule: listener_id -> HopListener, match_host, match_path);

impl HopRule {
    /// Where a tunnel sends the requests, as seen from the server, such as `http://localhost:8080`.
    pub fn service(&self) -> Option<&str> {
        self.attributes["service"].as_str()
    }

    pub fn is_discovered(&self) -> bool {
        self.attributes["discovered"] == true
    }
}

#[model(hooks)]
#[derive(Deserialize)]
pub struct Certificate {
    pub id: u64,
    #[default]
    pub slug: String,
    pub listener_id: u64,
    #[default]
    pub hostnames: String,
    pub issuer: Option<String>,
    pub auto_renew: Option<bool>,
    pub auto_renew_method: Option<String>,
    /// When it expires, as someone wrote it down for a certificate that no monitor reads.
    pub expires_at: Option<Date>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub listener: BelongsTo<HopListener>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Certificate: listener_id -> HopListener, issuer);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum HopCategory {
    Forwarding,
    Proxy,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    Terminate,
    Passthrough,
    Reencrypt,
}
