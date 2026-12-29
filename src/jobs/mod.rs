use laravel::queue::{Queueable, job};

use crate::actions::Side;
use crate::actions::{
    back_up, back_up_self, check_destination, copy_backup, copy_files, deliver_due, evaluate, fail_backup, fail_copy,
    fail_evaluation, fail_restore, fail_self_backup, fail_test, fail_transfer, finish_rclone_installation,
    restore_files, start_copy, stop_rclone_installation, test_backup,
};
use crate::models::{
    BACKUP_TIMEOUT_HOURS, Backup, BackupCopy, BackupDestination, Evaluation, FileRestore, NotificationChannel,
    SelfBackup, StorageTransfer,
};

/// Copies every database of a plan.
#[derive(Queueable)]
pub struct BackUp {
    pub backup: Backup,
}

/// Copies Layer8's own database to a storage.
#[derive(Queueable)]
pub struct BackUpLayer8 {
    pub backup: SelfBackup,
}

/// Copies a backup to a second storage, which is tried again later when it fails.
#[derive(Queueable)]
pub struct CopyBackup {
    pub copy: BackupCopy,
}

/// Restores a backup into a temporary database, to know that it can be relied on.
#[derive(Queueable)]
pub struct TestBackup {
    pub backup: Backup,
    /// Older jobs in the queue don't say, and read the backup's own storage.
    #[serde(default)]
    pub side: Side,
}

#[job(timeout = BACKUP_TIMEOUT_HOURS.hours())]
impl BackUp {
    async fn handle(self) -> laravel::Result<()> {
        back_up(self.backup).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_backup(self.backup, error).await
    }
}

#[job(timeout = BACKUP_TIMEOUT_HOURS.hours())]
impl BackUpLayer8 {
    async fn handle(self) -> laravel::Result<()> {
        let (_, copy) = back_up_self(self.backup).await?;

        match copy {
            Some(copy) => start_copy(copy).await,
            None => Ok(()),
        }
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_self_backup(self.backup, error).await
    }
}

// The lock outlasts the job, so that a copy that waits in the queue isn't queued again meanwhile...
#[job(unique_for = (BACKUP_TIMEOUT_HOURS + 1).hours(), timeout = BACKUP_TIMEOUT_HOURS.hours())]
impl CopyBackup {
    fn unique_id(&self) -> u64 {
        self.copy.id
    }

    async fn handle(self) -> laravel::Result<()> {
        copy_backup(self.copy).await.map(drop)
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_copy(self.copy, error).await
    }
}

/// Copies files from one storage to another, on a queue of its own, so that a large copy never holds up a backup.
#[derive(Queueable)]
pub struct CopyFiles {
    pub transfer: StorageTransfer,
}

#[job(queue = "copies", unique_for = 25.hours(), timeout = 24.hours())]
impl CopyFiles {
    fn unique_id(&self) -> u64 {
        self.transfer.id
    }

    async fn handle(self) -> laravel::Result<()> {
        copy_files(self.transfer).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_transfer(self.transfer, error).await
    }
}

#[job(timeout = 12.hours())]
impl TestBackup {
    async fn handle(self) -> laravel::Result<()> {
        test_backup(self.backup, self.side).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_test(self.backup, error).await
    }
}

/// Unpacks a backup of files into a new folder on a server.
#[derive(Queueable)]
pub struct RestoreFiles {
    pub restore: FileRestore,
}

#[job(timeout = BACKUP_TIMEOUT_HOURS.hours())]
impl RestoreFiles {
    async fn handle(self) -> laravel::Result<()> {
        restore_files(self.restore).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_restore(self.restore, error).await
    }
}

/// Tries a place for backups again, and asks how much space it has left.
#[derive(Queueable)]
pub struct CheckStorage {
    pub destination: BackupDestination,
}

#[job(unique_for = 1.hours(), timeout = 5.minutes())]
impl CheckStorage {
    fn unique_id(&self) -> u64 {
        self.destination.id
    }

    async fn handle(mut self) -> laravel::Result<()> {
        check_destination(&mut self.destination).await?;

        Ok(())
    }
}

/// Sends what is due for one channel, so that a slow or failing channel holds up nobody else.
#[derive(Queueable)]
pub struct DeliverAlerts {
    pub channel: NotificationChannel,
}

#[job(timeout = 5.minutes())]
impl DeliverAlerts {
    async fn handle(self) -> laravel::Result<()> {
        deliver_due(&self.channel).await
    }
}

/// Downloads and installs `rclone`, which takes longer than a request may.
#[derive(Queueable)]
pub struct InstallRclone;

#[job(unique_for = 15.minutes(), timeout = 15.minutes())]
impl InstallRclone {
    async fn handle(self) -> laravel::Result<()> {
        finish_rclone_installation().await
    }

    async fn failed(self, _: &laravel::Error) -> laravel::Result<()> {
        stop_rclone_installation().await
    }
}

/// Lets an AI look at the whole inventory, which can take minutes.
#[derive(Queueable)]
pub struct EvaluateInventory {
    pub evaluation: Evaluation,
}

#[job(timeout = 40.minutes())]
impl EvaluateInventory {
    async fn handle(self) -> laravel::Result<()> {
        evaluate(self.evaluation).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_evaluation(self.evaluation, error).await
    }
}
