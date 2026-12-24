use laravel::queue::{Queueable, job};

use crate::actions::{back_up, fail_backup, fail_test, test_backup};
use crate::models::Backup;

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

#[job(timeout = 12.hours())]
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
