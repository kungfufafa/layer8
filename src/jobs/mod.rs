use laravel::queue::{Queueable, job};

use crate::actions::{
    back_up, back_up_self, evaluate, fail_backup, fail_evaluation, fail_self_backup, fail_test, test_backup,
};
use crate::models::{BACKUP_TIMEOUT_HOURS, Backup, Evaluation, SelfBackup};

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

#[job(timeout = BACKUP_TIMEOUT_HOURS.hours())]
impl BackUpLayer8 {
    async fn handle(self) -> laravel::Result<()> {
        back_up_self(self.backup).await.map(drop)
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        fail_self_backup(self.backup, error).await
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
