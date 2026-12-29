use laravel::lang;
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{BACKUP_TIMEOUT_HOURS, Backup, SelfBackup};

/// How often a copy is tried before it counts as failed.
pub const COPY_TRIES: i64 = 3;

/// The second copy of a backup, at another storage than the first.
#[model]
pub struct BackupCopy {
    pub id: u64,
    /// The backup of a client's databases that is copied, or else `self_backup_id`.
    pub backup_id: Option<u64>,
    /// The backup of Layer8 itself that is copied.
    pub self_backup_id: Option<u64>,
    /// The plan of `backup_id`, which never changes.
    pub backup_plan_id: Option<u64>,
    /// Where it's copied to.
    pub backup_destination_id: u64,
    /// What it's encrypted with there, as of its latest try.
    pub encryption_key_id: Option<u64>,
    pub status: CopyStatus,
    #[default]
    pub tries: i64,
    /// Why the latest try failed, which a waiting copy keeps until the next one.
    pub failure: Option<String>,
    /// When a waiting copy is tried, or at once when `None`.
    pub retry_at: Option<Timestamp>,
    /// When the latest try started.
    pub started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum CopyStatus {
    Waiting,
    Running,
    Succeeded,
    /// Every try failed.
    Failed,
}

impl BackupCopy {
    pub async fn of_backup(backup: &Backup, backup_destination_id: u64) -> laravel::Result<Self> {
        create!(Self {
            backup_id: backup.id,
            backup_plan_id: backup.backup_plan_id,
            backup_destination_id,
            status: CopyStatus::Waiting,
            created_at: laravel::now().timestamp(),
        })
        .await
    }

    pub async fn of_self_backup(backup: &SelfBackup, backup_destination_id: u64) -> laravel::Result<Self> {
        create!(Self {
            self_backup_id: backup.id,
            backup_destination_id,
            status: CopyStatus::Waiting,
            created_at: laravel::now().timestamp(),
        })
        .await
    }

    /// The latest copy of every plan of a client's databases that is over.
    /// The copy of a backup that arrived, if there is one.
    pub async fn arrived_of(backup: &Backup) -> laravel::Result<Option<Self>> {
        Self::query()
            .filter(Self::backup_id.eq(backup.id))
            .filter(Self::status.eq(CopyStatus::Succeeded))
            .first()
            .await
    }

    pub async fn latest_finished() -> laravel::Result<Vec<Self>> {
        laravel::db::query!(
            "SELECT * FROM (
                 SELECT backup_copies.*, row_number() OVER (PARTITION BY backup_plan_id ORDER BY id DESC) AS nth
                 FROM backup_copies WHERE backup_plan_id IS NOT NULL AND status IN ('succeeded', 'failed')
             ) AS finished WHERE nth = 1"
        )
        .select_as()
        .await
    }

    /// The latest copy of Layer8's own backups that is over.
    pub async fn latest_finished_of_layer8() -> laravel::Result<Option<Self>> {
        Self::query()
            .filter(Self::self_backup_id.is_not_null())
            .filter(Self::status.is_in([CopyStatus::Succeeded, CopyStatus::Failed]))
            .latest(Self::id)
            .first()
            .await
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, CopyStatus::Waiting | CopyStatus::Running)
    }

    /// Tells only that it failed, for someone who wasn't given the storage that it goes to.
    pub fn hide_failure(&mut self) {
        if self.failure.is_some() {
            self.failure = Some(lang::get!("The copy failed. An admin can see why."));
        }
    }

    /// Whether its try has run for longer than its job may, so nothing works on it anymore.
    pub fn should_be_finished(&self) -> bool {
        self.status == CopyStatus::Running
            && self
                .started_at
                .is_some_and(|started_at| started_at < (laravel::now() - BACKUP_TIMEOUT_HOURS.hours()).timestamp())
    }
}
