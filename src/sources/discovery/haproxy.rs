//! Reads which hosts HAProxy sends where.

use std::collections::{BTreeSet, HashMap};

use super::{Context, RawProxy, RawRule, clean_hostname, outside, parse_listen_port, published_in, split_sources};
use crate::sources::is_local_host;

/// Passwords for the statistics and for users are in the same file, so only the lines that say where
/// requests go leave the server, without conditions about anything else than the host and the path.
pub(super) const SCRIPT: &str = r#"
    balancing() {
        awk '
            function is_site(text) {
                sub(/^[[:space:]]+/, "", text)
                return tolower(text) ~ /^((req\.)?f?hdr(_[a-z]+)?\(host[,)]|ssl_fc_sni|req[._]ssl_sni|path(_beg|_dir)?([[:space:],]|$))/
            }
            function about_sites(text,    kept) {
                while (match(text, /[{][^}]*[}]/)) {
                    kept = kept substr(text, 1, RSTART - 1)
                    kept = kept (is_site(substr(text, RSTART + 1, RLENGTH - 2)) ? substr(text, RSTART, RLENGTH) : "{ other }")
                    text = substr(text, RSTART + RLENGTH)
                }
                return kept text
            }
            { sub(/\r$/, ""); sub(/(^|[[:space:]])#.*/, "") }
            $1 ~ /^(frontend|backend|listen)$/ { print $1, $2, $3 }
            $1 ~ /^(global|defaults|userlist|peers|resolvers|mailers|ring|program|cache|fcgi-app|http-errors|log-forward)$/ { print $1 }
            $1 == "bind" { print $1, $2, (/[[:space:]]ssl([[:space:]]|$)/ ? "ssl" : "") }
            $1 == "acl" && is_site($3) { print }
            $1 == "use_backend" { print about_sites($0) }
            $1 == "default_backend" { print $1, $2 }
            $1 == "server" { print $1, $2, $3, (/[[:space:]](backup|disabled)([[:space:]]|$)/ ? "spare" : "") }
        '
    }
    if [ -f /etc/haproxy/haproxy.cfg ] && cat /proc/[0-9]*/comm 2>/dev/null | grep -qx haproxy; then
        echo ">>>source:/etc/haproxy/haproxy.cfg"
        for path in /etc/haproxy/haproxy.cfg /etc/haproxy/conf.d/*.cfg; do
            as root cat "$path" 2>/dev/null || cat "$path" 2>/dev/null
        done | balancing
    fi
    if command -v docker >/dev/null; then
        for line in $(docker ps --format '{{.Names}}|{{.Image}}' 2>/dev/null | tr ' ' '_'); do
            cname="${line%%|*}"
            cimg="$(printf '%s' "${line#*|}" | tr '[:upper:]' '[:lower:]')"
            case "${cimg##*/}" in
                *exporter*) ;;
                haproxy*)
                    echo ">>>source:docker:$cname"
                    published "$cname"
                    for path in /usr/local/etc/haproxy/haproxy.cfg /etc/haproxy/haproxy.cfg /bitnami/haproxy/conf/haproxy.cfg; do
                        content="$(docker exec "$cname" cat "$path" 2>/dev/null)"
                        [ -n "$content" ] && break
                    done
                    printf '%s\n' "$content" | balancing
                    ;;
            esac
        done
    fi
"#;

/// A part of the settings that takes requests, has servers for them, or both.
#[derive(Default)]
struct Part<'a> {
    name: &'a str,
    ports: BTreeSet<u16>,
    is_secure: bool,
    /// What the named conditions are about, which hold when any of their lines does.
    conditions: HashMap<&'a str, Sites>,
    /// The names of other parts, with the condition to go there.
    ways: Vec<(&'a str, Vec<&'a str>)>,
    fallback: Option<&'a str>,
    server: Option<&'a str>,
}

/// The hosts and paths that a condition is about.
#[derive(Clone, Default)]
struct Sites {
    hosts: Vec<String>,
    paths: Vec<String>,
}

pub(super) fn parse(section: &str, context: &Context) -> Option<RawProxy> {
    let mut proxy = RawProxy::new("haproxy");

    for (source, body) in split_sources(section) {
        proxy.config_location = proxy.config_location.or(source);

        let published = published_in(body);
        let parts = parts_of(body);
        // The part that takes requests can have the same name as the one with servers for them...
        let server_of = |name: &str| {
            parts
                .iter()
                .filter(|part| part.name == name)
                .find_map(|part| part.server)
        };

        for part in &parts {
            let ports: BTreeSet<u16> = part
                .ports
                .iter()
                .filter_map(|port| outside(*port, &published))
                .collect();
            let Some(&port) = ports.get(&443).or_else(|| ports.first()) else {
                continue;
            };
            let known = proxy.rules.len();
            let mut add = |host: Option<String>, path: Option<String>, server: &str| {
                proxy
                    .rules
                    .extend(context.target_at(server, port).map(|target| RawRule {
                        host,
                        path,
                        listener_port: port,
                        target,
                        root: None,
                        is_apache_php: false,
                    }));
            };

            for (name, condition) in &part.ways {
                let Some(server) = server_of(name) else { continue };

                for sites in part.sites_in(condition) {
                    for host in &sites.hosts {
                        if sites.paths.is_empty() {
                            add(Some(host.clone()), None, server);
                        }
                        for path in &sites.paths {
                            add(Some(host.clone()), Some(path.clone()), server);
                        }
                    }
                }
            }

            if let Some(server) = part.fallback.and_then(server_of).or(part.server) {
                add(None, None, server);
            }

            // One that leads nowhere only shows statistics...
            if proxy.rules.len() > known {
                proxy.ports.extend(ports);
                proxy.terminates_tls |= part.is_secure;
            }
        }
    }

    proxy.if_used()
}

fn parts_of(body: &str) -> Vec<Part<'_>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut is_relevant = false;

    for line in body.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&directive, values)) = words.split_first() else {
            continue;
        };

        if matches!(directive, "frontend" | "backend" | "listen") {
            is_relevant = true;
            parts.push(Part {
                name: values.first().copied().unwrap_or_default(),
                ..Part::default()
            });
        }
        let Some(part) = parts.last_mut().filter(|_| is_relevant) else {
            continue;
        };

        match (directive, values) {
            // Older settings have the address right behind the name...
            ("frontend" | "listen", [_, addresses]) => part.listen(addresses),
            ("frontend" | "listen" | "backend", _) => {}
            ("bind", [addresses, rest @ ..]) => {
                part.listen(addresses);
                part.is_secure |= rest.contains(&"ssl");
            }
            ("acl", [name, test @ ..]) => part.conditions.entry(name).or_default().extend(Sites::of(test)),
            ("use_backend", [name]) => part.fallback = part.fallback.or(Some(name)),
            ("use_backend", [name, "if", condition @ ..]) => part.ways.push((name, condition.to_vec())),
            ("default_backend", [name, ..]) => part.fallback = Some(name),
            // The others share the requests with the first one, or take over when it's down...
            ("server", [_, address, rest @ ..]) if part.server.is_none() && !rest.contains(&"spare") => {
                part.server = Some(address);
            }
            ("bind" | "use_backend" | "server" | "default_backend", _) => {}
            _ => is_relevant = false,
        }
    }

    parts
}

impl<'a> Part<'a> {
    /// Leaves out ports that can only be reached from the server itself.
    fn listen(&mut self, addresses: &str) {
        let addresses = addresses.split(',').filter(|address| {
            let host = address.rsplit_once(':').map_or("", |(host, _)| host);
            let host = host.trim_matches(['[', ']']);

            matches!(host, "0.0.0.0" | "::") || !is_local_host(host)
        });

        self.ports.extend(addresses.filter_map(parse_listen_port));
    }

    /// The hosts and paths of every way in which a condition can hold. What else it asks for is left out,
    /// because the requests still go there when they fit.
    fn sites_in(&self, condition: &[&'a str]) -> Vec<Sites> {
        condition
            .split(|word| matches!(*word, "||" | "or"))
            .flat_map(|terms| {
                let mut ways = vec![Sites::default()];
                let mut terms = terms.iter().copied();

                while let Some(term) = terms.next() {
                    let sites = if term.trim_start_matches('!') == "{" {
                        let test: Vec<&str> = terms.by_ref().take_while(|word| *word != "}").collect();

                        (term == "{").then(|| Sites::of(&test))
                    } else {
                        self.conditions.get(term).cloned()
                    };

                    if let Some(sites) = sites {
                        ways = sites.narrow(&ways);
                    }
                }

                ways
            })
            .collect()
    }
}

impl Sites {
    /// Reads a test such as `hdr(host) -i example.com`.
    fn of(test: &[&str]) -> Self {
        let mut sites = Self::default();
        let Some((fetch, mut words)) = test.split_first() else {
            return sites;
        };
        let fetch = fetch.to_lowercase();
        let name = fetch.split(['(', ',']).next().unwrap_or_default();
        let mut method = name.rsplit_once('_').map_or("", |(_, method)| method);
        let mut values = Vec::new();

        while let [word, rest @ ..] = words {
            words = rest;

            match (*word, rest) {
                ("-m", [given, rest @ ..]) => {
                    method = given;
                    words = rest;
                }
                // The values are in a file, or the names of them are looked up...
                ("-f" | "-M", _) => return sites,
                (word, _) if word.starts_with('-') => {}
                (word, _) => values.push(word.trim_matches(['"', '\''])),
            }
        }

        // Nobody can tell which names a pattern is for...
        if matches!(method, "reg" | "sub") {
            return sites;
        }

        if name.starts_with("path") {
            sites
                .paths
                .extend(values.into_iter().filter(|path| *path != "/").map(str::to_owned));
        } else {
            let hosts = values.into_iter().filter_map(|value| {
                let value = value.split(':').next().unwrap_or(value);
                let ending = value.strip_prefix('.').filter(|_| method == "end");

                clean_hostname(&ending.map_or(value.to_owned(), |ending| format!("*.{ending}")))
            });
            sites.hosts.extend(hosts);
        }

        sites
    }

    fn extend(&mut self, other: Self) {
        self.hosts.extend(other.hosts);
        self.paths.extend(other.paths);
    }

    /// Asks for one of these on top of what each of the ways asks for already. It's enough when either a
    /// host or a path fits.
    fn narrow(self, ways: &[Self]) -> Vec<Self> {
        let Self { hosts, paths } = self;
        let by_host = Self {
            hosts,
            paths: Vec::new(),
        };
        let by_path = Self {
            hosts: Vec::new(),
            paths,
        };
        let options: Vec<Self> = [by_host, by_path]
            .into_iter()
            .filter(|option| !option.hosts.is_empty() || !option.paths.is_empty())
            .collect();

        if options.is_empty() {
            return ways.to_vec();
        }

        ways.iter()
            .flat_map(|way| {
                options.iter().map(|option| {
                    let mut way = way.clone();
                    way.extend(option.clone());
                    way
                })
            })
            .collect()
    }
}
