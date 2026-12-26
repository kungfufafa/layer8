use laravel::db::Transaction;

use crate::models::Relation;

/// Links from before the upgrade don't say which sync made them, so they would go stale like the ones
/// that people made. The history of the items that they start at still tells.
pub async fn migrate(_tx: &mut Transaction<'_>) -> laravel::Result<()> {
    Relation::name_makers_from_history().await
}
