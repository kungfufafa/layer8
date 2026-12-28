//! Choosing a new password with a link that an admin made. A wrong, used, and expired link all
//! look the same, so that the page tells nobody which links once worked. The token is in the query,
//! because the logs write the path of every request.

use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};

use crate::actions::{RESET_LINK_MINUTES, find_reset_link, reset_password};
use crate::http::handlers::login;

#[laravel::query]
pub struct ResetLink {
    #[default]
    token: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct NewPassword {
    token: Option<String>,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn edit(Query(link): Query<ResetLink>, request: Request) -> laravel::Result<Page> {
    throttle(&request).await?;
    let user = find_reset_link(&link.token).await?;
    let token = user.is_some().then_some(link.token);

    Ok(inertia::render(
        "PasswordReset/Edit",
        props! { "email" => user.map(|user| user.email), "token" => token, "minutes" => RESET_LINK_MINUTES },
    ))
}

pub async fn update(input: ValidRequest<NewPassword>) -> laravel::Result<Redirect> {
    throttle(input.request()).await?;

    let token = input.token.as_deref().unwrap_or_default();

    if reset_password(token, &input.password).await?.is_none() {
        invalid!(password => lang::get!("This link doesn't work anymore. Ask an admin for a new one."));
    }

    Ok(redirect!(login::create).with("status", lang::get!("Your password was changed. Log in with it.")))
}

async fn throttle(request: &Request) -> laravel::Result<()> {
    let key = format!("password-reset:{}", request.ip_network());
    rate_limit::attempt(&key, Limit::per_minute(10)).await??;

    Ok(())
}
