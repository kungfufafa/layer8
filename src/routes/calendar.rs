use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::calendar;
use crate::http::middleware::show_held_query;

/// Outside the web group, so that a calendar program gets no session and no cookie.
pub fn routes(route: &mut Router) {
    route
        .get("/calendar.ics", calendar::show)
        .middleware((Throttle::per_minute(30).bucket("calendar"), show_held_query));
}
