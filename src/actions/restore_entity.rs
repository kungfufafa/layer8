use laravel::model::update;
use laravel::validation::invalid;
use laravel::{db, lang};

use crate::actions::snapshot::Snapshot;
use crate::graph::{Graph, ensure_within_access};
use crate::models::{Change, ChangeAction};

/// Undoes a deletion, with everything that was deleted or detached along with it.
pub async fn restore_entity(mut deletion: Change) -> laravel::Result<Change> {
    db::transaction(async |_| {
        let (Some(snapshot), Some(entity_type), None) =
            (deletion.snapshot.clone(), deletion.entity_type, deletion.restored_at)
        else {
            invalid!(restoration => lang::get!("This was already restored."));
        };
        let snapshot: Snapshot = serde_json::from_value(snapshot)?;
        let count = snapshot.count(entity_type);
        let touched = snapshot.touched();

        snapshot.restore().await?;
        update!(deletion {
            restored_at: laravel::now().timestamp()
        })
        .await?;
        let graph = Graph::load().await?;
        ensure_within_access(&graph, &touched)?;

        let Some(id) = deletion.entity_id else {
            let summary = lang::get!(":count items were restored.", count = count.to_string());

            return Change::record_many(entity_type, ChangeAction::Restore, summary).await;
        };
        let entity = entity_type.key(id);
        let name = graph.label(entity);

        Change::record(
            entity,
            ChangeAction::Restore,
            lang::get!(":name was restored.", name = name),
        )
        .await
    })
    .await
}
