use laravel::lang;
use laravel::prelude::*;

use crate::actions::start_test;
use crate::http::inventory::toast;
use crate::models::Backup;

/// Restores a backup into a temporary database, whatever the schedule says.
pub async fn store(backup: Backup) -> laravel::Result<Redirect> {
    start_test(backup).await?;

    toast(&lang::get!("The backup is being tried out."))
}
