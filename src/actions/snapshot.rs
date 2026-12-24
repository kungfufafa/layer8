use laravel::db::{AssertSqlSafe, Transaction};
use laravel::lang;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::graph::Graph;
use crate::models::{EntityKey, EntityType, OnDelete};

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

    pub async fn restore(self, tx: &mut Transaction<'_>) -> laravel::Result<()> {
        for (entity_type, mut row) in self.entities {
            find_parents(entity_type, &mut row).await?;

            if !insert(tx, entity_type.table(), &row).await? {
                invalid!(restoration => lang::get!("Something else already uses this name, so it can't be restored."));
            }
        }

        for relation in &self.relations {
            if exists(relation, "from_type", "from_id").await? && exists(relation, "to_type", "to_id").await? {
                insert(tx, "relations", relation).await?;
            }
        }

        for meta in &self.field_meta {
            insert(tx, "field_meta", meta).await?;
        }

        for attachment in &self.policy_attachments {
            let policy = EntityType::Policy.key(attachment["policy_id"].as_u64().unwrap_or_default());

            if policy.exists().await? && exists(attachment, "target_type", "target_id").await? {
                insert(tx, "policy_attachments", attachment).await?;
            }
        }

        for detached in &self.detached {
            detached.attach(tx).await?;
        }

        Ok(())
    }
}

impl Detached {
    async fn attach(&self, tx: &mut Transaction<'_>) -> laravel::Result<()> {
        let children = self.parent.0.children();

        let Some(child) = children
            .iter()
            .find(|child| child.entity_type == self.child.0 && child.foreign_key == self.foreign_key)
        else {
            return Ok(());
        };

        let (table, column) = (child.entity_type.table(), child.foreign_key);

        tx.query(AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = $1 WHERE id = $2 AND {column} IS NULL"
        )))
        .bind(self.parent.1)
        .bind(self.child.1)
        .update()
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

/// Inserts a row as it was, including its ID, and tells whether nothing was in the way.
async fn insert(tx: &mut Transaction<'_>, table: &'static str, row: &Value) -> laravel::Result<bool> {
    let inserted = tx
        .query(AssertSqlSafe(format!(
            "INSERT INTO {table} SELECT * FROM jsonb_populate_record(NULL::{table}, $1) ON CONFLICT DO NOTHING"
        )))
        .bind(row)
        .insert()
        .await?;

    Ok(inserted.rows_affected() > 0)
}
