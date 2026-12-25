use std::collections::BTreeMap;

use laravel::http::client;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{crypt, lang};
use serde::{Deserialize, Serialize};

use crate::sources::{Access, Observation, ObserveError};
use crate::support::zones::{self, Zone};

/// An account at a provider that Layer8 reads, and where it can change DNS records.
#[model]
pub struct LinkedAccount {
    pub id: u64,
    pub source: Source,
    pub name: String,
    /// Encrypted, and only decrypted when it's used, so that every page still works without the key.
    #[serde(skip)]
    pub token: String,
    /// Where to find a provider that everyone runs themselves.
    pub address: Option<String>,
    pub fingerprint: Option<String>,
    /// The provider in the inventory that stands for this account.
    pub provider_id: Option<u64>,
    #[default]
    pub observation: Observation,
    pub synced_at: Option<Timestamp>,
    /// Why the latest attempt failed, while `observation` still holds what was reported before.
    pub failure: Option<SyncFailure>,
}

#[model]
pub struct IgnoredDifference {
    pub id: u64,
    pub key: String,
}

/// A provider that can be asked what it knows about the infrastructure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Hostinger,
    Cloudflare,
    Proxmox,
    Cpanel,
    Whm,
    Digitalocean,
    Vultr,
    Linode,
    Hetzner,
    Contabo,
    Idcloudhost,
    Namecheap,
    Godaddy,
    Porkbun,
    Mikrotik,
    Opnsense,
    Pfsense,
    Coolify,
    Dokploy,
    Portainer,
    Kubernetes,
}

/// Why a provider or a server couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SyncFailure {
    Unauthorized,
    Unreachable,
    /// It identified itself differently than before.
    Untrusted,
    Unexpected,
}

impl LinkedAccount {
    pub fn access(&self) -> laravel::Result<Access> {
        Ok(Access {
            source: self.source,
            token: crypt::decrypt_string(&self.token)?,
            address: self.address.clone(),
            fingerprint: self.fingerprint.clone(),
        })
    }

    /// The zones whose records can be changed here.
    pub fn dns_zones(&self) -> impl Iterator<Item = Zone<'_>> {
        let hosted = self
            .observation
            .domains
            .iter()
            .filter(|domain| domain.records.is_some());

        hosted.map(|domain| Zone {
            name: &domain.name,
            delegated: &domain.delegated,
        })
    }

    /// The account out of these where the records of a hostname can be changed, and the zone there that has
    /// them. Of several accounts with the same zone, that is the first one.
    pub fn dns_host_of<'a>(hostname: &str, accounts: &'a [Self]) -> Option<(&'a str, &'a Self)> {
        let zone = zones::zone_of(hostname, accounts.iter().flat_map(Self::dns_zones))?;
        let account = accounts
            .iter()
            .find(|account| account.dns_zones().any(|own| own.name == zone))?;

        Some((zone, account))
    }

    /// The accounts where DNS records can be changed, by the zone they host.
    pub async fn dns_hosts() -> laravel::Result<BTreeMap<String, Self>> {
        let mut hosts = BTreeMap::new();

        for account in Self::query().order_by(Self::id).get().await? {
            for zone in account.dns_zones() {
                hosts.entry(zone.name.to_owned()).or_insert_with(|| account.clone());
            }
        }

        Ok(hosts)
    }
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hostinger => "Hostinger",
            Self::Cloudflare => "Cloudflare",
            Self::Proxmox => "Proxmox",
            Self::Cpanel => "cPanel",
            Self::Whm => "WHM",
            Self::Digitalocean => "DigitalOcean",
            Self::Vultr => "Vultr",
            Self::Linode => "Linode",
            Self::Hetzner => "Hetzner",
            Self::Contabo => "Contabo",
            Self::Idcloudhost => "IDCloudHost",
            Self::Namecheap => "Namecheap",
            Self::Godaddy => "GoDaddy",
            Self::Porkbun => "Porkbun",
            Self::Mikrotik => "MikroTik",
            Self::Opnsense => "OPNsense",
            Self::Pfsense => "pfSense",
            Self::Coolify => "Coolify",
            Self::Dokploy => "Dokploy",
            Self::Portainer => "Portainer",
            Self::Kubernetes => "Kubernetes",
        }
    }

    /// The port that it listens on, when everyone runs it at an address of their own.
    pub fn usual_port(self) -> Option<u16> {
        match self {
            Self::Proxmox => Some(8006),
            Self::Cpanel => Some(2083),
            Self::Whm => Some(2087),
            Self::Portainer => Some(9443),
            Self::Kubernetes => Some(6443),
            Self::Mikrotik | Self::Opnsense | Self::Pfsense | Self::Coolify | Self::Dokploy => Some(443),
            Self::Hostinger
            | Self::Cloudflare
            | Self::Digitalocean
            | Self::Vultr
            | Self::Linode
            | Self::Hetzner
            | Self::Contabo
            | Self::Idcloudhost
            | Self::Namecheap
            | Self::Godaddy
            | Self::Porkbun => None,
        }
    }

    /// Whether a domain itself can be an alias there, which a CNAME can't be.
    pub fn has_alias_records(self) -> bool {
        matches!(self, Self::Hostinger | Self::Porkbun)
    }

    /// Whether it says what every server costs, so that a subscription it doesn't list is over.
    pub fn lists_subscriptions(self) -> bool {
        matches!(
            self,
            Self::Hostinger | Self::Digitalocean | Self::Vultr | Self::Linode | Self::Hetzner
        )
    }
}

impl SyncFailure {
    /// Says why a server couldn't be read over SSH.
    pub fn explain_server(self, name: &str) -> String {
        match self {
            Self::Unauthorized => lang::get!(":name doesn't let Layer8 in anymore.", name = name),
            Self::Untrusted => lang::get!(":name identified itself differently than before.", name = name),
            Self::Unreachable | Self::Unexpected => lang::get!(":name couldn't be reached.", name = name),
        }
    }
}

impl From<&client::Error> for SyncFailure {
    fn from(error: &client::Error) -> Self {
        match error {
            client::Error::Connection(_) => Self::Unreachable,
            client::Error::Status(response) if matches!(response.status().as_u16(), 401 | 403) => Self::Unauthorized,
            client::Error::Status(response) if response.status() == 429 || response.server_error() => Self::Unreachable,
            _ => Self::Unexpected,
        }
    }
}

impl From<&ObserveError> for SyncFailure {
    fn from(error: &ObserveError) -> Self {
        match error {
            ObserveError::Request(error) => error.into(),
            ObserveError::Untrusted(_) => Self::Untrusted,
            ObserveError::NothingVisible | ObserveError::NotAllowed(_) | ObserveError::Incomplete => Self::Unauthorized,
            ObserveError::Refused(_) => Self::Unexpected,
        }
    }
}

#[factory(LinkedAccount)]
pub struct LinkedAccountFactory;

impl LinkedAccountFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<LinkedAccount> {
        create!(LinkedAccount {
            source: Source::Cloudflare,
            name: fake.unique().slug(),
            token: crypt::encrypt_string("secret-token").expect("the test key is valid"),
        })
    }
}
