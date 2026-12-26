use laravel::db::{self, Values, col};
use laravel::lang;
use laravel::model::{Model, update};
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
                snapshot.entities.push((entity.entity_type, row.clone()));
            }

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
                snapshot.relations.push(serde_json::to_value(relation)?);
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

    pub fn count(&self, entity_type: EntityType) -> usize {
        self.entities.iter().filter(|(other, _)| *other == entity_type).count()
    }

    pub async fn restore(self) -> laravel::Result<()> {
        let mut addresses = Vec::new();

        for (entity_type, mut row) in self.entities {
            find_parents(entity_type, &mut row).await?;

            // Its client follows from its project, which comes back below...
            if entity_type == EntityType::Ip {
                let address = row["address"].as_str().unwrap_or_default();
                let (network, client) = address_scope(address, row["network_id"].as_u64(), None);
                row["network_scope"] = network.into();
                row["client_scope"] = client.into();
                addresses.extend(row["id"].as_u64());
            }

            if !insert_entity(entity_type, row).await? {
                invalid!(restoration => lang::get!("Something else already uses this name, so it can't be restored."));
            }
        }

        for row in self.relations {
            if exists(&row, "from_type", "from_id").await? && exists(&row, "to_type", "to_id").await? {
                let relation: Relation = serde_json::from_value(row.clone())?;

                if relation.rel_type == RelationType::RunsOn {
                    refuse_loop(relation.from_key(), relation.to_key()).await?;
                }
                if relation.rel_type == RelationType::BelongsToProject && relation.from_type == EntityType::Ip {
                    addresses.push(relation.from_id);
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

        for id in addresses {
            Ip::rescope(id, None, "restoration").await?;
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

        // Through the model, which makes an address unique in its network again...
        if child.entity_type == EntityType::Ip {
            let detached = Ip::query().filter(Ip::id.eq(self.child.1) & Ip::network_id.is_null());

            if let Some(mut ip) = detached.first().await? {
                update!(ip {
                    network_id: self.parent.1
                })
                .await?;
            }

            return Ok(());
        }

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

/// Inserts a row as it was, including its ID, and tells whether nothing was in the way.
async fn insert<M: Model + DeserializeOwned>(row: Value) -> laravel::Result<bool> {
    let model: M = serde_json::from_value(row)?;
    let values = M::META.columns.iter().fold(Values::new(), |values, column| {
        values.set(column.name, (column.value)(&model))
    });

    Ok(db::table(M::META.table).insert_or_ignore(values).await? > 0)
}
