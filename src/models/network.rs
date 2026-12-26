use std::collections::{BTreeMap, HashSet};

use laravel::db::{self, Condition, col, values};
use laravel::lang;
use laravel::model::{BelongsTo, Changes, Draft, HasMany, Hooks, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{Client, EntityKey, EntityType, HopListener, Lifecycle, Project, Relation, RelationType};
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
    /// Where the address is unique, as [`address_scope`] works it out: the network, or 0. Both scopes follow
    /// from the other fields, so an edit, its rollback, and a snapshot leave them out.
    #[default]
    #[serde(skip)]
    pub network_scope: u64,
    /// The client that a private address without a network is unique at, or 0 for nobody and where the client
    /// doesn't matter. `None` leaves the address open while another one is where it belongs, which a unique
    /// index allows any number of times, until that one moves away or this one is changed.
    #[serde(skip)]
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
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

/// An address takes its place as it's written. A public one and one in a network are refused where another one
/// already is, since where they belong is known now. A private one without a network stays open there, since
/// its projects are linked after it's written, so the action that links them has the last word, with [`Ip::moving`].
impl Hooks for Ip {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        let address = draft.get(Ip::address).cloned().unwrap_or_default();
        let network_id = draft.get(Ip::network_id).copied().flatten();

        if draft.get(Ip::slug).is_none() {
            draft.set(Ip::slug, EntityType::Ip.unique_slug(&address).await?);
        }
        let place = address_scope(&address, network_id, None);
        draft.set(Ip::network_scope, place.0);
        draft.set(Ip::client_scope, Box::pin(Ip::take(None, &address, place)).await?);

        Ok(())
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        if changes.has(Ip::address) || changes.has(Ip::network_id) {
            let client = Box::pin(Ip::client_of(self.id, None)).await?;
            let place = address_scope(&self.address, self.network_id, client);
            self.network_scope = place.0;
            self.client_scope = Box::pin(Ip::take(Some(self.id), &self.address, place)).await?;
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

    /// The addresses that a change of `entity` can move: the address itself, or those of a project, whose
    /// client may have changed. A deletion settles what it frees itself, since its links are gone by the time
    /// it's recorded.
    pub fn moved_by(entity: EntityKey) -> Option<Condition> {
        match entity.entity_type {
            EntityType::Ip => Some(col("id").eq(entity.id)),
            EntityType::Project => Some(
                col("id").is_in(
                    db::table("relations")
                        .select(["from_id"])
                        .filter(
                            col("rel_type").eq(RelationType::BelongsToProject) & col("from_type").eq(EntityType::Ip),
                        )
                        .filter(col("to_type").eq(EntityType::Project) & col("to_id").eq(entity.id)),
                ),
            ),
            _ => None,
        }
    }

    /// Puts the addresses that `reach` finds where they now belong, or leaves each open while another one is
    /// there. Those that share an address with one of them come along, and so do the open ones, since a place
    /// that one leaves may be where another belongs. Nothing else is read, so that a sync, which records a
    /// change of each address it adds, doesn't read the whole inventory for each of them.
    pub async fn settle(reach: Condition) -> laravel::Result<()> {
        Ip::settle_first(reach, &[]).await.map(drop)
    }

    /// The address itself, when `entity` is one, which a save of it or a link of it to a project can move.
    pub fn itself(entity: EntityKey) -> Option<Condition> {
        (entity.entity_type == EntityType::Ip).then(|| col("id").eq(entity.id))
    }

    /// Does the writes of an action that can move the addresses `reach` finds, and only then puts them where they
    /// belong, so that it doesn't matter which write comes first. They're open meanwhile, so that no write meets
    /// another address in the unique index, and the first one that another address keeps out refuses the action
    /// as `field`.
    pub async fn moving<T>(
        reach: Option<Condition>,
        field: &str,
        writes: impl Future<Output = laravel::Result<T>>,
    ) -> laravel::Result<T> {
        let Some(reach) = reach else {
            return writes.await;
        };

        db::transaction(async |_| {
            db::table("ips")
                .filter(reach.clone())
                .update(values! { client_scope: None::<u64> })
                .await?;
            let done = writes.await?;
            let placing: Vec<u64> = db::table("ips").filter(reach).pluck("id").await?;

            if !placing.is_empty()
                && let Some((address, place)) = Box::pin(Ip::settle_first(col("id").is_in(&placing), &placing)).await?
            {
                invalid!(field.to_owned() => Ip::taken(&address, place).await?);
            }

            Ok(done)
        })
        .await
    }

    /// Settles the addresses that `reach` finds ahead of any other, and returns the first of them that another
    /// one keeps out, with where it belongs.
    pub async fn place(reach: Condition) -> laravel::Result<Option<(String, (u64, u64))>> {
        let placing: Vec<u64> = db::table("ips").filter(reach).pluck("id").await?;

        Ip::settle_first(col("id").is_in(&placing), &placing).await
    }

    /// Leaves an address open, so that what is written to it next can't meet another one in the unique index
    /// before it's settled.
    pub async fn open(id: u64) -> laravel::Result<()> {
        db::table("ips")
            .filter(col("id").eq(id))
            .update(values! { client_scope: None::<u64> })
            .await?;

        Ok(())
    }

    async fn settle_first(reach: Condition, placing: &[u64]) -> laravel::Result<Option<(String, (u64, u64))>> {
        let near = db::table("ips")
            .select(["address"])
            .filter(reach | col("client_scope").is_null());
        let is_project_of_ip = col("relations.from_id").eq(col("ips.id"))
            & col("relations.from_type").eq(EntityType::Ip)
            & col("relations.rel_type").eq(RelationType::BelongsToProject)
            & col("relations.to_type").eq(EntityType::Project);
        let rows: Vec<Placed> = db::table("ips")
            .select([
                "ips.id",
                "ips.address",
                "ips.network_id",
                "ips.network_scope",
                "ips.client_scope",
                "projects.client_id as owner",
            ])
            .left_join("relations", is_project_of_ip)
            .left_join("projects", col("projects.id").eq(col("relations.to_id")))
            .filter(col("ips.address").is_in(near))
            .get()
            .await?;

        let mut ips: BTreeMap<u64, Placed> = BTreeMap::new();
        for row in rows {
            let owner = row.owner;
            let ip = ips.entry(row.id).or_insert(row);
            ip.owner = ip.owner.into_iter().chain(owner).min();
        }

        let mut taken = HashSet::new();
        let mut moving = Vec::new();
        for ip in ips.into_values() {
            let place = address_scope(&ip.address, ip.network_id, ip.owner);

            if (ip.network_scope, ip.client_scope) == (place.0, Some(place.1)) {
                taken.insert((ip.address.clone(), place));
            } else {
                moving.push((ip, place));
            }
        }

        // Out of the places that another one moves into first, so that two of them can trade places...
        let leaving: Vec<u64> = {
            let wanted: HashSet<(&str, (u64, u64))> =
                moving.iter().map(|(ip, place)| (ip.address.as_str(), *place)).collect();

            moving
                .iter()
                .filter(|(ip, _)| {
                    ip.client_scope
                        .is_some_and(|client| wanted.contains(&(ip.address.as_str(), (ip.network_scope, client))))
                })
                .map(|(ip, _)| ip.id)
                .collect()
        };
        if !leaving.is_empty() {
            db::table("ips")
                .filter(col("id").is_in(&leaving))
                .update(values! { client_scope: None::<u64> })
                .await?;
        }

        moving.sort_by_key(|(ip, _)| (!placing.contains(&ip.id), ip.id));
        let mut kept_out = None;
        for (ip, place) in moving {
            let client = taken.insert((ip.address.clone(), place)).then_some(place.1);

            if client.is_none() && placing.contains(&ip.id) {
                kept_out.get_or_insert((ip.address, place));
            } else if (ip.network_scope, ip.client_scope) != (place.0, client) {
                db::table("ips")
                    .filter(col("id").eq(ip.id))
                    .update(values! { network_scope: place.0, client_scope: client })
                    .await?;
            }
        }

        Ok(kept_out)
    }

    /// Refuses an address where another one already is, with where that is and what to change.
    pub async fn refuse_taken(id: Option<u64>, address: &str, place: (u64, u64), field: &str) -> laravel::Result<()> {
        if Ip::is_taken(id, address, place).await? {
            invalid!(field.to_owned() => Ip::taken(address, place).await?);
        }

        Ok(())
    }

    /// Where another address already is, and what to change. It only names the network or the client that the
    /// address is being put in.
    pub async fn taken(address: &str, place: (u64, u64)) -> laravel::Result<String> {
        Ok(match place {
            _ if is_public(address) => lang::get!(
                ":address is already recorded. A public address is recorded once, so use that one.",
                address = address
            ),
            (0, 0) => lang::get!(
                ":address is already used without a network or a client. Choose a network or a project for one of them.",
                address = address
            ),
            (0, client) => {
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
        })
    }

    async fn is_taken(id: Option<u64>, address: &str, (network, client): (u64, u64)) -> laravel::Result<bool> {
        let mut others =
            Ip::query().filter(Ip::address.eq(address) & Ip::network_scope.eq(network) & Ip::client_scope.eq(client));
        if let Some(id) = id {
            others = others.filter(Ip::id.ne(id));
        }

        others.exists().await
    }

    async fn take(id: Option<u64>, address: &str, place: (u64, u64)) -> laravel::Result<Option<u64>> {
        if !Ip::is_taken(id, address, place).await? {
            return Ok(Some(place.1));
        }
        if is_public(address) || place.0 != 0 {
            invalid!(address => Ip::taken(address, place).await?);
        }

        Ok(None)
    }
}

#[derive(db::FromRow)]
struct Placed {
    id: u64,
    address: String,
    network_id: Option<u64>,
    network_scope: u64,
    client_scope: Option<u64>,
    /// The client of one of its projects, the first one once every project is read.
    owner: Option<u64>,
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

/// Where an address can only be once, as a network and a client: a private one in its network, or else at the
/// client of its project, or 0 for nobody, and any other one everywhere.
pub fn address_scope(address: &str, network_id: Option<u64>, client_id: Option<u64>) -> (u64, u64) {
    match network_id {
        _ if is_public(address) => (0, 0),
        Some(network) => (network, 0),
        None => (0, client_id.unwrap_or(0)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    Public,
    Internal,
    Partner,
}
