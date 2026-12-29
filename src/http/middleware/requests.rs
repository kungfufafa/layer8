use std::sync::atomic::{AtomicU64, Ordering};

use laravel::axum::extract::OriginalUri;
use laravel::axum::http::Uri;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

static ANSWERS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

const SECRET_QUERY_KEYS: [&str; 6] = ["token", "code", "state", "secret", "key", "signature"];

#[derive(Clone)]
struct StashedUri {
    uri: Uri,
    original: Option<Uri>,
}

/// Counts what this process answered, by the first digit of the status, for `/metrics`.
#[middleware]
pub async fn count_requests(request: Request, next: Next) -> laravel::Result<Response> {
    let response = next.run(request).await;
    let class = usize::from(response.status().as_u16() / 100);

    if let Some(count) = class.checked_sub(1).and_then(|index| ANSWERS.get(index)) {
        count.fetch_add(1, Ordering::Relaxed);
    }

    Ok(response)
}

/// How many answers began with 1, 2, 3, 4, and 5, since this process started.
pub fn answers_by_class() -> [u64; 5] {
    ANSWERS.each_ref().map(|count| count.load(Ordering::Relaxed))
}

/// Strips secret query parameters before `StartSession` so `_previous.url` and `url.intended` never
/// persist a reset token or OAuth code into the `sessions` table.
pub async fn strip_query_secrets(
    mut request: laravel::axum::extract::Request,
    next: laravel::axum::middleware::Next,
) -> laravel::axum::response::Response {
    let original = request.extensions().get::<OriginalUri>().map(|uri| uri.0.clone());
    if has_secret_query(request.uri()) || original.as_ref().is_some_and(has_secret_query) {
        let stashed = StashedUri {
            uri: request.uri().clone(),
            original: original.clone(),
        };
        if let Some(clean) = without_secret_query(request.uri()) {
            *request.uri_mut() = clean;
        }
        if let Some(clean) = original.as_ref().and_then(without_secret_query) {
            request.extensions_mut().insert(OriginalUri(clean));
        }
        request.extensions_mut().insert(stashed);
    }

    next.run(request).await
}

/// Restores query parameters stripped by `strip_query_secrets` for handlers that legitimately read them.
pub async fn restore_query_secrets(
    mut request: laravel::axum::extract::Request,
    next: laravel::axum::middleware::Next,
) -> laravel::axum::response::Response {
    if let Some(stashed) = request.extensions_mut().remove::<StashedUri>() {
        *request.uri_mut() = stashed.uri;
        if let Some(original) = stashed.original {
            request.extensions_mut().insert(OriginalUri(original));
        }
    }

    next.run(request).await
}

fn has_secret_query(uri: &Uri) -> bool {
    let Some(query) = uri.query() else {
        return false;
    };

    query.split('&').any(|pair| {
        let key = pair.split('=').next().unwrap_or_default();
        SECRET_QUERY_KEYS.iter().any(|secret| key.eq_ignore_ascii_case(secret))
    })
}

fn without_secret_query(uri: &Uri) -> Option<Uri> {
    let query = uri.query()?;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or_default();
            !SECRET_QUERY_KEYS.iter().any(|secret| key.eq_ignore_ascii_case(secret))
        })
        .collect();
    let path_and_query = if kept.is_empty() {
        uri.path().to_owned()
    } else {
        format!("{}?{}", uri.path(), kept.join("&"))
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = path_and_query.parse().ok();

    Uri::from_parts(parts).ok()
}
