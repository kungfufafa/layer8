use laravel::lang;
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::models::{BACKUP_TIMEOUT_HOURS, BackupDestination, BackupStatus, Frequency, Timing};

/// When Layer8 backs up its own database, and where to. There is one at most.
#[model]
pub struct SelfBackupPlan {
    pub id: u64,
    pub backup_destination_id: u64,
    /// Where every backup that succeeded is copied to besides.
    pub copy_destination_id: Option<u64>,
    pub frequency: Frequency,
    /// The hour of the day in `timezone`.
    pub hour: i8,
    pub timezone: String,
    pub keep_days: i64,
}

/// One copy of Layer8's own database.
#[model]
pub struct SelfBackup {
    pub id: u64,
    pub backup_destination_id: u64,
    pub status: BackupStatus,
    /// Where it's kept, inside the folder of the destination.
    pub path: Option<String>,
    pub size: Option<u64>,
    /// Of the `APP_KEY` that the secrets in it are encrypted with, which isn't in it.
    pub key_fingerprint: String,
    pub failure: Option<String>,
    /// Made before a restore, by the Layer8 whose backup that was, which may still keep the file. So this
    /// one never deletes it.
    #[default]
    pub is_inherited: bool,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    /// What it's encrypted with, or `None` when it's kept as it is.
    pub encryption_key_id: Option<u64>,
}

impl SelfBackupPlan {
    pub async fn current() -> laravel::Result<Option<Self>> {
        Self::query().order_by(Self::id).first().await
    }

    pub fn is_due(&self, latest: Option<&SelfBackup>) -> laravel::Result<bool> {
        self.timing()
            .is_due(latest.map(|backup| (backup.status, backup.started_at)))
    }

    pub fn is_overdue(&self, finished: &SelfBackup, scheduled_since: Timestamp) -> laravel::Result<bool> {
        self.timing().is_overdue(finished.started_at, scheduled_since)
    }

    pub fn schedule(&self) -> String {
        self.timing().describe()
    }

    fn timing(&self) -> Timing<'_> {
        Timing {
            frequency: self.frequency,
            hour: self.hour,
            timezone: &self.timezone,
        }
    }
}

impl SelfBackup {
    pub async fn latest() -> laravel::Result<Option<Self>> {
        Self::query().latest(Self::started_at).latest(Self::id).first().await
    }

    /// The latest backup that is over.
    pub async fn latest_finished() -> laravel::Result<Option<Self>> {
        Self::query()
            .filter(Self::status.ne(BackupStatus::Running))
            .latest(Self::started_at)
            .latest(Self::id)
            .first()
            .await
    }

    /// Records that a backup begins, with what its storage encrypts new backups with now.
    pub async fn start(destination: &BackupDestination, key_fingerprint: &str) -> laravel::Result<Self> {
        create!(Self {
            backup_destination_id: destination.id,
            status: BackupStatus::Running,
            key_fingerprint,
            started_at: laravel::now().timestamp(),
            encryption_key_id: destination.encryption_key_id,
        })
        .await
    }

    /// Ends the backups that ran longer than their job may, which nothing finishes anymore, such as one of
    /// `db:backup` that was killed.
    pub async fn end_stale() -> laravel::Result<()> {
        Self::query()
            .filter(Self::status.eq(BackupStatus::Running))
            .filter(Self::started_at.lt(stale_before()))
            .update()
            .status(BackupStatus::Failed)
            .failure(lang::get!("It was interrupted before it was finished."))
            .finished_at(laravel::now().timestamp())
            .await?;

        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.status == BackupStatus::Running && !self.should_be_finished()
    }

    /// Whether it has been running for longer than its job may, so nothing works on it anymore.
    pub fn should_be_finished(&self) -> bool {
        self.started_at < stale_before()
    }
}

fn stale_before() -> Timestamp {
    (laravel::now() - BACKUP_TIMEOUT_HOURS.hours()).timestamp()
}
