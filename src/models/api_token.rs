use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, col};
use laravel::model::{BelongsToMany, create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::models::{Clearance, Client, Limits, Role, User};
use crate::support::tokens::{hash_token, random_token};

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
    /// When someone other than its owner took it back, which its owner is shown until they clear it.
    pub revoked_at: Option<Timestamp>,
    pub revoked_by: Option<String>,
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
        let value = format!("{PREFIX}{}", random_token()?);
        let token = create!(Self {
            user_id: owner.id,
            name,
            token_hash: hash_token(&value),
            sees_all_clients: clients.is_none(),
            expires_at,
            last_used_at: None::<Timestamp>,
            revoked_at: None::<Timestamp>,
            revoked_by: None::<String>,
        })
        .await?;
        token.clients().sync(clients.unwrap_or_default()).await?;

        Ok((token, value))
    }

    /// The token that this value opens, unless it ended or was taken back.
    pub async fn opened_by(value: &str) -> laravel::Result<Option<Self>> {
        if !value.starts_with(PREFIX) {
            return Ok(None);
        }
        let token = Self::query()
            .filter(Self::token_hash.eq(hash_token(value)))
            .first()
            .await?;

        Ok(token.filter(|token| !token.has_expired() && token.revoked_at.is_none()))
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
