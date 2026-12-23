use std::sync::LazyLock;

use regex::Regex;
use url::Url;

static SESSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)cpsess\d+").expect("the pattern is valid"));
static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*:(//|[^0-9])").expect("the pattern is valid"));

/// Turns the address of a control panel into one that is safe to keep: without credentials, a
/// session, or a fragment. Returns `None` when it isn't a web address.
pub fn clean(text: &str) -> Option<String> {
    let text = text.trim();

    let mut url = if SCHEME.is_match(text) {
        Url::parse(text).ok()?
    } else {
        Url::parse(&format!("https://{}", text.trim_start_matches('/'))).ok()?
    };

    if !matches!(url.scheme(), "http" | "https") || !url.host_str()?.contains('.') {
        return None;
    }

    if SESSION.is_match(text) {
        return Some(url.origin().ascii_serialization());
    }

    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    url.set_fragment(None);

    let path = url.path().trim_end_matches('/').to_owned();
    let query = url.query().map(|query| format!("?{query}")).unwrap_or_default();

    Some(format!("{}{path}{query}", url.origin().ascii_serialization()))
}
