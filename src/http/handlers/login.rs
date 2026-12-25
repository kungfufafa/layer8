use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Inertia, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit, TooManyAttempts};
use laravel::validation::{ValidRequest, invalid};

use crate::http::handlers::{home, two_factor_challenge};
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct Credentials {
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: Password,
    #[serde(default)]
    remember: bool,
}

#[laravel::auth::page(login)]
pub async fn create() -> Page {
    inertia::render("Login", props! {})
}

/// Logs someone in, or asks for their code first when they turned two-factor login on. The
/// attempts are counted as `attempt(..).throttle(..)` counts them, which can't stop halfway.
pub async fn store(
    auth: Auth<User>,
    session: Session,
    credentials: ValidRequest<Credentials>,
) -> laravel::Result<Redirect> {
    let key = format!(
        "login:{}|{}",
        credentials.email.trim().ascii().to_lowercase(),
        credentials.request().ip_network()
    );
    if let Err(throttled) = rate_limit::attempt(&key, Limit::per_minute(5)).await? {
        invalid!(email => too_many_attempts(&throttled));
    }

    let Some(user) = auth.validate(&credentials.email, &credentials.password).await? else {
        invalid!(email => lang::get!("These credentials do not match our records."));
    };
    rate_limit::clear(&key).await?;

    if user.has_two_factor() {
        return two_factor_challenge::ask_for_code(&session, &user, credentials.remember);
    }

    auth.login(&user).remember(credentials.remember).await?;

    Ok(Redirect::intended(home::index, ()))
}

/// Worded as `attempt(..).throttle(..)` words it, also for the code that may follow the password.
pub fn too_many_attempts(throttled: &TooManyAttempts) -> String {
    let seconds = u64::try_from(throttled.retry_after().as_nanos().div_ceil(1_000_000_000))
        .unwrap_or(u64::MAX)
        .max(1);

    lang::choice!(
        seconds,
        "Too many login attempts. Please try again in :seconds second.",
        "Too many login attempts. Please try again in :seconds seconds.",
        seconds = seconds,
    )
}

pub async fn destroy(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;
    inertia.clear_history();

    Ok(redirect!(create))
}
