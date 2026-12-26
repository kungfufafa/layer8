use laravel::cache::LockTimeout;
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{Checked, check_destination, check_lock};
use crate::http::inventory::toast;
use crate::models::BackupDestination;

/// Tries a place again now, rather than at the next hour. While another check of it runs, this waits for
/// that one, which gives up within a minute, and tells what it found.
pub async fn store(mut backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    if backup_destination.checked_at.is_none() {
        invalid!(destination => lang::get!("Log in there first."));
    }

    if check_destination(&mut backup_destination).await? == Checked::Busy {
        let waited = check_lock(&backup_destination)?
            .block(1.minutes())
            .get(async || Ok(()))
            .await;

        match waited {
            Err(error) if error.is::<LockTimeout>() => {
                invalid!(destination => lang::get!("It's still being checked. Look again in a minute."));
            }
            waited => waited?,
        }
    }

    backup_destination.refresh().await?;

    match &backup_destination.failure {
        None => toast(&lang::get!(":name works.", name = backup_destination.name)),
        Some(failure) => invalid!(destination => failure.clone()),
    }
}
