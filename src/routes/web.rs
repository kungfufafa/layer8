use laravel::prelude::*;

use crate::http::handlers::{subdomains, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/subdomains", subdomains::index);

    route.fallback(async || laravel::abort(404));
}
