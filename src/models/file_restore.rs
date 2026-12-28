use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::models::{BACKUP_TIMEOUT_HOURS, BackupStatus};

/// One time that a backup of files was unpacked into a new folder on a server.
#[model]
pub struct FileRestore {
    pub id: u64,
    pub backup_id: u64,
    /// Whether it was read from the second copy of the backup rather than from its own storage.
    #[default]
    pub from_copy: bool,
    /// The server that it was unpacked on.
    pub compute_node_id: u64,
    /// The folder that it was unpacked into, which didn't exist before.
    pub folder: String,
    pub status: BackupStatus,
    /// How many files, folders, and links were unpacked.
    pub entries: Option<u64>,
    pub failure: Option<String>,
    /// Who asked for it.
    pub user_id: Option<u64>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

impl FileRestore {
    /// Whether nothing works on it anymore: it has been running for longer than its job may, or no worker runs.
    pub fn should_be_finished(&self, is_worker_stopped: bool) -> bool {
        let is_too_long = self.started_at < (laravel::now() - BACKUP_TIMEOUT_HOURS.hours()).timestamp();

        self.status == BackupStatus::Running && (is_too_long || is_worker_stopped)
    }
}
