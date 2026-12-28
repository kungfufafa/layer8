use laravel::console::{Console, Signal, command};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{lang, task};
use tokio::sync::watch;

use crate::actions::{
    back_up_self, begin_self_backup, copy_backup, copy_told, fail_copy, fail_self_backup, self_backup_destination,
};
use crate::models::{BACKUP_TIMEOUT_HOURS, BackupCopy, BackupDestination, BackupStatus, SelfBackup};
use crate::support::rclone::stored;

/// Back up Layer8's own database to a storage now. The backup doesn't hold APP_KEY, which the logins and
/// keys in it need, so keep APP_KEY somewhere else too.
#[command("db:backup")]
async fn back_up_database(
    /// The name of the storage, when it isn't the one of the schedule.
    #[arg(long)]
    storage: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    // Before anything begins, because Ctrl+C, SIGTERM, or the SIGHUP of a closed SSH session would otherwise end
    // the process at once, leaving the lock or the running backup for the next one to wait for...
    let stopping = trap_stop(console)?;
    let destination = match self_backup_destination(storage.as_deref()).await? {
        Ok(destination) => destination,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };

    let Some(backup) = begin_self_backup(destination.id).await? else {
        console.error(match SelfBackup::latest().await?.filter(SelfBackup::is_running) {
            Some(running) => lang::get!(
                "A backup of Layer8 has been running since :since. If it was stopped, the next one can start after :until.",
                since = utc(running.started_at),
                until = utc(running.started_at + BACKUP_TIMEOUT_HOURS.hours())
            ),
            None => lang::get!("Another backup of Layer8 is just starting. Try again in a minute."),
        });

        return Ok(1);
    };

    let running = backup.clone();
    let stopping_copy = stopping.clone();
    let finished = showing(console, lang::get!("Backing up Layer8's database..."), async move {
        let mut stopping = stopping;
        // A stop that came before the backup began starts nothing of it.
        task::select! {
            biased;
            _ = stopping.wait_for(|stopped| *stopped) => Ok(None),
            backup = Box::pin(back_up_self(backup)) => backup.map(Some),
        }
    })
    .await?;
    let Some((backup, copy)) = finished else {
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
        path = stored(&backup.path.unwrap_or_default(), backup.encryption_key_id.is_some())
    ));
    console.line(lang::get!(
        "It needs the APP_KEY whose fingerprint is :fingerprint, which isn't in it.",
        fingerprint = backup.key_fingerprint
    ));

    let Some(copy) = copy else {
        return Ok(0);
    };
    let second = BackupDestination::find_or_fail(copy.backup_destination_id).await?;
    let interrupted = copy.clone();
    let copying = lang::get!("Copying the backup to :storage...", storage = second.name.clone());
    let copied = showing(console, copying, async move {
        let mut stopping = stopping_copy;
        // The backup is done by now and stays so. Only the copy ends, as one whose worker stopped.
        task::select! {
            biased;
            _ = stopping.wait_for(|stopped| *stopped) => Ok(None),
            copy = copy_backup(copy) => copy.map(Some),
        }
    })
    .await?;
    let (copy, code) = match copied {
        Some(copy) => (copy, 0),
        None => {
            fail_copy(interrupted.clone(), &laravel::Error::msg("db:backup was stopped")).await?;

            (BackupCopy::find_or_fail(interrupted.id).await?, 130)
        }
    };

    match copy_told(&copy, &second.name) {
        Ok(told) => console.info(told),
        Err(trouble) => console.warn(trouble),
    }

    Ok(code)
}

/// Shows what runs with a spinner on a terminal. Anywhere else the line is written once, because a spinner
/// writes it again when it ends.
async fn showing<T>(
    console: &mut Console,
    label: String,
    work: impl Future<Output = laravel::Result<T>> + Send,
) -> laravel::Result<T> {
    if console.is_interactive() {
        return console.spin(label, move || work).await;
    }

    console.step(label);
    work.await
}

fn utc(time: Timestamp) -> String {
    time.format("%Y-%m-%d %H:%M UTC").to_string()
}

#[cfg(unix)]
const STOPS: [Signal; 3] = [Signal::Interrupt, Signal::Terminate, Signal::Hangup];
#[cfg(not(unix))]
const STOPS: [Signal; 1] = [Signal::Interrupt];

fn trap_stop(console: &Console) -> std::io::Result<watch::Receiver<bool>> {
    let (stop, stopping) = watch::channel(false);
    console.trap(STOPS, move |_| {
        stop.send_replace(true);
    })?;

    Ok(stopping)
}
