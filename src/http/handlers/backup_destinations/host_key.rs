use laravel::lang;
use laravel::prelude::*;

use crate::actions::accept_host_key;
use crate::http::inventory::toast;
use crate::models::{BackupDestination, DestinationKind};

/// Lets a server that was reinstalled or replaced in by the key that it shows now, once an admin says so.
pub async fn store(mut backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    if backup_destination.kind != DestinationKind::Sftp {
        return Err(laravel::abort(404));
    }

    accept_host_key(&mut backup_destination).await?;

    toast(&lang::get!(":name works.", name = backup_destination.name))
}
