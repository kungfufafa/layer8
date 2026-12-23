use std::collections::BTreeMap;

use laravel::crypt;
use laravel::http::client;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::sources::Observation;

/// An account at a provider that Layer8 reads, and where it can change DNS records.
#[model]
pub struct LinkedAccount {
    pub id: u64,
    pub source: Source,
    pub name: String,
    /// Encrypted, and only decrypted when it's used, so that every page still works without the key.
    #[serde(skip)]
    pub token: String,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SyncFailure {
    Unauthorized,
    Unreachable,
    Unexpected,
}

impl LinkedAccount {
    pub fn decrypted_token(&self) -> laravel::Result<String> {
        crypt::decrypt_string(&self.token)
    }

    /// The accounts where DNS records can be changed, by the domain they host.
    pub async fn dns_hosts() -> laravel::Result<BTreeMap<String, Self>> {
        let mut hosts = BTreeMap::new();

        for account in Self::query().order_by(Self::id).get().await? {
            for domain in &account.observation.domains {
                if domain.records.is_some() {
                    hosts.entry(domain.name.clone()).or_insert_with(|| account.clone());
                }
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
