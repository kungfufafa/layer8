use std::sync::LazyLock;

use regex::Regex;
use url::{Host, Url};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Invalid,
    HasCredentials,
}

/// Validates an operational link such as a runbook or incident URL: only `http://` or `https://`
/// with a host, and never with embedded username or password.
pub fn parse_http_link(text: &str) -> Result<String, LinkError> {
    let trimmed = text.trim();
    let url = Url::parse(trimmed).map_err(|_| LinkError::Invalid)?;

    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err(LinkError::Invalid);
    }

    let authority = trimmed
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .unwrap_or_default();

    if !url.username().is_empty() || url.password().is_some() || authority.contains('@') {
        return Err(LinkError::HasCredentials);
    }

    Ok(trimmed.to_owned())
}

/// Turns what someone wants to have checked into a web address, or a host with a port. Returns `None`
/// when it's neither.
pub fn reachable(text: &str) -> Option<String> {
    let text = text.trim();
    let as_host = Url::parse(&format!("tcp://{text}")).ok()?;
    let is_port = !text.contains(['/', '@', ' ']) && as_host.port().is_some() && as_host.host_str().is_some();

    if is_port { Some(text.to_owned()) } else { clean(text) }
}

/// The host of an address such as `https://app.example.com/health` or `192.0.2.10:5432`.
pub fn host_of(address: &str) -> Option<String> {
    let url = Url::parse(address)
        .ok()
        .filter(Url::has_host)
        .or_else(|| Url::parse(&format!("tcp://{address}")).ok())?;

    url.host_str().map(str::to_owned)
}

/// Turns the address of a server into one without a path, on the usual port unless it names a
/// scheme or a port itself. Returns `None` when what is sent there could be read along the way.
pub fn secure_origin(text: &str, usual_port: u16) -> Option<String> {
    let text = text.trim();
    let has_scheme = text.contains("://");
    let mut url = Url::parse(&if has_scheme {
        text.to_owned()
    } else {
        format!("https://{text}")
    })
    .ok()?;

    if url.scheme() != "https" || url.host_str().is_none() {
        return None;
    }

    if !has_scheme && url.port().is_none() {
        url.set_port(Some(usual_port)).ok()?;
    }

    Some(url.origin().ascii_serialization())
}

/// Turns the address of an AI service into the one that its endpoints start with. Returns `None`
/// when it isn't an address, or when what is sent there could be read along the way.
pub fn api_base(text: &str) -> Option<String> {
    let text = text.trim();
    let url = Url::parse(&if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    })
    .ok()?;

    let is_safe = match url.scheme() {
        "https" => true,
        "http" => is_nearby(&url.host()?),
        _ => false,
    };

    if !is_safe || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }

    let path = url.path().trim_end_matches('/').trim_end_matches("/chat/completions");

    Some(format!("{}{path}", url.origin().ascii_serialization()))
}

/// Whether a host is this machine, or on a private network.
fn is_nearby(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(address) => address.is_loopback() || address.is_private(),
        Host::Ipv6(address) => address.is_loopback() || address.is_unique_local(),
        Host::Domain(name) => !name.contains('.') || name.ends_with(".local") || name.ends_with(".internal"),
    }
}
