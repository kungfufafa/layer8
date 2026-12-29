use laravel::lang;
use laravel::prelude::*;

use crate::actions::revoke_calendar_feed;
use crate::http::inventory::toast;
use crate::models::User;

/// Takes back someone's calendar address, as when the phone that reads it is lost.
pub async fn destroy(user: User) -> laravel::Result<Redirect> {
    revoke_calendar_feed(&user).await?;

    toast(&lang::get!(
        "The calendar address of :name stopped working.",
        name = user.name
    ))
}
