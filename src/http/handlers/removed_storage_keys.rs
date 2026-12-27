use laravel::prelude::*;

use crate::actions::disclose_removed_keys;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::http::shown::show_once;

/// Shows the encryption keys of the storages that were removed, after the admin typed their password again.
pub async fn store(Valid(_): Valid<CurrentPassword>) -> laravel::Result<Response> {
    Ok(show_once(disclose_removed_keys().await?))
}
