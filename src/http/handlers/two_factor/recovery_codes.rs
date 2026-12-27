use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::renew_recovery_codes;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::http::shown::show_once;
use crate::models::User;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Response> {
    let codes = renew_recovery_codes(&user).await?;

    Ok(show_once(json!({
        "recovery_codes": codes,
        "message": lang::get!("New recovery codes were made, and the old ones don't work anymore."),
    })))
}
