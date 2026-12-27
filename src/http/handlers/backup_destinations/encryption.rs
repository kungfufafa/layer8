use laravel::lang;
use laravel::prelude::*;

use crate::actions::{encrypt_storage, stop_encrypting};
use crate::http::inventory::toast;
use crate::models::BackupDestination;

/// Encrypts the new backups at a storage from now on, with a new key also when it encrypted them already.
pub async fn store(mut backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    let was_encrypted = backup_destination.encryption_key_id.is_some();
    encrypt_storage(&mut backup_destination).await?;
    let name = backup_destination.name;

    toast(&match was_encrypted {
        true => lang::get!("New backups at :name are encrypted with a new key.", name = name),
        false => lang::get!("New backups at :name are encrypted.", name = name),
    })
}

/// Keeps the new backups at a storage as they are. What was encrypted stays so, and keeps its key.
pub async fn destroy(mut backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    stop_encrypting(&mut backup_destination).await?;

    toast(&lang::get!(
        "New backups at :name aren't encrypted anymore.",
        name = backup_destination.name
    ))
}
