use laravel::db;

use crate::graph::{Excerpt, ensure_within_access};
use crate::models::{Change, ChangeAction, EntityKey};

/// Makes changes to an entity and records the fields that they changed, or nothing when they
/// changed none. The summary gets the entity's name from before and after. What someone with limits
/// changed has to stay within their access.
pub async fn record_edit(
    entity: EntityKey,
    action: ChangeAction,
    changes: impl Future<Output = laravel::Result<()>>,
    summary: impl FnOnce(&str, &str) -> String,
) -> laravel::Result<Option<Change>> {
    Box::pin(db::transaction(async |_| {
        let before = Excerpt::of(&[entity]).await?;
        Box::pin(changes).await?;
        let after = Excerpt::of(&[entity]).await?;
        ensure_within_access(&[entity]).await?;
        let diff = before.diff(&after, entity);

        if diff.is_empty() {
            return Ok(None);
        }

        let summary = summary(&before.label(entity), &after.label(entity));

        Change::record_diff(entity, action, summary, diff).await.map(Some)
    }))
    .await
}
