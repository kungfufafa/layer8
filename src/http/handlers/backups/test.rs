use laravel::lang;
use laravel::prelude::*;

use crate::actions::{Side, start_test};
use crate::http::inventory::toast;
use crate::models::{Backup, BackupCopy};

#[laravel::input]
#[validate(authenticated)]
pub struct TestInput {
    /// The storage of the second copy, when the first can't be reached.
    #[serde(default)]
    side: Side,
}

/// Restores a backup into a temporary database, whatever the schedule says.
pub async fn store(backup: Backup, Valid(input): Valid<TestInput>) -> laravel::Result<Redirect> {
    if input.side == Side::Copy && BackupCopy::arrived_of(&backup).await?.is_none() {
        return Err(laravel::abort(404));
    }
    start_test(backup, input.side).await?;

    toast(&lang::get!("The backup is being tried out."))
}
