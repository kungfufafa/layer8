use laravel::db;

use crate::graph::{Graph, diff};
use crate::models::{Change, ChangeAction, EntityKey};

/// Makes changes to an entity and records the fields that they changed, or nothing when they
/// changed none. The summary gets the entity's name from before and after.
pub async fn record_edit(
    entity: EntityKey,
    action: ChangeAction,
    changes: impl Future<Output = laravel::Result<()>>,
    summary: impl FnOnce(&str, &str) -> String,
) -> laravel::Result<Option<Change>> {
    Box::pin(db::transaction(async |_| {
        let before = Graph::load().await?;
        Box::pin(changes).await?;
        let after = Graph::load().await?;
        let diff = diff(&before, &after, entity);

        if diff.is_empty() {
            return Ok(None);
        }

        let summary = summary(&before.label(entity), &after.label(entity));

        Change::record_diff(entity, action, summary, diff).await.map(Some)
    }))
    .await
}
