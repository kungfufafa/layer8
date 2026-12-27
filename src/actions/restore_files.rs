use laravel::lang;
use laravel::model::{create, update};

use crate::actions::{Side, kept_at};
use crate::jobs::RestoreFiles;
use crate::models::{
    Backup, BackupFile, BackupStatus, ComputeNode, FileRestore, Heartbeat, Process, ServerConnection, SshKey,
};
use crate::sources::{archive_failure, as_root, unpack_script};
use crate::support::ssh::{Session, quote};

/// Starts unpacking a backup of files into a new folder on a server.
pub async fn start_file_restore(
    backup: &Backup,
    side: Side,
    server: &ComputeNode,
    folder: &str,
    user_id: u64,
) -> laravel::Result<()> {
    let restore = create!(FileRestore {
        backup_id: backup.id,
        from_copy: side == Side::Copy,
        compute_node_id: server.id,
        folder: folder,
        status: BackupStatus::Running,
        user_id: user_id,
        started_at: laravel::now().timestamp(),
    })
    .await?;

    RestoreFiles { restore }.dispatch().await?;

    Ok(())
}

/// Unpacks a backup of files into its new folder, and counts what that gave against what the backup counted.
pub async fn restore_files(restore: FileRestore) -> laravel::Result<()> {
    if restore.status != BackupStatus::Running {
        return Ok(());
    }

    let (entries, failure) = match unpack(&restore).await? {
        Ok(unpacked) => (Some(unpacked.count), unpacked.failure),
        Err(failure) => (None, Some(failure)),
    };

    finish(restore.id, entries, failure).await
}

/// Records that a restore didn't get to its end, such as when the computer was turned off.
pub async fn fail_restore(restore: FileRestore, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(restore = restore.id, %error, "a restore was interrupted");

    interrupt(restore).await
}

/// Ends the restores that nothing finishes anymore: they ran longer than their job may, or no worker runs.
pub async fn end_stale_restores() -> laravel::Result<()> {
    let is_worker_stopped = Process::stopped(&Heartbeat::query().get().await?).contains(&Process::Worker);
    let running = FileRestore::query()
        .filter(FileRestore::status.eq(BackupStatus::Running))
        .get()
        .await?;

    for restore in running {
        if restore.should_be_finished(is_worker_stopped) {
            interrupt(restore).await?;
        }
    }

    Ok(())
}

async fn interrupt(restore: FileRestore) -> laravel::Result<()> {
    let failure = lang::get!("It was interrupted before it was finished.");

    finish(restore.id, None, Some(failure)).await
}

struct Unpacked {
    count: u64,
    /// Why what was unpacked can't be relied on, although it's there.
    failure: Option<String>,
}

async fn unpack(restore: &FileRestore) -> laravel::Result<Result<Unpacked, String>> {
    let backup = Backup::find_or_fail(restore.backup_id).await?;
    let Some(BackupFile::Archive { path, entries, .. }) = backup.files.0.first() else {
        return Ok(Err(lang::get!("This backup holds no archive of files.")));
    };
    let server = ComputeNode::find_or_fail(restore.compute_node_id).await?;
    let connection = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .first()
        .await?;
    let Some(connection) = connection else {
        return Ok(Err(lang::get!(":name isn't connected over SSH.", name = server.name)));
    };
    let side = if restore.from_copy { Side::Copy } else { Side::First };
    let (mut destination, storage) = match kept_at(&backup, side).await? {
        Ok(kept) => kept,
        Err(failure) => return Ok(Err(failure)),
    };

    let private_key = SshKey::current().await?.decrypted()?;
    let session = Session::open(&connection.login(), &private_key)?;
    let script = as_root(&unpack_script(&restore.folder));
    let command = session.command(&format!("sh -c {}", quote(&script)));
    let unpacked = storage
        .send(path, command, |status, said| {
            archive_failure(status, said, &server.name)
        })
        .await;
    destination.keep_config(&storage).await?;

    let printed = match unpacked {
        Ok(printed) => printed,
        Err(failure) => return Ok(Err(failure)),
    };
    let Ok(count) = printed.trim().parse::<u64>() else {
        return Ok(Err(lang::get!("The archive couldn't be read.")));
    };
    let failure = (count != *entries).then(|| {
        lang::get!(
            ":count entries were unpacked, but the backup counted :counted.",
            count = count,
            counted = entries
        )
    });

    Ok(Ok(Unpacked { count, failure }))
}

/// Records how it ended, unless that was already recorded.
async fn finish(id: u64, entries: Option<u64>, failure: Option<String>) -> laravel::Result<()> {
    let Some(mut restore) = FileRestore::find(id).await? else {
        return Ok(());
    };
    if restore.status != BackupStatus::Running {
        return Ok(());
    }

    update!(restore {
        status: if failure.is_none() {
            BackupStatus::Succeeded
        } else {
            BackupStatus::Failed
        },
        entries: entries,
        failure: failure,
        finished_at: laravel::now().timestamp(),
    })
    .await
}
