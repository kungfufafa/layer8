//! The second step of logging in, for someone who turned two-factor login on.

use laravel::auth::Auth;
use laravel::inertia::{self, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::actions::{pass_code, use_recovery_code};
use crate::http::handlers::{home, login};
use crate::models::User;

const PENDING: &str = "two_factor_login";

/// How long someone has to type the code after their password, before they have to start over.
const MINUTES_TO_ANSWER: i64 = 5;

/// Someone whose password was right, who isn't logged in until they also type a code.
#[derive(Serialize, Deserialize)]
struct PendingLogin {
    user_id: u64,
    password: Vec<u8>,
    remember: bool,
    until: i64,
}

#[laravel::input]
#[validate(anyone)]
pub struct Answer {
    code: Option<String>,
    recovery_code: Option<String>,
}

/// Asks for the code once the password was right. The session gets a new id here too, so that
/// nobody who planted one can take over the login that follows.
pub fn ask_for_code(session: &Session, user: &User, remember: bool) -> laravel::Result<Redirect> {
    session.regenerate()?;
    session.put(
        PENDING,
        PendingLogin {
            user_id: user.id,
            password: fingerprint(user),
            remember,
            until: now() + MINUTES_TO_ANSWER * 60,
        },
    );

    Ok(redirect!(create))
}

pub async fn create(session: Session) -> laravel::Result<Response> {
    if pending(&session).await?.is_none() {
        return Ok(start_over(&session).into_response());
    }

    Ok(inertia::render("TwoFactorChallenge", props! {}).into_response())
}

pub async fn store(auth: Auth<User>, session: Session, answer: ValidRequest<Answer>) -> laravel::Result<Response> {
    let Some((login, user)) = pending(&session).await? else {
        return Ok(start_over(&session).into_response());
    };
    let person = format!("two-factor:user:{}", user.id);
    let address = format!("two-factor:ip:{}", answer.request().ip_network());

    // Counted apart from the passwords, so that typing the password again doesn't give more tries...
    for (key, limit) in [(&person, Limit::per_hour(10)), (&address, Limit::per_hour(30))] {
        if let Err(throttled) = rate_limit::attempt(key, limit).await? {
            invalid!(code => login::too_many_attempts(&throttled));
        }
    }

    match answer.recovery_code.as_deref().filter(|code| !code.trim().is_empty()) {
        Some(code) if !use_recovery_code(&user, code).await? => {
            invalid!(recovery_code => lang::get!("This recovery code isn't right, or was used already."));
        }
        Some(_) => {}
        None if !pass_code(&user, answer.code.as_deref().unwrap_or_default()).await? => {
            invalid!(code => lang::get!("This code isn't right."));
        }
        None => {}
    }

    session.forget(PENDING);
    rate_limit::clear(&person).await?;
    auth.login(&user).remember(login.remember).await?;

    Ok(Redirect::intended(home::index, ()).into_response())
}

async fn pending(session: &Session) -> laravel::Result<Option<(PendingLogin, User)>> {
    let Some(login) = session.get::<PendingLogin>(PENDING).filter(|login| login.until > now()) else {
        return Ok(None);
    };

    // A password that changed in the meantime wasn't the one that was typed...
    Ok(User::find(login.user_id)
        .await?
        .filter(|user| fingerprint(user) == login.password)
        .map(|user| (login, user)))
}

/// Changes whenever the password does, without putting its hash in the session.
fn fingerprint(user: &User) -> Vec<u8> {
    Sha256::digest(user.password.as_str()).to_vec()
}

fn start_over(session: &Session) -> Redirect {
    let message = session
        .pull::<PendingLogin>(PENDING)
        .map(|_| lang::get!("The time to type the code ran out. Log in again."));

    match message {
        Some(message) => redirect!(login::create).with("status", message),
        None => redirect!(login::create),
    }
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}
