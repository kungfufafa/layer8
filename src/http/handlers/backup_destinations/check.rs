use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::check_destination;
use crate::http::inventory::toast;
use crate::models::BackupDestination;

/// Tries a place again now, rather than at the next hour.
pub async fn store(mut backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    if backup_destination.checked_at.is_none() {
        invalid!(destination => lang::get!("Log in there first."));
    }

    check_destination(&mut backup_destination).await?;

    match &backup_destination.failure {
        None => toast(&lang::get!(":name works.", name = backup_destination.name)),
        Some(failure) => invalid!(destination => failure.clone()),
    }
}
