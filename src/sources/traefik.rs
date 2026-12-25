//! Reads the rules of Traefik, which it finds in the labels of containers and in files of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

/// The hosts and the start of the path in a rule such as ``Host(`example.com`) && PathPrefix(`/api`)``.
static MATCHERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!\s*)?\b(Host|Path|PathPrefix)\s*\(([^)]*)\)").expect("the expression is valid"));

/// A quoted argument, of which a rule can have several.
static ARGUMENTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[`"']([^`"']+)[`"']"#).expect("the expression is valid"));

/// Requests that Traefik passes on.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TraefikRoute {
    pub host: String,
    pub path: Option<String>,
    pub is_secure: bool,
    /// The names of the ports that they come in at, or nothing when that's any of them.
    pub entrances: Vec<String>,
    /// The address that they go to, or `None` for the container that has the label.
    pub address: Option<String>,
    pub port: Option<u16>,
}

#[derive(Default)]
struct Settings<'a> {
    routers: BTreeMap<&'a str, BTreeMap<&'a str, Vec<&'a str>>>,
    ports: BTreeMap<&'a str, u16>,
    addresses: BTreeMap<&'a str, &'a str>,
}

/// Reads the labels of one container, such as `traefik.http.routers.web.rule`.
pub(super) fn routes_of<'a>(labels: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<TraefikRoute> {
    let labels: Vec<(String, &str)> = labels
        .into_iter()
        .map(|(name, value)| (name.to_lowercase(), value))
        .collect();
    let is_off = |(name, value): &(String, &str)| name == "traefik.enable" && value.eq_ignore_ascii_case("false");

    if labels.iter().any(is_off) {
        return Vec::new();
    }

    let settings = labels
        .iter()
        .filter_map(|(name, value)| Some((name.strip_prefix("traefik.")?, *value)));

    Settings::read(settings).routes()
}

/// Reads the rules in files, whose services have an address.
pub(super) fn routes_in(settings: &[(String, String)]) -> Vec<TraefikRoute> {
    let settings = settings.iter().map(|(name, value)| (name.as_str(), value.as_str()));

    Settings::read(settings).routes()
}

/// The names and numbers of the ports that visitors come in at, without the one for the dashboard.
pub(super) fn entrances_in(settings: &[(String, String)]) -> Vec<(String, u16)> {
    settings
        .iter()
        .filter_map(|(name, address)| {
            let name = name.strip_prefix("entrypoints.")?.strip_suffix(".address")?;
            let address = address.strip_suffix("/tcp").unwrap_or(address);
            let (host, port) = address.rsplit_once(':')?;
            let is_private = name == "traefik" || matches!(host, "127.0.0.1" | "localhost" | "[::1]");

            if is_private {
                return None;
            }

            Some((name.to_owned(), port.parse().ok()?))
        })
        .collect()
}

/// Writes the settings in a file like labels, such as `http.routers.web.rule`. The items of a list have
/// the name of the list, and names with a dot get a dash instead.
pub(super) fn settings_in(path: &str, text: &str) -> Vec<(String, String)> {
    if path.to_lowercase().ends_with(".toml") {
        settings_in_toml(text)
    } else {
        settings_in_yaml(text)
    }
}

impl<'a> Settings<'a> {
    fn read(settings: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut read = Self::default();

        for (name, value) in settings {
            let value = value.trim();

            if let Some((router, setting)) = part_of(name, "http.routers.") {
                let router = read.routers.entry(router).or_default();
                router.entry(setting).or_default().push(value);
            } else if let Some((service, setting)) = part_of(name, "http.services.") {
                match setting {
                    "loadbalancer.server.port" => read.ports.extend(value.parse().ok().map(|port| (service, port))),
                    // The others share the requests with the first one...
                    "loadbalancer.servers.url" => _ = read.addresses.entry(service).or_insert(value),
                    _ => {}
                }
            }
        }

        read
    }

    fn routes(&self) -> Vec<TraefikRoute> {
        let mut routes: Vec<TraefikRoute> = Vec::new();

        for settings in self.routers.values() {
            let setting = |name: &str| settings.get(name).and_then(|values| values.first()).copied();
            let service = setting("service").map(name_of);

            // Traefik itself answers, such as with its dashboard or with the way to HTTPS...
            if service.as_ref().is_some_and(|service| service.ends_with("@internal")) {
                continue;
            }

            let service = service
                .as_deref()
                .map(|service| service.split('@').next().unwrap_or(service));
            // A container with one service doesn't have to name it...
            let port = match service {
                Some(service) => self.ports.get(service),
                None => self.ports.values().next(),
            };
            let address = service.and_then(|service| self.addresses.get(service));
            let entrances: Vec<String> = settings
                .get("entrypoints")
                .into_iter()
                .flatten()
                .flat_map(|names| names.split(','))
                .map(|name| name.trim().to_lowercase())
                .filter(|name| !name.is_empty())
                .collect();
            let is_secure = is_secure_entrance(&entrances.join(","))
                || settings.iter().any(|(name, values)| match *name {
                    "tls" => !values.iter().any(|value| value.eq_ignore_ascii_case("false")),
                    name => name.starts_with("tls."),
                });

            for (host, path) in matches_in(setting("rule").unwrap_or_default()) {
                add(
                    &mut routes,
                    TraefikRoute {
                        host,
                        path,
                        is_secure,
                        entrances: entrances.clone(),
                        address: address.map(|address| (*address).to_owned()),
                        port: port.copied(),
                    },
                );
            }
        }

        routes
    }
}

fn settings_in_yaml(text: &str) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    let mut parents: Vec<(usize, String)> = Vec::new();

    for line in text.lines() {
        let content = line.trim_start();
        let indent = line.len() - content.len();
        let item = content
            .strip_prefix('-')
            .filter(|item| item.is_empty() || item.starts_with(' '));
        // A list can begin right below its name, without being further to the right...
        parents.retain(|(level, _)| *level < indent || (item.is_some() && *level == indent));

        let content = item.map_or(content, str::trim_start);
        let level = line.len() - content.len();
        let field = content
            .split_once(": ")
            .or_else(|| Some((content.trim_end().strip_suffix(':')?, "")));

        match field {
            Some((name, value)) if value.trim().is_empty() => {
                let is_secure = name.eq_ignore_ascii_case("tls");
                parents.push((level, name_of(name)));

                if is_secure {
                    settings.push((name_below(&parents, None), "true".to_owned()));
                }
            }
            Some((name, value)) => {
                let name = name_below(&parents, Some(&name_of(name)));
                settings.extend(values_in(value).map(|value| (name.clone(), value)));
            }
            None if item.is_some() => {
                let name = name_below(&parents, None);
                settings.extend(values_in(content).map(|value| (name.clone(), value)));
            }
            None => {}
        }
    }

    settings
}

fn settings_in_toml(text: &str) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    let mut table = String::new();
    let mut open_list: Option<String> = None;

    for line in text.lines().map(str::trim) {
        if let Some(name) = &open_list {
            settings.extend(values_in(line).map(|value| (name.clone(), value)));

            if line.ends_with(']') {
                open_list = None;
            }
        } else if let Some(header) = line.strip_prefix('[') {
            table = names_in(header.trim_matches(['[', ']']));

            if table.ends_with(".tls") {
                settings.push((table.clone(), "true".to_owned()));
            }
        } else if let Some((name, value)) = line.split_once('=') {
            let name = format!("{table}.{}", names_in(name.trim()));
            let name = name.trim_start_matches('.').to_owned();
            settings.extend(values_in(value).map(|value| (name.clone(), value)));

            if value.contains('[') && !value.trim_end().ends_with(']') {
                open_list = Some(name);
            }
        }
    }

    settings
}

/// The names in the head of a table, such as `http.routers."example.com"`.
fn names_in(header: &str) -> String {
    let names = header.split('"').enumerate().map(|(index, part)| {
        if index % 2 == 0 {
            part.to_lowercase()
        } else {
            name_of(part)
        }
    });

    names.collect()
}

fn name_of(raw: &str) -> String {
    raw.trim().trim_matches(['"', '\'']).to_lowercase().replace('.', "-")
}

fn name_below(parents: &[(usize, String)], name: Option<&str>) -> String {
    let parents = parents.iter().map(|(_, parent)| parent.as_str());

    parents.chain(name).collect::<Vec<_>>().join(".")
}

/// The value of a setting, or all of them when it's a list.
fn values_in(text: &str) -> impl Iterator<Item = String> {
    let text = text.split(" #").next().unwrap_or_default().trim();
    let is_list = text.starts_with('[') || text.ends_with([']', ',']);
    let values: Vec<&str> = if is_list {
        text.trim_matches(['[', ']']).split(',').collect()
    } else {
        vec![text]
    };

    values
        .into_iter()
        .map(|value| value.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

/// Keeps one route for every host and path, and rather the one with HTTPS than the one that leads there.
pub(super) fn add(routes: &mut Vec<TraefikRoute>, route: TraefikRoute) {
    let known = routes
        .iter_mut()
        .find(|known| (&known.host, &known.path) == (&route.host, &route.path));

    match known {
        Some(known) if route.is_secure && !known.is_secure => {
            *known = TraefikRoute {
                port: route.port.or(known.port),
                ..route
            }
        }
        Some(_) => {}
        None => routes.push(route),
    }
}

/// Finds which hosts and paths a rule is for. Hosts that only a pattern describes aren't listed.
pub(super) fn matches_in(rule: &str) -> Vec<(String, Option<String>)> {
    let mut found = BTreeSet::new();

    for alternative in alternatives(rule) {
        let mut hosts = Vec::new();
        let mut paths = Vec::new();

        for matcher in MATCHERS.captures_iter(&alternative) {
            if matcher.get(1).is_some() {
                continue;
            }

            let arguments = ARGUMENTS
                .captures_iter(&matcher[3])
                .map(|argument| argument[1].to_owned());
            if &matcher[2] == "Host" {
                hosts.extend(arguments.map(|host| host.to_lowercase()));
            } else {
                paths.extend(arguments.filter(|path| path != "/"));
            }
        }

        for host in hosts {
            if paths.is_empty() {
                found.insert((host, None));
            } else {
                found.extend(paths.iter().map(|path| (host.clone(), Some(path.clone()))));
            }
        }
    }

    found.into_iter().collect()
}

/// Splits a rule at every `||` that isn't in parentheses. What is in there only holds for the rest of it
/// when it's all hosts or all paths, which works without splitting.
fn alternatives(rule: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0_usize;
    let mut letters = rule.chars().peekable();

    while let Some(letter) = letters.next() {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 && letters.peek() == Some(&'|') => {
                letters.next();
                parts.push(String::new());
                continue;
            }
            _ => {}
        }

        if let Some(part) = parts.last_mut() {
            part.push(letter);
        }
    }

    parts
}

/// Whether visitors come in with HTTPS, going by the names that people give to it.
pub(super) fn is_secure_entrance(names: &str) -> bool {
    names
        .split(',')
        .map(|name| name.trim().to_lowercase())
        .any(|name| name.contains("secure") || name.contains("https") || name.contains("443"))
}

fn part_of<'a>(label: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    label.strip_prefix(prefix)?.split_once('.')
}
