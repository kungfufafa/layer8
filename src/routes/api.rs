use laravel::auth::Authenticate;
use laravel::prelude::*;
use serde_json::json;

use crate::http::handlers::api;
use crate::http::middleware::{ApiTokens, read_with_token};

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION })));

    route
        .prefix("/v1")
        .middleware((Authenticate::via::<ApiTokens>(), read_with_token))
        .group(|route| {
            route.get("/inventory", api::inventory::index);
            route.get("/problems", api::problems::index);
            route.get("/topology", api::topology::index);
            route.get("/renewals", api::renewals::index);
            route.get("/ansible", api::ansible::index);
            route.get("/terraform", api::terraform::show);
            route.get("/ssh-config", api::ssh_config::index);
            route.get("/prometheus-targets", api::prometheus_targets::index);
        });
}
