use std::collections::{BTreeMap, BTreeSet};

use laravel::context;
use laravel::db::{self, col};
use laravel::model::model;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::{BackupDestination, Role, User};

/// What someone besides the admins may do with a storage. Connecting, changing, and removing one
/// stays with the admins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StorageAbility {
    /// See the storage and how it's doing.
    View,
    /// Also write to it.
    Manage,
}

#[model]
pub struct StoragePermission {
    pub id: u64,
    pub user_id: u64,
    pub backup_destination_id: u64,
    pub ability: StorageAbility,
}

/// What one person may see and use, worked out once for every request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clearance {
    pub role: Role,
    /// Left out for someone who sees every client.
    pub limits: Option<Limits>,
    /// The storages that an admin gave someone who isn't an admin.
    pub storages: BTreeMap<u64, StorageAbility>,
}

/// The clients and projects that were chosen for someone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Limits {
    pub clients: BTreeSet<u64>,
    pub projects: BTreeSet<u64>,
}

impl Clearance {
    pub async fn of(user: &User) -> laravel::Result<Self> {
        if user.role == Role::Admin {
            return Ok(Self {
                role: user.role,
                limits: None,
                storages: BTreeMap::new(),
            });
        }

        let limits = match user.sees_all_clients {
            true => None,
            false => Some(Limits {
                clients: granted("client_user", "client_id", user.id).await?,
                projects: granted("project_user", "project_id", user.id).await?,
            }),
        };
        let storages = StoragePermission::query()
            .filter(StoragePermission::user_id.eq(user.id))
            .get()
            .await?
            .into_iter()
            .map(|permission| (permission.backup_destination_id, permission.ability))
            .collect();

        Ok(Self {
            role: user.role,
            limits,
            storages,
        })
    }

    /// The access of the person of this request, which `authorize_access` worked out.
    pub fn current() -> laravel::Result<Self> {
        context::get_hidden("access").ok_or_else(|| laravel::abort(403))
    }

    pub fn remember(&self) {
        context::add_hidden("access", self.clone());
    }

    pub fn sees_every_client(&self) -> bool {
        self.limits.is_none()
    }

    pub fn may_view_storage(&self, id: u64) -> bool {
        self.role == Role::Admin || self.storages.contains_key(&id)
    }

    /// A viewer only ever looks, whatever was given to them.
    pub fn may_manage_storage(&self, id: u64) -> bool {
        self.role == Role::Admin || self.role == Role::Editor && self.storages.get(&id) == Some(&StorageAbility::Manage)
    }

    /// Whether this takes away anything that `before` gave: a role, every client, a client or a
    /// project, a storage, or the right to manage one.
    pub fn takes_away_from(&self, before: &Self) -> bool {
        let rank = |role: Role| match role {
            Role::Viewer => 0,
            Role::Editor => 1,
            Role::Admin => 2,
        };
        let takes_clients = match (&before.limits, &self.limits) {
            (None, Some(_)) => true,
            (Some(before), Some(now)) => {
                !before.clients.is_subset(&now.clients) || !before.projects.is_subset(&now.projects)
            }
            (_, None) => false,
        };
        let takes_storages = before
            .storages
            .iter()
            .any(|(id, ability)| self.storages.get(id).is_none_or(|now| now < ability));

        rank(self.role) < rank(before.role) || takes_clients || takes_storages
    }
}

pub async fn may_view_storage(user: &User, storage: &BackupDestination) -> laravel::Result<bool> {
    Ok(Clearance::of(user).await?.may_view_storage(storage.id))
}

pub async fn may_manage_storage(user: &User, storage: &BackupDestination) -> laravel::Result<bool> {
    Ok(Clearance::of(user).await?.may_manage_storage(storage.id))
}

async fn granted(table: &str, column: &str, user_id: u64) -> laravel::Result<BTreeSet<u64>> {
    let ids: Vec<u64> = db::table(table)
        .filter(col("user_id").eq(user_id))
        .pluck(column)
        .await?;

    Ok(ids.into_iter().collect())
}
