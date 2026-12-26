use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::{crypt, lang};
use serde_json::json;

use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{PasswordReset, User};
use crate::support::totp;

#[laravel::input]
#[validate(authenticated)]
pub struct PasswordInput {
    #[validate(required, current_password)]
    current_password: Password,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn edit(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Password/Edit",
        props! {
            "directory" => graph.directory(),
            "two_factor" => json!({ "is_on": user.has_two_factor(), "setup": setup(&user)? }),
        },
    ))
}

/// What an authenticator app needs, which is only shown until the first code was typed.
fn setup(user: &User) -> laravel::Result<Option<serde_json::Value>> {
    let Some(secret) = user.two_factor_secret.as_deref().filter(|_| !user.has_two_factor()) else {
        return Ok(None);
    };
    // Encrypted with another APP_KEY, it can only be started again...
    let Ok(secret) = crypt::decrypt_string(secret) else {
        return Ok(None);
    };
    let link = totp::link(&laravel::config().app.name, &user.email, &secret)?;

    Ok(Some(
        json!({ "secret": totp::readable(&secret)?, "qr_code": totp::qr_code(&link)? }),
    ))
}

pub async fn update(
    auth: Auth<User>,
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<PasswordInput>,
) -> laravel::Result<Redirect> {
    auth.update_password(&input.password).await?;
    PasswordReset::query()
        .filter(PasswordReset::user_id.eq(user.id))
        .delete()
        .await?;

    toast(&lang::get!("Your password was changed."))
}
