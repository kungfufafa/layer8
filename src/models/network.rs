use laravel::lang;
use laravel::model::{BelongsTo, Changes, Draft, HasMany, Hooks, model, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{Client, EntityType, HopListener, Lifecycle, Project, Relation, RelationType};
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
    /// Where the address is unique, as [`address_scope`] works it out: the network, or 0. It stays when the
    /// network is deleted, where 0 could clash with the same address elsewhere, until the address, its network,
    /// or its project changes.
    #[default]
    pub network_scope: u64,
    /// The client that a private address without a network is unique at, 0 where the client doesn't matter,
    /// and `None` without a client. A unique index lets any number of rows be empty, so those are checked when
    /// someone saves them.
    pub client_scope: Option<u64>,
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

/// An address is written before its links, so its client stays open until [`Ip::rescope`] settles it with the
/// projects that the save chose. The client that it had may already have the new address.
impl Hooks for Ip {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        let address = draft.get(Ip::address).cloned().unwrap_or_default();
        let network_id = draft.get(Ip::network_id).copied().flatten();

        if draft.get(Ip::slug).is_none() {
            draft.set(Ip::slug, EntityType::Ip.unique_slug(&address).await?);
        }
        let (network, client) = address_scope(&address, network_id, None);
        draft.set(Ip::network_scope, network);
        draft.set(Ip::client_scope, client);

        Ok(())
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        if changes.has(Ip::address) || changes.has(Ip::network_id) {
            (self.network_scope, self.client_scope) = address_scope(&self.address, self.network_id, None);
        }

        Ok(())
    }
}

impl Ip {
    /// The client of the project that an address is in, the first of several, with `moved` as it will be.
    pub async fn client_of(id: u64, moved: Option<&Project>) -> laravel::Result<Option<u64>> {
        let projects: Vec<u64> = Relation::query()
            .filter(Relation::rel_type.eq(RelationType::BelongsToProject) & Relation::to_type.eq(EntityType::Project))
            .filter(Relation::from_type.eq(EntityType::Ip) & Relation::from_id.eq(id))
            .pluck(Relation::to_id)
            .await?;

        client_of_projects(projects, moved).await
    }

    /// Puts an address where it can only be once after its project or the client of that changed, or refuses
    /// the change.
    pub async fn rescope(id: u64, moved: Option<&Project>, field: &str) -> laravel::Result<()> {
        let Some(mut ip) = Ip::find(id).await? else {
            return Ok(());
        };
        let (network, client) = address_scope(&ip.address, ip.network_id, Ip::client_of(id, moved).await?);
        Ip::refuse_taken(Some(id), &ip.address, (network, client), field).await?;

        if (network, client) != (ip.network_scope, ip.client_scope) {
            update!(ip {
                network_scope: network,
                client_scope: client
            })
            .await?;
        }

        Ok(())
    }

    /// Refuses an address where another one already is, with where that is and what to change. It only names
    /// the network or the client that the address is being put in.
    pub async fn refuse_taken(
        id: Option<u64>,
        address: &str,
        (network, client): (u64, Option<u64>),
        field: &str,
    ) -> laravel::Result<()> {
        let mut others = Ip::query().filter(Ip::address.eq(address) & Ip::network_scope.eq(network));
        others = match client {
            Some(client) => others.filter(Ip::client_scope.eq(client)),
            None => others.filter(Ip::client_scope.is_null()),
        };
        if let Some(id) = id {
            others = others.filter(Ip::id.ne(id));
        }

        if !others.exists().await? {
            return Ok(());
        }

        let refusal = match (network, client) {
            _ if is_public(address) => lang::get!(
                ":address is already recorded. A public address is recorded once, so use that one.",
                address = address
            ),
            (0, Some(client)) => {
                let client = Client::find(client)
                    .await?
                    .map(|client| client.name)
                    .unwrap_or_default();

                lang::get!(
                    ":address is already used without a network at :client. Choose a network of :client for one of them.",
                    address = address,
                    client = client
                )
            }
            (0, None) => lang::get!(
                ":address is already used without a network or a client. Choose a network or a project for one of them.",
                address = address
            ),
            (network, _) => {
                let network = Network::find(network)
                    .await?
                    .map(|network| network.name)
                    .unwrap_or_default();

                lang::get!(
                    ":address is already used in :network. Choose another network, or change the address there.",
                    address = address,
                    network = network
                )
            }
        };

        invalid!(field.to_owned() => refusal);
    }
}

/// The client of the first of these projects, with `moved` as it will be.
pub async fn client_of_projects(ids: Vec<u64>, moved: Option<&Project>) -> laravel::Result<Option<u64>> {
    let projects = Project::query().filter(Project::id.is_in(ids)).get().await?;

    Ok(projects
        .iter()
        .map(|project| {
            moved
                .filter(|moved| moved.id == project.id)
                .unwrap_or(project)
                .client_id
        })
        .min())
}

/// Where an address can only be once: a private one in its network, or else at the client of its project,
/// and any other one everywhere.
pub fn address_scope(address: &str, network_id: Option<u64>, client_id: Option<u64>) -> (u64, Option<u64>) {
    match network_id {
        _ if is_public(address) => (0, Some(0)),
        Some(network) => (network, Some(0)),
        None => (0, client_id),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    Public,
    Internal,
    Partner,
}
