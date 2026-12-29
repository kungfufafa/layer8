use laravel::axum::extract::OriginalUri;
use laravel::axum::http::Uri;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

use crate::support::secrets;

#[derive(Clone)]
struct HeldUri(String);

fn secret_query_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = lower.split('[').next().unwrap_or(&lower);

    secrets::is_secret_name(name)
        || matches!(
            base,
            "token"
                | "api_key"
                | "secret_access_key"
                | "client_secret"
                | "secret"
                | "code"
                | "recovery_code"
                | "state"
                | "key"
                | "signature"
        )
}

fn decoded_query_name(pair: &str) -> String {
    let raw = pair.split('=').next().unwrap_or(pair);

    url::form_urlencoded::parse(raw.as_bytes())
        .next()
        .map(|(name, _)| name.into_owned())
        .unwrap_or_default()
}

fn without_secret_query(url: &str) -> String {
    let (without_fragment, fragment) = match url.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (url, None),
    };
    let Some((base, query)) = without_fragment.split_once('?') else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && !secret_query_name(&decoded_query_name(pair)))
        .collect();

    let mut cleaned = if kept.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", kept.join("&"))
    };

    if let Some(fragment) = fragment {
        cleaned.push('#');
        cleaned.push_str(fragment);
    }

    cleaned
}

fn cleaned_path(path: &str, query: Option<&str>) -> Option<String> {
    let query = query?;
    let cleaned = without_secret_query(&format!("{path}?{query}"));

    (cleaned != format!("{path}?{query}")).then_some(cleaned)
}

fn with_path_and_query(uri: &Uri, path_and_query: &str) -> Option<Uri> {
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(path_and_query.parse().ok()?);

    Uri::from_parts(parts).ok()
}

#[middleware]
pub async fn hide_secret_query(mut request: Request, next: Next) -> laravel::Result<Response> {
    {
        let uri = request.uri().clone();
        if let Some(cleaned) = cleaned_path(uri.path(), uri.query())
            && let Some(rewritten) = with_path_and_query(&uri, &cleaned)
        {
            request.extensions_mut().insert(HeldUri(uri.to_string()));
            request.extensions_mut().insert(OriginalUri(rewritten));
        }
    }

    Ok(next.run(request).await)
}

#[middleware]
pub async fn show_held_query(mut request: Request, next: Next) -> laravel::Result<Response> {
    {
        if let Some(HeldUri(uri)) = request.extension::<HeldUri>().cloned()
            && let Ok(uri) = uri.parse()
        {
            request.extensions_mut().insert(OriginalUri(uri));
        }
    }

    let session = request.session().ok().cloned();
    let response = next.run(request).await;

    if let Some(session) = session
        && let Some(url) = session.get::<String>("url.intended")
    {
        let cleaned = without_secret_query(&url);
        if cleaned != url {
            session.put("url.intended", cleaned);
        }
    }

    Ok(response)
}
