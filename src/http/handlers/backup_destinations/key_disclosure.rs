use laravel::prelude::*;

use crate::actions::disclose_keys;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::http::shown::show_once;
use crate::models::BackupDestination;

/// Shows the encryption keys of a storage, after the admin typed their password again.
pub async fn store(
    backup_destination: BackupDestination,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Response> {
    Ok(show_once([disclose_keys(&backup_destination).await?]))
}
