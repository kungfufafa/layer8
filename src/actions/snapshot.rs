use std::collections::BTreeSet;

use laravel::db::{self, Values, col};
use laravel::lang;
use laravel::model::Model;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::relate::refuse_loop;
use crate::graph::Graph;
use crate::models::*;

/// Everything that is lost when entities are deleted, so that the deletion can be undone.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    entities: Vec<(EntityType, Value)>,
    relations: Vec<Value>,
    field_meta: Vec<Value>,
    policy_attachments: Vec<Value>,
    detached: Vec<Detached>,
    /// The projects of each deleted item, which tell whose it was.
    #[serde(default)]
    owners: Vec<(EntityKey, BTreeSet<u64>)>,
}

/// A child that stays behind without its parent.
#[derive(Debug, Serialize, Deserialize)]
struct Detached {
    parent: (EntityType, u64),
    child: (EntityType, u64),
    foreign_key: String,
}

impl Snapshot {
    /// Copies the entities, which are listed parents first, and everything that links to them.
    pub fn take(graph: &Graph, entities: &[EntityKey]) -> laravel::Result<Self> {
        let mut snapshot = Self::default();

        for &entity in entities {
            if let Some(row) = graph.row(entity) {
                let mut row = row.clone();
                row["created_at"] = serde_json::to_value(graph.made_at(entity))?;
                snapshot.entities.push((entity.entity_type, row));
            }
            snapshot.owners.push((entity, graph.effective_projects(entity).ids));

            for child in entity.entity_type.children() {
                if child.on_delete == OnDelete::Detach {
                    snapshot.detached.extend(
                        graph
                            .edges_to(entity)
                            .filter(|edge| edge.is_from(&child) && !entities.contains(&edge.from))
                            .map(|edge| Detached {
                                parent: (entity.entity_type, entity.id),
                                child: (edge.from.entity_type, edge.from.id),
                                foreign_key: child.foreign_key.to_owned(),
                            }),
                    );
                }
            }
        }

        for relation in &graph.relations {
            if entities.contains(&relation.from_key()) || entities.contains(&relation.to_key()) {
                let mut row = serde_json::to_value(relation)?;
                row["created_at"] = serde_json::to_value(relation.created_at)?;
                row["account_id"] = relation.account_id.into();
                row["connection_id"] = relation.connection_id.into();
                snapshot.relations.push(row);
            }
        }

        for meta in &graph.field_meta {
            if entities.contains(&meta.entity_type.key(meta.entity_id)) {
                snapshot.field_meta.push(serde_json::to_value(meta)?);
            }
        }

        for attachment in &graph.attachments {
            if entities.contains(&attachment.policy_key()) || entities.contains(&attachment.target_key()) {
                snapshot.policy_attachments.push(serde_json::to_value(attachment)?);
            }
        }

        Ok(snapshot)
    }

    /// Whether this deleted item belonged to these projects only.
    pub fn was_within(&self, key: EntityKey, projects: &BTreeSet<u64>) -> bool {
        self.owners
            .iter()
            .find(|(owned, _)| *owned == key)
            .is_some_and(|(_, owners)| !owners.is_empty() && owners.is_subset(projects))
    }

    pub fn rows(&self) -> impl Iterator<Item = (EntityKey, &Value)> + '_ {
        self.entities
            .iter()
            .filter_map(|(entity_type, row)| Some((entity_type.key(row["id"].as_u64()?), row)))
    }

    pub fn keys(&self) -> impl Iterator<Item = EntityKey> + '_ {
        self.entities
            .iter()
            .filter_map(|(entity_type, row)| Some(entity_type.key(row["id"].as_u64()?)))
    }

    /// What a restore makes or changes: everything that was deleted, and what was detached from it.
    pub fn touched(&self) -> Vec<EntityKey> {
        let detached = self
            .detached
            .iter()
            .map(|detached| detached.child.0.key(detached.child.1));

        self.keys().chain(detached).collect()
    }

    pub fn count(&self, entity_type: EntityType) -> usize {
        self.entities.iter().filter(|(other, _)| *other == entity_type).count()
    }

    pub async fn restore(self) -> laravel::Result<()> {
        let addresses = self.addresses();

        Box::pin(Ip::moving(
            Some(col("id").is_in(&addresses)),
            "restoration",
            self.bring_back(),
        ))
        .await
    }

    /// The addresses that coming back can move: those it brings back, and those it links to a project or puts in
    /// a network again.
    fn addresses(&self) -> Vec<u64> {
        let brought_back = self
            .entities
            .iter()
            .filter(|(entity_type, _)| *entity_type == EntityType::Ip)
            .filter_map(|(_, row)| row["id"].as_u64());
        let linked = self
            .relations
            .iter()
            .filter_map(|row| serde_json::from_value::<Relation>(row.clone()).ok())
            .filter(|relation| {
                relation.rel_type == RelationType::BelongsToProject && relation.from_type == EntityType::Ip
            })
            .map(|relation| relation.from_id);
        let attached = self
            .detached
            .iter()
            .filter(|detached| detached.child.0 == EntityType::Ip)
            .map(|detached| detached.child.1);

        brought_back.chain(linked).chain(attached).collect()
    }

    async fn bring_back(self) -> laravel::Result<()> {
        let back: Vec<EntityKey> = self.keys().collect();

        for (entity_type, mut row) in self.entities {
            find_parents(entity_type, &mut row).await?;

            // A snapshot leaves out where an address is, so it's open until what it belongs to is back. An
            // address alike elsewhere may have its slug by now, which says nothing about where it is...
            if entity_type == EntityType::Ip {
                let slug = row["slug"].as_str().unwrap_or_default();

                if db::table("ips").filter(col("slug").eq(slug)).exists().await? {
                    let address = row["address"].as_str().unwrap_or_default();
                    row["slug"] = EntityType::Ip.unique_slug(address).await?.into();
                }
            }

            if !insert_entity(entity_type, row).await? {
                invalid!(restoration => lang::get!("Something else already uses this name, so it can't be restored."));
            }
        }

        for row in self.relations {
            if exists(&row, "from_type", "from_id").await? && exists(&row, "to_type", "to_id").await? {
                let relation: Relation = serde_json::from_value(row.clone())?;

                if relation.rel_type == RelationType::RunsOn {
                    refuse_loop(relation.from_key(), relation.to_key(), &back).await?;
                }

                insert::<Relation>(row).await?;
            }
        }

        for meta in self.field_meta {
            insert::<FieldMeta>(meta).await?;
        }

        for attachment in self.policy_attachments {
            let policy = EntityType::Policy.key(attachment["policy_id"].as_u64().unwrap_or_default());

            if policy.exists().await? && exists(&attachment, "target_type", "target_id").await? {
                insert::<PolicyAttachment>(attachment).await?;
            }
        }

        for detached in &self.detached {
            detached.attach().await?;
        }

        Ok(())
    }
}

impl Detached {
    async fn attach(&self) -> laravel::Result<()> {
        let children = self.parent.0.children();

        let Some(child) = children
            .iter()
            .find(|child| child.entity_type == self.child.0 && child.foreign_key == self.foreign_key)
        else {
            return Ok(());
        };

        db::table(child.entity_type.table())
            .filter(col("id").eq(self.child.1))
            .filter(col(child.foreign_key).is_null())
            .update(Values::new().set(child.foreign_key, self.parent.1))
            .await?;

        Ok(())
    }
}

/// Makes sure that the parents of a deleted row still exist, or detaches it from the ones it can do
/// without.
async fn find_parents(entity_type: EntityType, row: &mut Value) -> laravel::Result<()> {
    for parent in EntityType::all() {
        for child in parent.children() {
            if child.entity_type != entity_type {
                continue;
            }

            let Some(id) = row[child.foreign_key].as_u64() else {
                continue;
            };

            if parent.key(id).exists().await? {
                continue;
            }

            if child.on_delete != OnDelete::Detach {
                invalid!(restoration => lang::get!(
                    "The :parent it belongs to was deleted too. Restore that first.",
                    parent = parent.label()
                ));
            }

            row[child.foreign_key] = Value::Null;
        }
    }

    Ok(())
}

async fn exists(row: &Value, entity_type: &str, id: &str) -> laravel::Result<bool> {
    let entity_type: EntityType = serde_json::from_value(row[entity_type].clone())?;

    entity_type.key(row[id].as_u64().unwrap_or_default()).exists().await
}

macro_rules! insert_entity {
    ($($model:ident: $list:ident),* $(,)?) => {
        async fn insert_entity(entity_type: EntityType, row: Value) -> laravel::Result<bool> {
            match entity_type {
                $(EntityType::$model => insert::<$model>(row).await),*
            }
        }
    };
}

for_each_entity!(insert_entity);

/// What pages and diffs leave out of a row, which a snapshot keeps beside it: when the row was made, and
/// the account or server connection that made a link. Snapshots of the earlier version have none of it.
#[derive(Deserialize)]
struct Unseen {
    created_at: Option<Timestamp>,
    account_id: Option<u64>,
    connection_id: Option<u64>,
}

/// Inserts a row as it was, including its ID, and tells whether nothing was in the way.
async fn insert<M: Model + DeserializeOwned>(row: Value) -> laravel::Result<bool> {
    let unseen: Unseen = serde_json::from_value(row.clone())?;
    let model: M = serde_json::from_value(row)?;
    let values = M::META
        .columns
        .iter()
        .fold(Values::new(), |values, column| match column.name {
            "created_at" => values.set(column.name, unseen.created_at),
            "account_id" => values.set(column.name, unseen.account_id),
            "connection_id" => values.set(column.name, unseen.connection_id),
            name => values.set(name, (column.value)(&model)),
        });

    Ok(db::table(M::META.table).insert_or_ignore(values).await? > 0)
}
