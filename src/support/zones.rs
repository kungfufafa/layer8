use psl::Type;

/// The registered domain of a hostname, such as `example.co.id` for `*.app.example.co.id`.
pub fn registrable_domain(hostname: &str) -> Option<&str> {
    let hostname = hostname.strip_prefix("*.").unwrap_or(hostname);
    let labels = hostname.strip_suffix(registry_suffix(hostname)?)?.strip_suffix('.')?;

    Some(match labels.rfind('.') {
        Some(dot) => &hostname[dot + 1..],
        None => hostname,
    })
}

/// The zone out of these that has the records of a hostname. That is the closest one, because a zone can
/// hand a part of itself on to another, such as `k8s.example.com` inside `example.com`.
pub fn zone_of<'a>(hostname: &str, zones: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    zones
        .into_iter()
        .filter(|zone| is_in(hostname, zone))
        .max_by_key(|zone| zone.len())
}

/// Whether a hostname is a zone itself or a name in it, which `notexample.com` isn't for `example.com`.
fn is_in(hostname: &str, zone: &str) -> bool {
    let (hostname, zone) = (hostname.as_bytes(), zone.as_bytes());
    let Some(start) = hostname.len().checked_sub(zone.len()) else {
        return false;
    };

    hostname[start..].eq_ignore_ascii_case(zone) && (start == 0 || hostname[start - 1] == b'.')
}

fn registry_suffix(hostname: &str) -> Option<&str> {
    let suffix = psl::suffix(hostname.as_bytes())?;
    let name = std::str::from_utf8(suffix.as_bytes()).ok()?;

    match suffix.typ() {
        // Hosting suffixes such as github.io are themselves domains that a company registered...
        Some(Type::Private) => registry_suffix(name.split_once('.')?.1),
        _ => Some(name),
    }
}
