use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::start_due_self_backup;
use crate::http::inventory::toast;
use crate::models::{BackupDestination, Frequency, SelfBackupPlan};
use crate::rules::{ElsewhereThan, KnownTimezone};

#[laravel::input]
#[validate(authenticated)]
pub struct SelfScheduleInput {
    #[validate(exists(BackupDestination::id), label = "destination")]
    backup_destination_id: u64,
    #[validate(
        bail,
        exists(BackupDestination::id),
        different(backup_destination_id).message("The second storage has to differ from the first."),
        ElsewhereThan("backup_destination_id"),
        label = "second storage"
    )]
    copy_destination_id: Option<u64>,
    frequency: Frequency,
    #[validate(min_value(0), max_value(23), label = "hour")]
    hour: i8,
    #[validate(max_length(64), KnownTimezone)]
    timezone: String,
    #[validate(min_value(1), max_value(3650), label = "days")]
    keep_days: i64,
}

/// Sets when Layer8 backs itself up, with the first backup right away.
pub async fn update(Valid(input): Valid<SelfScheduleInput>) -> laravel::Result<Redirect> {
    if let Some(mut plan) = SelfBackupPlan::current().await? {
        update!(plan {
            backup_destination_id: input.backup_destination_id,
            copy_destination_id: input.copy_destination_id,
            frequency: input.frequency,
            hour: input.hour,
            timezone: input.timezone,
            keep_days: input.keep_days,
        })
        .await?;
    } else {
        create!(SelfBackupPlan {
            backup_destination_id: input.backup_destination_id,
            copy_destination_id: input.copy_destination_id,
            frequency: input.frequency,
            hour: input.hour,
            timezone: input.timezone,
            keep_days: input.keep_days,
        })
        .await?;
    }

    start_due_self_backup().await?;

    toast(&lang::get!("Layer8 is backed up on this schedule now."))
}

/// Stops the scheduled backups of Layer8. What's kept at the storage stays there.
pub async fn destroy() -> laravel::Result<Redirect> {
    SelfBackupPlan::query().delete().await?;

    toast(&lang::get!("Layer8 isn't backed up on a schedule anymore."))
}
