use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::hash::Password;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::{db, mail};
use sha2::{Digest, Sha256};

use crate::http::handlers::password_resets;
use crate::mail::PasswordResetLink;
use crate::models::{PasswordReset, User};

/// How long a link to choose a new password works.
pub const RESET_LINK_MINUTES: i64 = 30;

/// A link that was made for someone, and whether it went to them by email too.
pub struct ResetLink {
    pub url: String,
    pub is_emailed: bool,
}

/// Makes a link for someone to choose a new password, which replaces the one they had. It's
/// emailed to them when Layer8 can send email, and shown to whoever made it either way.
pub async fn make_reset_link(user: &User) -> laravel::Result<ResetLink> {
    let token = new_token()?;

    PasswordReset::update_or_create(
        PasswordReset::user_id.eq(user.id),
        create!(PasswordReset {
            user_id: user.id,
            token_hash: hash(&token),
            expires_at: (laravel::now() + RESET_LINK_MINUTES.minutes()).timestamp(),
        }),
    )
    .await?;

    let url = route!(password_resets::edit, token = &token)?;
    let is_emailed = laravel::config().mail.default != "log" && email_link(user, &url).await;

    Ok(ResetLink { url, is_emailed })
}

/// An email that fails is only reported, because the link still has to be shown.
async fn email_link(user: &User, url: &str) -> bool {
    let link = PasswordResetLink {
        name: user.name.clone(),
        url: url.to_owned(),
        minutes: RESET_LINK_MINUTES,
    };

    match mail::to(user).queue(link).await {
        Ok(_) => true,
        Err(error) => {
            laravel::report(error);
            false
        }
    }
}

/// Whose link this is, while it still works.
pub async fn find_reset_link(token: &str) -> laravel::Result<Option<User>> {
    let Some(reset) = working(token).first().await? else {
        return Ok(None);
    };

    User::find(reset.user_id).await
}

/// Gives someone a new password with their link, which then stops working. A new password hash
/// logs them out of every other session and remembered login. Two-factor login stays on.
pub async fn reset_password(token: &str, password: &Password) -> laravel::Result<Option<User>> {
    let Some(mut user) = find_reset_link(token).await? else {
        return Ok(None);
    };

    // Of two requests with the same link, only the one that deletes it goes on...
    if working(token).delete().await? == 0 {
        return Ok(None);
    }

    update!(user { password }).await?;

    Ok(Some(user))
}

fn working(token: &str) -> db::Builder<PasswordReset> {
    PasswordReset::query()
        .filter(PasswordReset::token_hash.eq(hash(token)))
        .filter(PasswordReset::expires_at.gt(laravel::now().timestamp()))
}

fn new_token() -> laravel::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// A token has 256 random bits, so a fast hash keeps it as safe as a slow one would.
fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
