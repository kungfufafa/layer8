//! What the history keeps of a few items, read without the rest of the inventory.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;

use crate::graph::{Graph, diff};
use crate::models::{
    EntityKey, EntityType, FieldChange, FieldMeta, HopListener, Ip, Lifecycle, PolicyAttachment, Relation, RelationType,
};

/// The fields and the names of a few items. A save reads these instead of the whole inventory, because on SQLite
/// everyone else waits to save until it's done.
#[derive(Default)]
pub struct Excerpt(Graph);

impl Excerpt {
    /// Boxed, so that every caller keeps only a pointer to this large future on its stack.
    pub fn of(entities: &[EntityKey]) -> Pin<Box<dyn Future<Output = laravel::Result<Self>> + Send + '_>> {
        Box::pin(Self::read(entities))
    }

    pub fn label(&self, entity: EntityKey) -> String {
        self.0.label(entity)
    }

    /// The fields of an item that are different in `after`, as [`diff`] tells them.
    pub fn diff(&self, after: &Self, entity: EntityKey) -> Vec<FieldChange> {
        diff(&self.0, &after.0, entity)
    }

    async fn read(entities: &[EntityKey]) -> laravel::Result<Self> {
        let mut graph = Graph::default();
        let mut wanted: BTreeSet<EntityKey> = entities.iter().copied().collect();

        for (entity_type, ids) in by_type(&wanted) {
            graph.read_links(entity_type, &ids).await?;
        }
        for relation in &graph.relations {
            wanted.extend([relation.from_key(), relation.to_key()]);
        }
        wanted.extend(graph.attachments.iter().map(PolicyAttachment::target_key));

        let mut read = BTreeSet::new();
        while !wanted.is_empty() {
            graph.read_items(&by_type(&wanted)).await?;
            let named_by = graph.named_by(&wanted).await?;
            read.append(&mut wanted);
            wanted = named_by.difference(&read).copied().collect();
        }
        graph.connect();

        Ok(Self(graph))
    }
}

impl Graph {
    /// Adds what `fields` tells of items besides their rows.
    async fn read_links(&mut self, entity_type: EntityType, ids: &[u64]) -> laravel::Result<()> {
        let links = Relation::query().filter(Relation::lifecycle.eq(Lifecycle::Active));
        let from = Relation::from_type.eq(entity_type) & Relation::from_id.is_in(ids);
        let renews = Relation::rel_type.eq(RelationType::Covers)
            & Relation::to_type.eq(entity_type)
            & Relation::to_id.is_in(ids);
        self.relations.extend(match entity_type {
            EntityType::Domain => links.filter(from | renews).get().await?,
            _ => links.filter(from).get().await?,
        });
        self.field_meta.extend(
            FieldMeta::query()
                .filter(FieldMeta::entity_type.eq(entity_type) & FieldMeta::entity_id.is_in(ids))
                .get()
                .await?,
        );
        if entity_type == EntityType::Policy {
            self.attachments = PolicyAttachment::query()
                .filter(PolicyAttachment::policy_id.is_in(ids))
                .get()
                .await?;
        }

        Ok(())
    }

    /// What the labels of these items, which were read already, are built from.
    async fn named_by(&mut self, items: &BTreeSet<EntityKey>) -> laravel::Result<BTreeSet<EntityKey>> {
        let mut found = BTreeSet::new();

        for parent in EntityType::all() {
            for child in parent.children() {
                let parents = items
                    .iter()
                    .filter(|item| item.entity_type == child.entity_type)
                    .filter_map(|item| self.row(*item)?[child.foreign_key].as_u64());
                found.extend(parents.map(|id| parent.key(id)));
            }
        }

        // An address that is recorded twice is told apart by its network or client, and so is a port by its address...
        let of_type = |entity_type: EntityType| items.iter().filter(move |item| item.entity_type == entity_type);
        let ips: Vec<&Ip> = of_type(EntityType::Ip).filter_map(|item| self.find(item.id)).collect();
        if !ips.is_empty() {
            let projects = Relation::query()
                .filter(Relation::lifecycle.eq(Lifecycle::Active))
                .filter(Relation::rel_type.eq(RelationType::BelongsToProject))
                .filter(Relation::from_type.eq(EntityType::Ip) & Relation::from_id.is_in(ips.iter().map(|ip| ip.id)))
                .get()
                .await?;
            let alike = Ip::query()
                .filter(Ip::address.is_in(ips.iter().map(|ip| &ip.address)))
                .pluck(Ip::id)
                .await?;
            found.extend(projects.iter().map(Relation::to_key));
            found.extend(alike.into_iter().map(|id| EntityType::Ip.key(id)));
            self.relations.extend(projects);
        }
        let hops: Vec<u64> = of_type(EntityType::HopListener)
            .filter_map(|item| Some(self.find::<HopListener>(item.id)?.hop_id))
            .collect();
        if !hops.is_empty() {
            let beside = HopListener::query()
                .filter(HopListener::hop_id.is_in(hops))
                .pluck(HopListener::id)
                .await?;
            found.extend(beside.into_iter().map(|id| EntityType::HopListener.key(id)));
        }

        Ok(found)
    }
}

fn by_type(items: &BTreeSet<EntityKey>) -> BTreeMap<EntityType, Vec<u64>> {
    let mut ids: BTreeMap<EntityType, Vec<u64>> = BTreeMap::new();
    for item in items {
        ids.entry(item.entity_type).or_default().push(item.id);
    }

    ids
}
