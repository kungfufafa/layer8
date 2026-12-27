use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::calendar;

/// Outside the web group, so that a calendar program gets no session and no cookie.
pub fn routes(route: &mut Router) {
    route
        .get("/calendar/{token}", calendar::show)
        .middleware(Throttle::per_minute(30).bucket("calendar"));
}
