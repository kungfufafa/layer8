use crate::jobs::CheckStorage;
use crate::models::BackupDestination;

/// Tries every place again on its own, so that a slow one doesn't hold up the others. A place that
/// waits for someone to log in has nothing to try yet.
pub async fn check_storages() -> laravel::Result<()> {
    let destinations = BackupDestination::query()
        .filter(BackupDestination::checked_at.is_not_null())
        .order_by(BackupDestination::id)
        .get()
        .await?;

    for destination in destinations {
        CheckStorage { destination }.dispatch().await?;
    }

    Ok(())
}
