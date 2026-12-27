use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::db::{self, col};
use laravel::model::{BelongsToMany, create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::models::{Clearance, Client, Limits, Role, User};

/// What every value starts with, so that a scanner for leaked secrets can tell one.
const PREFIX: &str = "l8_";

/// A credential that lets a script read the inventory, never more than its owner may at that moment.
/// Only a hash of its value is kept.
#[model]
pub struct ApiToken {
    pub id: u64,
    pub user_id: u64,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    /// Off when it only reads the clients chosen for it, out of those its owner sees.
    pub sees_all_clients: bool,
    pub expires_at: Option<Timestamp>,
    /// Written at most once a minute, so that a busy script doesn't write on every request.
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to_many]
    pub clients: BelongsToMany<Client>,
}

impl ApiToken {
    /// Makes a token for someone, and gives its value, which is never shown again.
    pub async fn issue(
        owner: &User,
        name: &str,
        expires_at: Option<Timestamp>,
        clients: Option<&[u64]>,
    ) -> laravel::Result<(Self, String)> {
        let value = new_value()?;
        let token = create!(Self {
            user_id: owner.id,
            name,
            token_hash: hash(&value),
            sees_all_clients: clients.is_none(),
            expires_at,
            last_used_at: None::<Timestamp>,
        })
        .await?;
        token.clients().sync(clients.unwrap_or_default()).await?;

        Ok((token, value))
    }

    /// The token that this value opens, unless it ended.
    pub async fn opened_by(value: &str) -> laravel::Result<Option<Self>> {
        if !value.starts_with(PREFIX) {
            return Ok(None);
        }
        let token = Self::query().filter(Self::token_hash.eq(hash(value))).first().await?;

        Ok(token.filter(|token| !token.has_expired()))
    }

    pub fn has_expired(&self) -> bool {
        self.expires_at
            .is_some_and(|expires_at| expires_at <= laravel::now().timestamp())
    }

    pub async fn note_use(&self) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let is_recent = self.last_used_at.is_some_and(|used_at| used_at > now - 1.minutes());
        if is_recent {
            return Ok(());
        }

        Self::query()
            .filter(Self::id.eq(self.id))
            .update()
            .last_used_at(now)
            .await?;

        Ok(())
    }

    /// What it may read now: what its owner may, cut down to its clients.
    pub async fn clearance(&self, owner: &User) -> laravel::Result<Clearance> {
        let access = Clearance::of(owner).await?;
        if self.sees_all_clients {
            return Ok(access);
        }
        let clients: Vec<u64> = db::table("api_token_client")
            .filter(col("api_token_id").eq(self.id))
            .pluck("client_id")
            .await?;

        access.narrowed_to(&clients.into_iter().collect()).await
    }
}

impl Clearance {
    /// Only these clients of what this sees, and nothing about the whole installation, such as its
    /// storages and backups.
    pub async fn narrowed_to(self, clients: &BTreeSet<u64>) -> laravel::Result<Self> {
        let limits = match self.limits {
            None => Limits {
                clients: clients.clone(),
                projects: BTreeSet::new(),
            },
            Some(limits) => {
                let projects: Vec<u64> = db::table("projects")
                    .filter(col("id").is_in(limits.projects.iter().copied().collect::<Vec<_>>()))
                    .filter(col("client_id").is_in(clients.iter().copied().collect::<Vec<_>>()))
                    .pluck("id")
                    .await?;
                Limits {
                    clients: limits.clients.intersection(clients).copied().collect(),
                    projects: projects.into_iter().collect(),
                }
            }
        };

        Ok(Self {
            role: Role::Viewer,
            limits: Some(limits),
            storages: BTreeMap::new(),
        })
    }
}

fn new_value() -> laravel::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// A value has 256 random bits, so a fast hash keeps it as safe as a slow one would.
fn hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
