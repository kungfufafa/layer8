use std::fmt::{self, Display, Formatter};

use laravel::ai::Schema;
use laravel::db::{self, col};
use laravel::lang;
use laravel::model::Model;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::{
    App, Certificate, Client, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, Environment,
    ExternalService, Hop, HopListener, HopRule, Ip, Network, Person, Policy, Project, Provider, Subdomain,
    Subscription, Team, Workload,
};

/// Calls a macro with every entity's model and the name of its list in the graph.
macro_rules! for_each_entity {
    ($callback:ident) => {
        $callback! {
            Domain: domains,
            Subdomain: subdomains,
            DnsRecord: dns_records,
            Ip: ips,
            Network: networks,
            Hop: hops,
            HopListener: listeners,
            HopRule: rules,
            Certificate: certificates,
            ComputeNode: compute_nodes,
            App: apps,
            Deployment: deployments,
            Workload: workloads,
            DataStore: data_stores,
            DataResource: data_resources,
            ExternalService: external_services,
            Policy: policies,
            Provider: providers,
            Subscription: subscriptions,
            Client: clients,
            Project: projects,
            Environment: environments,
            Team: teams,
            Person: people,
        }
    };
}

pub(crate) use for_each_entity;

/// Leaves room for a number in a column of 255 characters.
const SLUG_LENGTH: usize = 240;

macro_rules! entity_types {
    ($($model:ident: $list:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum, Schema)]
        #[serde(rename_all = "snake_case")]
        pub enum EntityType {
            $($model),*
        }

        impl EntityType {
            pub fn table(self) -> &'static str {
                match self {
                    $(Self::$model => $model::META.table),*
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$model => $model::META.morph),*
                }
            }

            /// The columns of the table, which an edit can change.
            pub fn columns(self) -> Vec<&'static str> {
                let columns: Vec<&'static str> = match self {
                    $(Self::$model => $model::META.columns.iter().map(|column| column.name).collect()),*
                };

                columns.into_iter().filter(|name| *name != "created_at").collect()
            }
        }

        $(
            impl From<&$model> for EntityKey {
                fn from(model: &$model) -> Self {
                    EntityType::$model.key(model.id)
                }
            }
        )*
    };
}

for_each_entity!(entity_types);

#[laravel::input]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct EntityKey {
    pub entity_type: EntityType,
    pub id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Planned,
    Active,
    Deprecated,
    Decommissioned,
}

/// What the database does to a child row when its parent is deleted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnDelete {
    Cascade,
    Detach,
    Restrict,
}

pub struct Child {
    pub entity_type: EntityType,
    pub foreign_key: &'static str,
    pub on_delete: OnDelete,
}

impl EntityType {
    pub fn all() -> impl Iterator<Item = Self> {
        Self::VARIANTS.iter().copied()
    }

    pub const fn key(self, id: u64) -> EntityKey {
        EntityKey { entity_type: self, id }
    }

    pub fn label(self) -> String {
        lang::get!(&self.name().replace('_', " "))
    }

    /// Whether a policy, such as a firewall or a backup plan, can be attached to this kind of entity.
    pub fn can_be_protected(self) -> bool {
        matches!(
            self,
            Self::Hop | Self::ComputeNode | Self::Network | Self::DataStore | Self::App
        )
    }

    pub fn children(self) -> Vec<Child> {
        use OnDelete::{Cascade, Detach, Restrict};

        let children = match self {
            Self::Domain => vec![(Self::Subdomain, "domain_id", Detach)],
            Self::Subdomain => vec![(Self::DnsRecord, "subdomain_id", Cascade)],
            Self::Network => vec![(Self::Ip, "network_id", Detach)],
            Self::Ip => vec![(Self::HopListener, "ip_id", Detach)],
            Self::Hop => vec![
                (Self::HopListener, "hop_id", Cascade),
                (Self::HopRule, "target_hop_id", Detach),
            ],
            Self::HopListener => vec![
                (Self::HopRule, "listener_id", Cascade),
                (Self::Certificate, "listener_id", Cascade),
            ],
            Self::Workload => vec![(Self::HopRule, "target_workload_id", Detach)],
            Self::App => vec![(Self::Deployment, "app_id", Cascade)],
            Self::Deployment => vec![(Self::Workload, "deployment_id", Cascade)],
            Self::Environment => vec![
                (Self::Deployment, "environment_id", Restrict),
                (Self::ComputeNode, "environment_id", Detach),
            ],
            Self::DataStore => vec![(Self::DataResource, "store_id", Cascade)],
            Self::Provider => vec![
                (Self::Subscription, "provider_id", Detach),
                (Self::ComputeNode, "provider_id", Detach),
            ],
            Self::Client => vec![(Self::Project, "client_id", Cascade)],
            _ => vec![],
        };

        children
            .into_iter()
            .map(|(entity_type, foreign_key, on_delete)| Child {
                entity_type,
                foreign_key,
                on_delete,
            })
            .collect()
    }

    pub async fn unique_slug(self, text: &str) -> laravel::Result<String> {
        let slug = text.replace('*', "wildcard").replace('.', "-").slug();
        let slug = if slug.is_empty() { self.name().slug() } else { slug };
        let slug: String = slug.chars().take(SLUG_LENGTH).collect();

        let taken: Vec<String> = db::table(self.table())
            .filter(col("slug").eq(&slug) | col("slug").like(format!("{slug}-%")))
            .pluck("slug")
            .await?;

        let mut unique = slug.clone();
        let mut suffix = 1;

        while taken.contains(&unique) {
            suffix += 1;
            unique = format!("{slug}-{suffix}");
        }

        Ok(unique)
    }
}

impl EntityKey {
    pub async fn slug(self) -> laravel::Result<String> {
        let slug = db::table(self.entity_type.table())
            .filter(col("id").eq(self.id))
            .value("slug")
            .await?;

        Ok(slug.unwrap_or_default())
    }

    pub async fn exists(self) -> laravel::Result<bool> {
        db::table(self.entity_type.table())
            .filter(col("id").eq(self.id))
            .exists()
            .await
    }
}

impl Display for EntityKey {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.entity_type.name(), self.id)
    }
}

/// Fills an empty slug from the model's other columns when it's created. A column that holds a
/// parent's ID stands for the parent's slug.
macro_rules! slug_from {
    ($model:ident: $($column:ident $(-> $parent:ident)?),+) => {
        impl laravel::model::Hooks for $model {
            async fn creating(draft: &mut laravel::model::Draft<Self>) -> laravel::Result<()> {
                if draft.get($model::slug).is_none() {
                    let mut parts: Vec<String> = Vec::new();
                    $(slug_from!(@part parts, draft, $model::$column $(-> $parent)?);)+

                    let slug = $crate::models::EntityType::$model.unique_slug(&parts.join(" ")).await?;
                    draft.set($model::slug, slug);
                }

                Ok(())
            }
        }
    };
    (@part $parts:ident, $draft:ident, $model:ident::$column:ident) => {
        if let Some(value) = $draft.get($model::$column) {
            $parts.extend($crate::models::entity::SlugPart::text(value));
        }
    };
    (@part $parts:ident, $draft:ident, $model:ident::$column:ident -> $parent:ident) => {
        if let Some(&id) = $draft.get($model::$column) {
            $parts.push($crate::models::EntityType::$parent.key(id).slug().await?);
        }
    };
}

pub(crate) use slug_from;

pub trait SlugPart {
    fn text(&self) -> Option<String>;
}

impl SlugPart for String {
    fn text(&self) -> Option<String> {
        Some(self.clone())
    }
}

impl SlugPart for u16 {
    fn text(&self) -> Option<String> {
        Some(self.to_string())
    }
}

impl<T: SlugPart> SlugPart for Option<T> {
    fn text(&self) -> Option<String> {
        self.as_ref().and_then(T::text)
    }
}
