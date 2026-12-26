use laravel::model::{BelongsTo, Changes, Draft, HasMany, Hooks, model};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{EntityType, HopListener, Lifecycle};
use crate::sources::is_public;

#[model(hooks)]
#[derive(Deserialize)]
pub struct Network {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub cidr: Option<String>,
    pub gateway: Option<String>,
    pub vlan: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub ips: HasMany<Ip>,
}

slug_from!(Network: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Ip {
    pub id: u64,
    #[default]
    pub slug: String,
    pub address: String,
    pub network_id: Option<u64>,
    /// The network that the address is unique in, or 0 for one that is unique everywhere. It stays when the
    /// network is deleted, where 0 could clash with the same address elsewhere, and fits again on a restore.
    #[default]
    pub network_scope: u64,
    pub exposure: Option<Exposure>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub network: BelongsTo<Option<Network>>,
    #[has_many]
    pub listeners: HasMany<HopListener>,
}

impl Hooks for Ip {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        let address = draft.get(Ip::address).cloned().unwrap_or_default();
        let network_id = draft.get(Ip::network_id).copied().flatten();

        if draft.get(Ip::slug).is_none() {
            draft.set(Ip::slug, EntityType::Ip.unique_slug(&address).await?);
        }
        draft.set(Ip::network_scope, network_scope(&address, network_id));

        Ok(())
    }

    async fn updating(&mut self, _: &Changes<Self>) -> laravel::Result<()> {
        self.network_scope = network_scope(&self.address, self.network_id);

        Ok(())
    }
}

/// Where an address can only be once: a private one in its network, and any other one everywhere.
pub fn network_scope(address: &str, network_id: Option<u64>) -> u64 {
    network_id.filter(|_| !is_public(address)).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    Public,
    Internal,
    Partner,
}
