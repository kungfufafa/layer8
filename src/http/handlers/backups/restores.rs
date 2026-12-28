use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{Side, start_file_restore};
use crate::http::inventory::toast;
use crate::models::{Backup, BackupCopy, BackupFile, BackupStatus, ComputeNode, ServerConnection, User};
use crate::rules::ServerPath;

#[laravel::input]
#[validate(authenticated)]
pub struct RestoreInput {
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: u64,
    /// A folder that doesn't exist yet.
    #[validate(required, max_length(1024), ServerPath)]
    folder: String,
    /// The storage of the second copy, when the first can't be reached.
    #[serde(default)]
    side: Side,
}

/// Unpacks a backup of files into a new folder on a server, which is never where anything was.
pub async fn store(
    backup: Backup,
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<RestoreInput>,
) -> laravel::Result<Redirect> {
    let is_archive = matches!(backup.files.0.first(), Some(BackupFile::Archive { .. }));

    if !is_archive || backup.status != BackupStatus::Succeeded {
        return Err(laravel::abort(404));
    }

    if input.side == Side::Copy && BackupCopy::arrived_of(&backup).await?.is_none() {
        return Err(laravel::abort(404));
    }

    let server = ComputeNode::find_or_fail(input.compute_node_id).await?;
    let is_connected = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .exists()
        .await?;

    if !is_connected {
        invalid!(compute_node_id => lang::get!(":name isn't connected over SSH.", name = server.name));
    }

    let folder = input.folder.trim_end_matches('/');

    if folder.is_empty() {
        invalid!(folder => lang::get!("Pick a folder that doesn't exist yet."));
    }

    start_file_restore(&backup, input.side, &server, folder, user.id).await?;

    toast(&lang::get!(
        "The backup is being restored into :folder on :server.",
        folder = folder,
        server = server.name
    ))
}
