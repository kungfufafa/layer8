use laravel::prelude::*;
use laravel::{inertia, lang};

use crate::actions::renew_recovery_codes;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::http::inventory::toast;
use crate::models::User;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    let codes = renew_recovery_codes(&user).await?;
    inertia::flash("recovery_codes", codes)?;

    toast(&lang::get!(
        "New recovery codes were made, and the old ones don't work anymore."
    ))
}
