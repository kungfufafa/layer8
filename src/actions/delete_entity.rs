use std::collections::{BTreeMap, HashSet};

use laravel::db::{self, col};
use laravel::lang;
use laravel::model::{create, update};
use laravel::validation::invalid;

use crate::actions::snapshot::Snapshot;
use crate::graph::{DifferenceKind, Edge, Graph, unseen};
use crate::models::{
    Change, ChangeAction, EntityKey, EntityType, FieldMeta, IgnoredDifference, Ip, OnDelete, PolicyAttachment,
    Relation, RelationType, ServiceKind, Subscription,
};

/// Deletes an entity with everything that can't exist without it. Unless `force` is set, an entity
/// that is still in use is kept and the error lists what uses it.
pub async fn delete_entity(entity: impl Into<EntityKey>, force: bool) -> laravel::Result<Change> {
    let entity = entity.into();

    db::transaction(async |_| remove(&Graph::load().await?, &[entity], force).await).await
}

/// Deletes what a person picked from one kind of entity, all of it or nothing, and keeps the next
/// sync from adding it again.
pub async fn delete_entities(entity_type: EntityType, ids: &[u64], force: bool) -> laravel::Result<Change> {
    db::transaction(async |_| {
        let graph = Graph::load().await?;
        let entities: Vec<_> = ids
            .iter()
            .map(|&id| entity_type.key(id))
            .filter(|&entity| graph.row(entity).is_some())
            .collect();

        if entities.is_empty() {
            invalid!(ids => lang::get!("This was already deleted."));
        }

        let change = remove(&graph, &entities, force).await?;
        ignore_consequences(&graph).await?;

        Ok(change)
    })
    .await
}

async fn remove(graph: &Graph, entities: &[EntityKey], force: bool) -> laravel::Result<Change> {
    let users: Vec<EntityKey> = entities
        .iter()
        .flat_map(|&entity| graph.edges_to(entity).map(|edge| edge.from))
        .collect();
    reject_if_in_use(graph, entities, force, &unseen(users).await?)?;

    let dependents: Vec<_> = entities
        .iter()
        .flat_map(|&parent| {
            dependents(graph, parent)
                .into_iter()
                .map(move |dependent| (dependent, parent))
        })
        .collect();
    let mut removed = entities.to_vec();
    removed.extend(dependents.iter().map(|(dependent, _)| dependent));
    let snapshot = Snapshot::take(graph, &removed)?;
    let freed: Vec<u64> = removed
        .iter()
        .flat_map(|&entity| graph.edges_to(entity))
        .filter(|edge| edge.from.entity_type == EntityType::Ip)
        .map(|edge| edge.from.id)
        .collect();

    for &entity in removed.iter().rev() {
        unlink(entity).await?;

        db::table(entity.entity_type.table())
            .filter(col("id").eq(entity.id))
            .delete()
            .await?;
    }

    // What was in a deleted network or project, and an address that was where a deleted one was, may now be
    // somewhere else. A deletion never fails for it, so these stay open where another one already is...
    Box::pin(Ip::settle(col("id").is_in(&freed))).await?;

    for (dependent, parent) in dependents {
        let summary = lang::get!(
            ":name was deleted along with :parent.",
            name = graph.label(dependent),
            parent = graph.label(parent)
        );
        Change::record(dependent, ChangeAction::Delete, summary).await?;
    }

    let names = names(graph, entities);
    let mut change = if let [entity] = *entities {
        let summary = lang::get!(":name was deleted.", name = names);
        Change::record(entity, ChangeAction::Delete, summary).await?
    } else {
        let count = entities.len().to_string();
        let summary = lang::get!(":count items were deleted: :names.", count = count, names = names);
        Change::record_many(entities[0].entity_type, ChangeAction::Delete, summary).await?
    };
    update!(change {
        snapshot: serde_json::to_value(snapshot)?
    })
    .await?;

    Ok(change)
}

/// Ignores what the providers now report as missing, which the next sync would add again.
async fn ignore_consequences(before: &Graph) -> laravel::Result<()> {
    let known: HashSet<String> = before
        .compare()
        .differences
        .into_iter()
        .map(|difference| difference.key)
        .collect();

    for difference in Graph::load().await?.compare().differences {
        if difference.kind != DifferenceKind::Gone && !known.contains(&difference.key) {
            IgnoredDifference::first_or_create(
                IgnoredDifference::key.eq(&difference.key),
                create!(IgnoredDifference { .. }),
            )
            .await?;
        }
    }

    Ok(())
}

fn reject_if_in_use(
    graph: &Graph,
    entities: &[EntityKey],
    force: bool,
    unseen: &HashSet<EntityKey>,
) -> laravel::Result<()> {
    let restricts = |edge: &Edge| {
        edge.to
            .entity_type
            .children()
            .iter()
            .any(|child| child.on_delete == OnDelete::Restrict && edge.is_from(child))
    };
    let blocked: Vec<_> = entities
        .iter()
        .copied()
        .filter(|&entity| graph.edges_to(entity).any(restricts))
        .collect();

    if !blocked.is_empty() {
        let usage = usage(graph, &blocked, unseen, restricts);

        invalid!(restricted => if entities.len() == 1 {
            lang::get!("Still used by :usage. Move or delete those first.", usage = usage)
        } else {
            lang::get!(
                ":names can't be deleted yet, still used by :usage. Move or delete those first.",
                names = names(graph, &blocked),
                usage = usage
            )
        });
    }

    let usage = usage(graph, entities, unseen, |_| true);

    if !force && !usage.is_empty() {
        invalid!(usage => lang::get!("Still used by :usage.", usage = usage));
    }

    Ok(())
}

fn names(graph: &Graph, entities: &[EntityKey]) -> String {
    entities
        .iter()
        .map(|&entity| graph.label(entity))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What else points at the entities, such as "2 subdomains, 1 subscription". What the person doesn't
/// see is only told to be another client's.
fn usage(
    graph: &Graph,
    entities: &[EntityKey],
    unseen: &HashSet<EntityKey>,
    matches: impl Fn(&Edge) -> bool,
) -> String {
    let mut counts: BTreeMap<EntityType, HashSet<EntityKey>> = BTreeMap::new();
    let mut is_shared = false;

    for &entity in entities {
        for edge in graph.edges_to(entity).filter(|edge| matches(edge)) {
            if entities.contains(&edge.from) {
                continue;
            }
            match unseen.contains(&edge.from) {
                true => is_shared = true,
                false => {
                    counts.entry(edge.from.entity_type).or_default().insert(edge.from);
                }
            }
        }
    }

    counts
        .iter()
        .map(|(entity_type, users)| format!("{} {}", users.len(), entity_type.label()))
        .chain(is_shared.then(|| lang::get!("another client")))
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
                let children = graph.edges_to(parent).filter(|edge| edge.is_from(&child));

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
