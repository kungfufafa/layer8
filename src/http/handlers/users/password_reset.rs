use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{RESET_LINK_MINUTES, make_reset_link};
use crate::http::shown::show_once;
use crate::models::User;

/// Makes a link for someone who can't log in to choose a new password, shown once to copy.
pub async fn store(user: User) -> laravel::Result<Response> {
    let link = make_reset_link(&user).await?;

    Ok(show_once(json!({
        "user_id": user.id,
        "url": link.url,
        "is_emailed": link.is_emailed,
        "minutes": RESET_LINK_MINUTES,
        "message": lang::get!("A link for :name was made.", name = user.name),
    })))
}
