//! Two-factor login of the person who is logged in.

pub mod recovery_codes;

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{confirm_two_factor, start_two_factor, turn_off_two_factor};
use crate::http::inventory::toast;
use crate::http::shown::show_once;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    #[validate(required, current_password)]
    current_password: Password,
    #[validate(required)]
    code: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct CurrentPassword {
    #[validate(required, current_password)]
    current_password: Password,
}

pub async fn store(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    start_two_factor(&user).await?;

    Ok(Redirect::back())
}

pub async fn update(
    auth: Auth<User>,
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<Confirmation>,
) -> laravel::Result<Response> {
    let codes = confirm_two_factor(&user, &input.code).await?;
    // Saving the same password again logs out every other device, which got in without a code...
    auth.update_password(&input.current_password).await?;

    Ok(show_once(json!({
        "recovery_codes": codes,
        "message": lang::get!("Two-factor login is on. Your other devices have to log in again."),
    })))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    turn_off_two_factor(&user).await?;

    toast(&lang::get!("Two-factor login is off."))
}
