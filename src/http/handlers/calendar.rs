//! A calendar of renewals at someone's secret address, which calendar programs read without logging in. A wrong
//! address, one that was replaced or taken back, and one of somebody who was removed all answer the same. The
//! token is in the query, because the logs write the path of every request.

use laravel::prelude::*;

use crate::actions::{open_calendar_feed, renewal_calendar};

#[laravel::query]
pub struct CalendarAddress {
    #[default]
    token: String,
}

pub async fn show(Query(address): Query<CalendarAddress>) -> laravel::Result<Response> {
    let Some(user) = open_calendar_feed(&address.token).await? else {
        return Ok("Not Found"
            .with_status(StatusCode::NOT_FOUND)
            .with_header("cache-control", "no-store"));
    };

    Ok(renewal_calendar(&user)
        .await?
        .with_headers([
            ("content-type", "text/calendar; charset=utf-8"),
            ("cache-control", "private, no-store"),
        ])
        .into_response())
}
