//! The address of the calendar of renewals of the person who is logged in.

use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{issue_calendar_feed, revoke_calendar_feed};
use crate::http::inventory::toast;
use crate::http::shown::show_once;
use crate::models::User;

/// Makes an address, or a new one in place of the old, which is answered this once to copy.
pub async fn store(Authenticated(me): Authenticated<User>) -> laravel::Result<Response> {
    Ok(show_once(json!({ "url": issue_calendar_feed(&me).await? })))
}

pub async fn destroy(Authenticated(me): Authenticated<User>) -> laravel::Result<Redirect> {
    revoke_calendar_feed(&me).await?;

    toast(&lang::get!("The calendar address stopped working."))
}
