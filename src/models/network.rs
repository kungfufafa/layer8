use laravel::model::{BelongsTo, HasMany, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{HopListener, Lifecycle};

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
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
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
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Ip: address);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    Public,
    Internal,
    Partner,
}
