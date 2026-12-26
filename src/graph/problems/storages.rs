use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{ProblemCode, Severity};
use crate::models::BackupDestination;

/// How long a storage fails every check before it counts as unreachable, so that a check or two that fail
/// for a moment don't cry wolf. Checks run every hour, so that's at least two in a row.
const UNREACHABLE_AFTER_HOURS: i64 = 3;

/// How much of its space a storage uses when it counts as nearly full.
const NEARLY_FULL_PERCENT: u64 = 90;

/// What is wrong with a storage. A storage isn't an item of the inventory, so this is apart from the
/// problems of items, and only admins see it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StorageProblem {
    pub code: ProblemCode,
    pub severity: Severity,
    pub backup_destination_id: u64,
    pub label: String,
    pub values: Map<String, Value>,
}

/// Storages that can't be reached anymore, or that are nearly full, as far as their latest checks tell.
pub async fn storage_problems() -> laravel::Result<Vec<StorageProblem>> {
    let storages = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;

    Ok(storages.iter().flat_map(problems_of).collect())
}

/// A storage can be both: one that stays away keeps the space it had, so that it isn't nearly full anew
/// when it comes back as full as it left.
fn problems_of(storage: &BackupDestination) -> impl Iterator<Item = StorageProblem> + '_ {
    let unreachable = unreachable_since(storage).map(|since| {
        (
            ProblemCode::StorageUnreachable,
            Severity::Error,
            json!({ "since": since, "reason": storage.failure }),
        )
    });
    let nearly_full = used_percent(storage).map(|used| {
        (
            ProblemCode::StorageNearlyFull,
            Severity::Warning,
            json!({
                "used_percent": used,
                "free": storage.free_bytes,
                "total": storage.total_bytes,
                "read_at": storage.usage_read_at,
            }),
        )
    });

    unreachable
        .into_iter()
        .chain(nearly_full)
        .map(|(code, severity, values)| StorageProblem {
            code,
            severity,
            backup_destination_id: storage.id,
            label: storage.name.clone(),
            values: values.as_object().cloned().unwrap_or_default(),
        })
}

fn unreachable_since(storage: &BackupDestination) -> Option<laravel::time::Timestamp> {
    let (since, checked_at) = (storage.failing_since?, storage.checked_at?);
    let hours = checked_at.duration_since(since).as_hours();

    (storage.failure.is_some() && hours >= UNREACHABLE_AFTER_HOURS).then_some(since)
}

/// The share in use, rounded down, as the storage told when it last worked. One that doesn't tell its total
/// can't be nearly full.
fn used_percent(storage: &BackupDestination) -> Option<u64> {
    let (free, total) = (u128::from(storage.free_bytes?), u128::from(storage.total_bytes?));
    let used = u64::try_from(total.checked_sub(free)? * 100 / total.max(1)).ok()?;

    (total > 0 && used >= NEARLY_FULL_PERCENT).then_some(used)
}
