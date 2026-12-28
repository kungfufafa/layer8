use laravel::hash::Password;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::{db, mail};

use crate::http::handlers::password_resets;
use crate::mail::PasswordResetLink;
use crate::models::{PasswordReset, User};
use crate::support::tokens::{hash_token, random_token};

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
    let token = random_token()?;

    PasswordReset::update_or_create(
        PasswordReset::user_id.eq(user.id),
        create!(PasswordReset {
            user_id: user.id,
            token_hash: hash_token(&token),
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
        .filter(PasswordReset::token_hash.eq(hash_token(token)))
        .filter(PasswordReset::expires_at.gt(laravel::now().timestamp()))
}
