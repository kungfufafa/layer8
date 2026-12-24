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

fn registry_suffix(hostname: &str) -> Option<&str> {
    let suffix = psl::suffix(hostname.as_bytes())?;
    let name = std::str::from_utf8(suffix.as_bytes()).ok()?;

    match suffix.typ() {
        // Hosting suffixes such as github.io are themselves domains that a company registered...
        Some(Type::Private) => registry_suffix(name.split_once('.')?.1),
        _ => Some(name),
    }
}
