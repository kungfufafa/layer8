//! The address of the calendar of renewals of the person who is logged in.

use laravel::prelude::*;
use laravel::{inertia, lang};

use crate::actions::{issue_calendar_feed, revoke_calendar_feed};
use crate::http::inventory::toast;
use crate::models::User;

/// Makes an address, or a new one in place of the old, which is shown this once to copy.
pub async fn store(Authenticated(me): Authenticated<User>) -> laravel::Result<Redirect> {
    inertia::flash("calendar_url", issue_calendar_feed(&me).await?)?;

    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(me): Authenticated<User>) -> laravel::Result<Redirect> {
    revoke_calendar_feed(&me).await?;

    toast(&lang::get!("The calendar address stopped working."))
}
