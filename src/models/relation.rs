use std::collections::{BTreeMap, HashMap};

use laravel::db::{self, col};
use laravel::lang;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{EntityKey, EntityType, Lifecycle, Origin};

#[model]
#[derive(Deserialize)]
pub struct Relation {
    pub id: u64,
    pub rel_type: RelationType,
    pub from_type: EntityType,
    pub from_id: u64,
    pub to_type: EntityType,
    pub to_id: u64,
    #[default]
    pub fields: Value,
    #[default]
    pub source: String,
    pub last_verified: Option<Date>,
    #[default]
    pub lifecycle: Lifecycle,
    /// The account or the server connection whose sync made the link, by what stays when either gets
    /// a new name. `source` keeps the name.
    #[serde(skip)]
    pub account_id: Option<u64>,
    #[serde(skip)]
    pub connection_id: Option<u64>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RelationType {
    RunsOn,
    ReplicaOf,
    BindsTo,
    DependsOn,
    AssignedTo,
    OwnedBy,
    RegisteredAt,
    DnsHostedAt,
    HostedAt,
    MailAt,
    Covers,
    BelongsToProject,
}

/// The links that syncs make, by the kind of item that they start at.
const MADE_BY_SYNCS: [(EntityType, RelationType); 7] = [
    (EntityType::Workload, RelationType::RunsOn),
    (EntityType::Hop, RelationType::RunsOn),
    (EntityType::DataStore, RelationType::RunsOn),
    (EntityType::ComputeNode, RelationType::RunsOn),
    (EntityType::Deployment, RelationType::BindsTo),
    (EntityType::Deployment, RelationType::DependsOn),
    (EntityType::Subscription, RelationType::Covers),
];

#[derive(db::FromRow)]
struct UnnamedLink {
    id: u64,
    rel_type: RelationType,
    from_type: EntityType,
    from_id: u64,
}

#[derive(db::FromRow)]
struct OldRow {
    entity_id: u64,
    summary: String,
}

/// The account id, or the server connection id, that made a link.
type MakerIds = (Option<u64>, Option<u64>);

#[derive(db::FromRow)]
struct NamedLink {
    id: u64,
    source: String,
}

impl Relation {
    /// Names the account or server behind each link from before links said who made them. A link of a
    /// kind that syncs make is theirs when a sync added or updated the item that it starts at, as the
    /// summaries of its history tell, and the newest such sync made it. Any other link stays a person's.
    pub async fn name_makers_from_history() -> laravel::Result<()> {
        let links: Vec<UnnamedLink> = db::table("relations")
            .select(["id", "rel_type", "from_type", "from_id"])
            .filter(col("source").eq(""))
            .get()
            .await?;
        let mut starts: BTreeMap<EntityType, Vec<&UnnamedLink>> = BTreeMap::new();
        for link in &links {
            if MADE_BY_SYNCS.contains(&(link.from_type, link.rel_type)) {
                starts.entry(link.from_type).or_default().push(link);
            }
        }

        for (entity_type, links) in starts {
            for links in links.chunks(500) {
                let ids: Vec<u64> = links.iter().map(|link| link.from_id).collect();
                let rows: Vec<OldRow> = db::table("change_history")
                    .select(["entity_id", "summary"])
                    .filter(col("entity_type").eq(entity_type.name()) & col("entity_id").is_in(ids))
                    .filter(col("source").is_null())
                    .order_by("id")
                    .get()
                    .await?;
                let makers: HashMap<u64, String> = rows
                    .into_iter()
                    .filter_map(|row| match Origin::told_by(&row.summary) {
                        Some(Origin::Sync(source)) => Some((row.entity_id, source)),
                        _ => None,
                    })
                    .collect();

                for link in links {
                    if let Some(source) = makers.get(&link.from_id) {
                        db::table("relations")
                            .filter(col("id").eq(link.id))
                            .update(db::values! { source: source.as_str() })
                            .await?;
                    }
                }
            }
        }

        Ok(())
    }

    /// Gives each link that a sync made, and that only names it, the account or the server connection
    /// that goes by that name now, which keeps it the link's maker after a new name. A name that leads
    /// to nothing, or to more than one, stays as it is.
    pub async fn find_makers_by_name() -> laravel::Result<()> {
        let links: Vec<NamedLink> = db::table("relations")
            .select(["id", "source"])
            .filter(col("source").ne("") & col("account_id").is_null() & col("connection_id").is_null())
            .get()
            .await?;
        if links.is_empty() {
            return Ok(());
        }

        let servers: HashMap<u64, String> = db::table("compute_nodes")
            .select(["id", "name"])
            .get::<(u64, String)>()
            .await?
            .into_iter()
            .collect();
        let mut makers: HashMap<String, Vec<MakerIds>> = HashMap::new();
        for (id, name) in db::table("linked_accounts")
            .select(["id", "name"])
            .get::<(u64, String)>()
            .await?
        {
            makers.entry(name).or_default().push((Some(id), None));
        }
        for (id, server_id) in db::table("server_connections")
            .select(["id", "compute_node_id"])
            .get::<(u64, u64)>()
            .await?
        {
            if let Some(name) = servers.get(&server_id) {
                makers.entry(name.clone()).or_default().push((None, Some(id)));
            }
        }

        for link in links {
            if let Some([(account_id, connection_id)]) = makers.get(&link.source).map(Vec::as_slice) {
                db::table("relations")
                    .filter(col("id").eq(link.id))
                    .update(db::values! { account_id: *account_id, connection_id: *connection_id })
                    .await?;
            }
        }

        Ok(())
    }

    pub fn from_key(&self) -> EntityKey {
        self.from_type.key(self.from_id)
    }

    pub fn to_key(&self) -> EntityKey {
        self.to_type.key(self.to_id)
    }
}

impl RelationType {
    pub fn name(self) -> &'static str {
        match self {
            Self::RunsOn => "runs_on",
            Self::ReplicaOf => "replica_of",
            Self::BindsTo => "binds_to",
            Self::DependsOn => "depends_on",
            Self::AssignedTo => "assigned_to",
            Self::OwnedBy => "owned_by",
            Self::RegisteredAt => "registered_at",
            Self::DnsHostedAt => "dns_hosted_at",
            Self::HostedAt => "hosted_at",
            Self::MailAt => "mail_at",
            Self::Covers => "covers",
            Self::BelongsToProject => "belongs_to_project",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::VARIANTS.iter().copied().find(|rel_type| rel_type.name() == name)
    }

    /// What the form of the entity that a link starts at calls it.
    pub fn label(self) -> String {
        match self {
            Self::RunsOn => lang::get!("Runs on"),
            Self::ReplicaOf => lang::get!("Replica of"),
            Self::BindsTo => lang::get!("Uses data"),
            Self::DependsOn => lang::get!("Depends on"),
            Self::AssignedTo => lang::get!("Person in charge"),
            Self::OwnedBy => lang::get!("Owning team"),
            Self::RegisteredAt => lang::get!("Registrar"),
            Self::DnsHostedAt => lang::get!("DNS managed at"),
            Self::HostedAt => lang::get!("Hosting"),
            Self::MailAt => lang::get!("Email service"),
            Self::Covers => lang::get!("Pays for"),
            Self::BelongsToProject => lang::get!("Project"),
        }
    }

    pub fn allows(self, from: EntityType, to: EntityType) -> bool {
        use EntityType::{
            Certificate, Client, ComputeNode, DataResource, DataStore, Deployment, Domain, Environment,
            ExternalService, Hop, Network, Person, Project, Provider, Subscription, Team, Workload,
        };

        match self {
            Self::RunsOn => matches!(from, Workload | Hop | ComputeNode | DataStore) && to == ComputeNode,
            Self::ReplicaOf => from == DataStore && to == DataStore,
            Self::BindsTo => matches!(from, Workload | Deployment) && to == DataResource,
            Self::DependsOn => from == Deployment && matches!(to, Deployment | ExternalService),
            Self::AssignedTo => from == Deployment && to == Person,
            Self::OwnedBy => from == Deployment && to == Team,
            Self::RegisteredAt | Self::DnsHostedAt | Self::HostedAt | Self::MailAt => from == Domain && to == Provider,
            Self::Covers => {
                from == Subscription
                    && matches!(
                        to,
                        Domain | ComputeNode | Provider | Network | Certificate | ExternalService
                    )
            }
            Self::BelongsToProject => !matches!(from, Client | Project | Environment | Team | Person) && to == Project,
        }
    }

    /// Whether an entity has at most one relation of this type.
    pub fn is_exclusive(self) -> bool {
        matches!(
            self,
            Self::ReplicaOf | Self::RegisteredAt | Self::DnsHostedAt | Self::HostedAt | Self::MailAt
        )
    }
}
