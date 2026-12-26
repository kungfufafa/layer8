use laravel::model::update;
use laravel::validation::invalid;
use laravel::{db, lang};

use crate::graph::Graph;
use crate::models::{Change, ChangeAction, EntityKey, Relation};

/// Records that someone made sure that entities, and links between them, are still recorded right,
/// and returns what that recorded.
pub async fn mark_checked(entities: &[EntityKey], relations: &[u64]) -> laravel::Result<Vec<Change>> {
    db::transaction(async |_| {
        let graph = Graph::load().await?;
        let mut checks = Vec::new();

        for &entity in entities {
            if graph.row(entity).is_none() {
                invalid!(items => lang::get!("One of these items no longer exists."));
            }

            let summary = lang::get!(":name was checked.", name = graph.label(entity));
            checks.push(Change::record(entity, ChangeAction::Verify, summary).await?);
        }

        for &id in relations {
            let Some(relation) = graph.relations.iter().find(|relation| relation.id == id) else {
                invalid!(relations => lang::get!("One of these items no longer exists."));
            };
            let (from, to) = (graph.label(relation.from_key()), graph.label(relation.to_key()));

            update!(Relation::query().filter(Relation::id.eq(id)) {
                last_verified: laravel::now().date()
            })
            .await?;

            let summary = lang::get!("The link from :from to :to was checked.", from = from, to = to);
            let name = format!("{from} → {to}");
            checks.push(Change::record_link(relation, name, ChangeAction::Verify, summary).await?);
        }

        Ok(checks)
    })
    .await
}
