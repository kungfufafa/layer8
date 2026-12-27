//! The address of the calendar of renewals of the person who is logged in.

use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{issue_calendar_feed, revoke_calendar_feed};
use crate::http::inventory::toast;
use crate::models::User;

/// Makes an address, or a new one in place of the old, which is answered this once to copy. It never goes
/// through a flash, because the session is a row that a backup carries.
pub async fn store(Authenticated(me): Authenticated<User>) -> laravel::Result<Response> {
    let url = issue_calendar_feed(&me).await?;

    Ok(Json(json!({ "url": url }))
        .with_header("cache-control", "no-store")
        .into_response())
}

pub async fn destroy(Authenticated(me): Authenticated<User>) -> laravel::Result<Redirect> {
    revoke_calendar_feed(&me).await?;

    toast(&lang::get!("The calendar address stopped working."))
}
