//! Credentials that are shown once.

use laravel::prelude::*;
use serde::Serialize;

/// Answers the request that made a credential with it, so that it never rests in the session, a page, or a cache.
pub fn show_once(value: impl Serialize) -> Response {
    Json(value).with_header("cache-control", "no-store")
}
