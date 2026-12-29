use laravel::crypt;
use laravel::db::Json;
use laravel::lang;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Clearance, Role};

/// How often a copy whose worker stopped is started again before it counts as failed.
pub const TRANSFER_TRIES: i32 = 3;

/// How long a running copy may go without writing how far it is before its worker counts as gone.
pub const TRANSFER_SILENCE_SECONDS: i64 = 120;

/// How many of the files that didn't come along are named. The rest are counted.
pub const LEFT_OUT_NAMED: usize = 50;

/// A copy of a file or folder from one storage to another, which someone asked for.
#[model]
pub struct StorageTransfer {
    pub id: u64,
    /// Who asked for it, whose rights it runs with.
    pub user_id: Option<u64>,
    /// `None` once that storage was removed.
    pub source_destination_id: Option<u64>,
    pub target_destination_id: Option<u64>,
    /// The names of the storages when it was asked for, for the history once they're gone.
    pub source_name: String,
    pub target_name: String,
    /// The file or folder that is copied, below where its storage is looked through.
    pub source_path: String,
    /// The folder that it's copied into.
    pub target_folder: String,
    #[default]
    pub is_folder: bool,
    /// Whether files that are at the target already are replaced, instead of skipped.
    #[default]
    pub replaces: bool,
    pub status: TransferStatus,
    /// The tries so far, counted when one starts, so that a try that a dead worker cut off counts too.
    #[default]
    pub tries: i32,
    /// When someone asked a running copy to stop, which its worker sees within seconds.
    pub cancel_requested_at: Option<Timestamp>,
    #[default]
    pub bytes_done: u64,
    /// What is to be copied, without what is skipped, as far as the sizes are known.
    pub bytes_total: Option<u64>,
    #[default]
    pub files_done: u64,
    pub files_total: Option<u64>,
    /// The files that were at the target already, and stayed.
    #[default]
    pub files_skipped: u64,
    /// Bytes a second, as of the latest beat.
    #[default]
    pub speed: u64,
    pub failure_code: Option<TransferFailure>,
    /// What went wrong in the words of `rclone`, encrypted, because a storage may name a host or a login in it.
    /// Only admins read it.
    #[serde(skip)]
    pub failure: Option<String>,
    pub left_out: Json<Vec<LeftOut>>,
    /// All the files that didn't come along, also those past the named ones.
    #[default]
    pub left_out_count: u64,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    /// When its worker last wrote how far it is.
    pub beat_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Waiting,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

/// Why a copy didn't end well, in words that tell no more than the person may know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TransferFailure {
    /// One of the storages was removed.
    StorageRemoved,
    /// The person who asked lost a storage, or was removed.
    AccessTaken,
    /// One of the storages became one for backups only.
    BackupsOnly,
    /// Backups are now kept in part of what it copies, or where it lands.
    BecameBackups,
    /// What was copied isn't there anymore.
    SourceGone,
    /// The target has no room left.
    TargetFull,
    /// A storage couldn't be reached, or refused the login.
    Unreachable,
    /// Its worker stopped too often before it was done.
    Interrupted,
    Failed,
}

/// A file that didn't come along, by its path below the copied folder, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub path: String,
    pub reason: LeftOutReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOutReason {
    /// It would land among backups at the target, or be taken for one by its name.
    Backups,
    /// Its name can't be written down for `rclone`, such as one with a line break.
    Name,
    /// Another file has the same name in the same folder, as Google Drive allows.
    Duplicate,
    /// It was gone from the source by the time it was copied.
    Gone,
    /// The target refused it, or it failed by itself.
    Refused,
}

impl StorageTransfer {
    pub fn is_busy(&self) -> bool {
        matches!(self.status, TransferStatus::Waiting | TransferStatus::Running)
    }

    pub fn may_be_retried(&self) -> bool {
        matches!(self.status, TransferStatus::Failed | TransferStatus::Cancelled)
    }

    /// Whether someone sees this copy: an admin always, and anyone else one they asked for, while they may still
    /// look at both storages.
    pub fn is_seen_by(&self, access: &Clearance, user_id: u64) -> bool {
        let may_view = |id: Option<u64>| id.is_some_and(|id| access.may_view_storage(id));

        access.role == Role::Admin
            || (self.user_id == Some(user_id)
                && may_view(self.source_destination_id)
                && may_view(self.target_destination_id))
    }

    /// Whether its worker went without a word for so long that it's gone.
    pub fn is_silent(&self) -> bool {
        let silent_since = (laravel::now() - TRANSFER_SILENCE_SECONDS.seconds()).timestamp();

        self.status == TransferStatus::Running
            && self.beat_at.or(self.started_at).is_none_or(|beat| beat < silent_since)
    }

    /// What went wrong as `rclone` said it, for an admin.
    pub fn told_failure(&self) -> Option<String> {
        self.failure
            .as_deref()
            .and_then(|failure| crypt::decrypt_string(failure).ok())
    }
}

impl LeftOutReason {
    /// Why a file didn't come along. Only an admin learns that backups are where it would land.
    pub fn sentence(self, is_admin: bool) -> String {
        match self {
            Self::Backups if is_admin => lang::get!("Backups are kept where it would land, or it's named like one."),
            Self::Backups => lang::get!("It can't be put there."),
            Self::Name => lang::get!("Its name can't be copied."),
            Self::Duplicate => lang::get!("Another file in its folder has the same name."),
            Self::Gone => lang::get!("It was gone by the time it was copied."),
            Self::Refused => lang::get!("It couldn't be copied there."),
        }
    }
}

impl TransferFailure {
    /// What someone reads of it. Only an admin learns that backups are kept somewhere.
    pub fn sentence(self, is_admin: bool) -> String {
        match self {
            Self::StorageRemoved => lang::get!("One of the storages was removed."),
            Self::AccessTaken => lang::get!("You no longer have access to one of the storages."),
            Self::BackupsOnly => lang::get!("One of the storages now only keeps backups."),
            Self::BecameBackups if is_admin => {
                lang::get!("Backups are now kept in part of what is copied, or where it lands.")
            }
            Self::BecameBackups => lang::get!("Part of the copy is no longer open to you."),
            Self::SourceGone => lang::get!("What was copied isn't there anymore."),
            Self::TargetFull => lang::get!("There's no space left at the target."),
            Self::Unreachable => lang::get!("A storage couldn't be reached. Ask an admin to check it."),
            Self::Interrupted => lang::get!("The copy was interrupted too often."),
            Self::Failed => lang::get!("The copy stopped. An admin can see why."),
        }
    }
}
