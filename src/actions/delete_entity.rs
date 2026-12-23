use std::collections::BTreeMap;

use laravel::db::{self, col};
use laravel::lang;
use laravel::model::update;
use laravel::validation::invalid;

use crate::actions::snapshot::Snapshot;
use crate::graph::Graph;
use crate::models::{
    Change, ChangeAction, EntityKey, EntityType, FieldMeta, OnDelete, PolicyAttachment, Relation, RelationType,
    ServiceKind, Subscription,
};

/// Deletes an entity with everything that can't exist without it. Unless `force` is set, an entity
/// that is still in use is kept and the error lists what uses it.
pub async fn delete_entity(entity: impl Into<EntityKey>, force: bool) -> laravel::Result<Change> {
    let entity = entity.into();

    db::transaction(async |_| {
        let graph = Graph::load().await?;
        let name = graph.label(entity);
        reject_if_in_use(&graph, entity, force)?;

        let mut entities = vec![entity];
        entities.extend(dependents(&graph, entity));
        let snapshot = Snapshot::take(&graph, &entities)?;

        for &entity in entities.iter().rev() {
            unlink(entity).await?;

            db::table(entity.entity_type.table())
                .filter(col("id").eq(entity.id))
                .delete()
                .await?;
        }

        for &dependent in &entities[1..] {
            let summary = lang::get!(
                ":name was deleted along with :parent.",
                name = graph.label(dependent),
                parent = name
            );
            Change::record(dependent, ChangeAction::Delete, summary).await?;
        }

        let summary = lang::get!(":name was deleted.", name = name);
        let mut change = Change::record(entity, ChangeAction::Delete, summary).await?;
        update!(change {
            snapshot: serde_json::to_value(snapshot)?
        })
        .await?;

        Ok(change)
    })
    .await
}

fn reject_if_in_use(graph: &Graph, entity: EntityKey, force: bool) -> laravel::Result<()> {
    let restricted: Vec<_> = entity
        .entity_type
        .children()
        .into_iter()
        .filter(|child| child.on_delete == OnDelete::Restrict)
        .map(|child| child.foreign_key)
        .collect();

    let blocking = usage(graph, entity, |via| restricted.contains(&via));

    if !blocking.is_empty() {
        invalid!(restricted => lang::get!("Still used by :usage. Move or delete those first.", usage = blocking));
    }

    let usage = usage(graph, entity, |_| true);

    if !force && !usage.is_empty() {
        invalid!(usage => lang::get!("Still used by :usage.", usage = usage));
    }

    Ok(())
}

/// What points at an entity, such as "2 subdomains, 1 subscription".
fn usage(graph: &Graph, entity: EntityKey, matches: impl Fn(&str) -> bool) -> String {
    let mut counts: BTreeMap<EntityType, Vec<EntityKey>> = BTreeMap::new();

    for edge in graph.edges_to(entity).filter(|edge| matches(edge.via)) {
        let users = counts.entry(edge.from.entity_type).or_default();

        if !users.contains(&edge.from) {
            users.push(edge.from);
        }
    }

    counts
        .iter()
        .map(|(entity_type, users)| format!("{} {}", users.len(), entity_type.label()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Everything that is deleted along with an entity, at any depth.
fn dependents(graph: &Graph, entity: EntityKey) -> Vec<EntityKey> {
    let mut dependents = Vec::new();
    let mut parents = vec![entity];

    while let Some(parent) = parents.pop() {
        for child in parent.entity_type.children() {
            if child.on_delete == OnDelete::Cascade {
                let children = graph.edges_to(parent).filter(|edge| edge.via == child.foreign_key);

                for edge in children {
                    parents.push(edge.from);
                    dependents.push(edge.from);
                }
            }
        }
    }

    if entity.entity_type == EntityType::Domain {
        let own_subscriptions = graph
            .subscriptions_covering(entity)
            .filter(|subscription: &&Subscription| {
                subscription.service_kind == ServiceKind::Domain
                    && graph.related(*subscription, RelationType::Covers).count() == 1
            });

        dependents.extend(own_subscriptions.map(EntityKey::from));
    }

    dependents
}

async fn unlink(entity: EntityKey) -> laravel::Result<()> {
    let is_from = Relation::from_type.eq(entity.entity_type) & Relation::from_id.eq(entity.id);
    let is_to = Relation::to_type.eq(entity.entity_type) & Relation::to_id.eq(entity.id);
    Relation::query().filter(is_from | is_to).delete().await?;

    FieldMeta::query()
        .filter(FieldMeta::entity_type.eq(entity.entity_type) & FieldMeta::entity_id.eq(entity.id))
        .delete()
        .await?;

    PolicyAttachment::query()
        .filter(PolicyAttachment::target_type.eq(entity.entity_type) & PolicyAttachment::target_id.eq(entity.id))
        .delete()
        .await?;

    Ok(())
}
