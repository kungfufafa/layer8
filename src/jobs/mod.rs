use laravel::queue::{Queueable, job};

use crate::actions::{back_up, check_destination, evaluate, fail_backup, fail_evaluation, fail_test, test_backup};
use crate::models::{BACKUP_TIMEOUT_HOURS, Backup, BackupDestination, Evaluation};

/// Copies every database of a plan.
#[derive(Queueable)]
pub struct BackUp {
    pub backup: Backup,
}

/// Restores a backup into a temporary database, to know that it can be relied on.
#[derive(Queueable)]
pub struct TestBackup {
    pub backup: Backup,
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

#[job(timeout = 12.hours())]
impl TestBackup {
    async fn handle(self) -> laravel::Result<()> {
        test_backup(self.backup).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_test(self.backup, error).await
    }
}

/// Tries a place for backups again, and asks how much space it has left.
#[derive(Queueable)]
pub struct CheckStorage {
    pub destination: BackupDestination,
}

// A place that answers slowly shouldn't be tried again while it's still being tried...
#[job(unique_for = 1.hours(), timeout = 30.minutes())]
impl CheckStorage {
    fn unique_id(&self) -> u64 {
        self.destination.id
    }

    async fn handle(mut self) -> laravel::Result<()> {
        check_destination(&mut self.destination).await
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
