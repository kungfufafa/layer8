use std::str::FromStr;

use laravel::config::cors::{Allowed, Cors};
use laravel::config::{self, Env};
use laravel::time::ToSpan;
use url::Url;

/// Only the API answers another origin, and only the origins that `CORS_ALLOWED_ORIGINS` names. Pages
/// never do, because they act with the cookies of whoever is logged in.
#[config::section]
fn cors(env: &Env) -> Cors {
    let origins: Origins = env.get("CORS_ALLOWED_ORIGINS").unwrap_or_default();

    Cors {
        paths: vec!["api/v1".to_owned(), "api/v1/*".to_owned()],
        methods: Allowed::Any,
        origins: Allowed::only(origins.0),
        origin_patterns: Vec::new(),
        headers: Allowed::Any,
        exposed_headers: Vec::new(),
        max_age: Some(0.seconds().into()),
        credentials: false,
    }
}

/// A comma-separated list of exact origins, such as `https://app.example.com`.
#[derive(Default)]
struct Origins(Vec<String>);

impl FromStr for Origins {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        value
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(origin)
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

fn origin(value: &str) -> Result<String, String> {
    if value.contains('*') {
        return Err(
            "name each origin exactly, such as https://app.example.com, because `*` lets any site read the API"
                .to_owned(),
        );
    }

    let not_an_origin = || format!("`{value}` isn't an origin, which looks like https://app.example.com");
    let url = Url::parse(value).map_err(|_| not_an_origin())?;
    let is_origin = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();

    if is_origin {
        Ok(url.origin().ascii_serialization())
    } else {
        Err(not_an_origin())
    }
}
