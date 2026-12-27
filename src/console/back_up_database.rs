use laravel::console::{Console, command};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{lang, task};

use crate::actions::{back_up_self, begin_self_backup, fail_self_backup, self_backup_destination};
use crate::models::{BACKUP_TIMEOUT_HOURS, BackupStatus, SelfBackup};

/// Back up Layer8's own database to a storage now. The backup doesn't hold APP_KEY, which the logins and
/// keys in it need, so keep APP_KEY somewhere else too.
#[command("db:backup")]
async fn back_up_database(
    /// The name of the storage, when it isn't the one of the schedule.
    #[arg(long)]
    storage: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let destination = match self_backup_destination(storage.as_deref()).await? {
        Ok(destination) => destination,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };

    let Some(backup) = begin_self_backup(destination.id).await? else {
        console.error(match SelfBackup::latest().await? {
            Some(running) => lang::get!(
                "A backup of Layer8 has been running since :since. If it was stopped, the next one can start after :until.",
                since = utc(running.started_at),
                until = utc(running.started_at + BACKUP_TIMEOUT_HOURS.hours())
            ),
            None => lang::get!("A backup of Layer8 is running already."),
        });

        return Ok(1);
    };

    // Ctrl+C or SIGTERM would leave the backup running, and the next one waiting for it for hours...
    let shutdown = console.trap_shutdown()?;
    let running = backup.clone();
    let finished = console
        .spin(lang::get!("Backing up Layer8's database..."), async move || {
            // A stop that came before the backup began starts nothing of it.
            task::select! {
                biased;
                _ = shutdown.wait() => Ok(None),
                backup = back_up_self(backup) => backup.map(Some),
            }
        })
        .await?;
    let Some(backup) = finished else {
        fail_self_backup(running, &laravel::Error::msg("db:backup was stopped")).await?;
        console.error(lang::get!(
            "The backup failed: :reason",
            reason = lang::get!("It was interrupted before it was finished.")
        ));

        return Ok(130);
    };

    if backup.status != BackupStatus::Succeeded {
        let failure = backup.failure.unwrap_or_default();
        console.error(lang::get!("The backup failed: :reason", reason = failure));

        return Ok(1);
    }

    console.info(lang::get!(
        "Layer8's database is kept at :storage as :path.",
        storage = destination.name,
        path = backup.path.unwrap_or_default()
    ));
    console.line(lang::get!(
        "It needs the APP_KEY whose fingerprint is :fingerprint, which isn't in it.",
        fingerprint = backup.key_fingerprint
    ));

    Ok(0)
}

fn utc(time: Timestamp) -> String {
    time.format("%Y-%m-%d %H:%M UTC").to_string()
}
