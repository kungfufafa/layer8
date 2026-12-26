//! Choosing a new password with a link that an admin made. A wrong, used, and expired link all
//! look the same, so that the page tells nobody which links once worked.

use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};

use crate::actions::{RESET_LINK_MINUTES, find_reset_link, reset_password};
use crate::http::handlers::login;

#[laravel::input]
#[validate(anyone)]
pub struct NewPassword {
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn edit(Params(token): Params<String>, request: Request) -> laravel::Result<Page> {
    throttle(&request).await?;
    let user = find_reset_link(&token).await?;

    Ok(inertia::render(
        "PasswordReset/Edit",
        props! { "email" => user.map(|user| user.email), "minutes" => RESET_LINK_MINUTES },
    ))
}

pub async fn update(Params(token): Params<String>, input: ValidRequest<NewPassword>) -> laravel::Result<Redirect> {
    throttle(input.request()).await?;

    if reset_password(&token, &input.password).await?.is_none() {
        invalid!(password => lang::get!("This link doesn't work anymore. Ask an admin for a new one."));
    }

    Ok(redirect!(login::create).with("status", lang::get!("Your password was changed. Log in with it.")))
}

async fn throttle(request: &Request) -> laravel::Result<()> {
    let key = format!("password-reset:{}", request.ip_network());
    rate_limit::attempt(&key, Limit::per_minute(10)).await??;

    Ok(())
}
