use laravel::inertia;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::disclose_keys;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::models::BackupDestination;

/// Shows the encryption keys of a storage once, after the admin typed their password again.
pub async fn store(
    backup_destination: BackupDestination,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    let keys = disclose_keys(&backup_destination).await?;
    inertia::flash(
        "backup_keys",
        json!({ "backup_destination_id": backup_destination.id, "keys": keys }),
    )?;

    Ok(Redirect::back())
}
