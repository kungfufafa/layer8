use laravel::prelude::*;

use crate::http::handlers::metrics;

/// Outside of the web group, so that a scrape opens no session.
pub fn routes(route: &mut Router) {
    route.get("/metrics", metrics::index);
}
