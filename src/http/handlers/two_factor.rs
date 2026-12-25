//! Two-factor login of the person who is logged in.

pub mod recovery_codes;

use laravel::hash::Password;
use laravel::prelude::*;
use laravel::{inertia, lang};

use crate::actions::{confirm_two_factor, start_two_factor, turn_off_two_factor};
use crate::http::inventory::toast;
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
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<Confirmation>,
) -> laravel::Result<Redirect> {
    let codes = confirm_two_factor(&user, &input.code).await?;
    inertia::flash("recovery_codes", codes)?;

    toast(&lang::get!("Two-factor login is on."))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    turn_off_two_factor(&user).await?;

    toast(&lang::get!("Two-factor login is off."))
}
