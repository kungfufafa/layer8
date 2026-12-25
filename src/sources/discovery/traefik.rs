//! Reads which hosts Traefik sends where, from the labels of containers and from its own files.

use std::collections::BTreeMap;

use super::{Context, RawProxy, RawRule, UpstreamTarget, outside, published_in, split_sources};
use crate::sources::traefik::{TraefikRoute, entrances_in, routes_in, routes_of, settings_in};

/// Passwords and keys are kept next to the rules, so nothing leaves the server but the settings that say
/// where requests go.
pub(super) const SCRIPT: &str = r#"
    without_secrets() { sed -E -e 's/((Header|Query)[A-Za-z]*)\([^)]*\)/\1()/g' -e 's|://[^/@]*@|://|g'; }
    routing() {
        without_secrets | awk '
            { sub(/\r$/, ""); sub(/[[:space:]]+#.*/, ""); line = tolower($0) }
            is_list && line ~ /^[[:space:]]*(-[[:space:]]*)?["'"'"']?[a-z0-9_-]+["'"'"']?,?[[:space:]]*$/ { print "line\t" $0; next }
            is_list && line ~ /^[[:space:]]*\]/ { print "line\t]" }
            { is_list = line ~ /entrypoints[[:space:]]*[:=][[:space:]]*\[?[[:space:]]*$/ }
            line ~ /^[[:space:]]*\[\[?[a-z0-9_.-]+\]\]?[[:space:]]*$/ ||
            line ~ /^[[:space:]]*\[\[?http\.(routers|services)\.[a-z0-9_."@-]+\]\]?[[:space:]]*$/ ||
            line ~ /^[[:space:]]*(-[[:space:]]+)?["'"'"']?[a-z0-9_.@\/-]+["'"'"']?:[[:space:]]*$/ ||
            line ~ /^[[:space:]]*(-[[:space:]]+)?(rule|service|url|address|entrypoints|tls|certresolver)[[:space:]]*[:=]/ { print "line\t" $0 }
        '
    }
    look() {
        if [ -n "$container" ]; then docker exec "$container" "$@"; else as root "$@" || "$@"; fi </dev/null 2>/dev/null
    }
    describe() {
        options="$({
            printf '%s\n' "$args"
            printf '%s\n' "$environment" | sed -nE \
                -e 's/^TRAEFIK_ENTRYPOINTS_([A-Za-z0-9-]+)_ADDRESS=/--entrypoints.\1.address=/p' \
                -e 's/^TRAEFIK_(CONFIGFILE)=/--\1=/p' \
                -e 's/^TRAEFIK_PROVIDERS_FILE_(DIRECTORY|FILENAME)=/--providers.file.\1=/p'
        } | grep -iE '^--(entrypoints\.[^.=]+\.address|providers\.file\.(directory|filename)|configfile)=')"
        option() {
            printf '%s\n' "$options" | awk -v name="--$1=" 'index(tolower($0), name) == 1 { print substr($0, length(name) + 1); exit }'
        }
        content=""
        for path in "$(option configfile)" /etc/traefik/traefik.yml /etc/traefik/traefik.yaml /etc/traefik/traefik.toml; do
            [ -n "$path" ] || continue
            content="$(look cat "$path")"
            [ -n "$content" ] && break
        done
        setting() {
            printf '%s\n' "$content" | sed -nE "s/^[[:space:]]*$1[[:space:]]*[:=][[:space:]]*//p" | sed 's/[[:space:]]#.*//' | head -n 1 | tr -d "\"'\r"
        }
        directory="$(option providers.file.directory)"
        [ -n "$directory" ] || directory="$(setting directory)"
        filename="$(option providers.file.filename)"
        [ -n "$filename" ] || filename="$(setting filename)"
        if [ -n "$container" ]; then
            echo ">>>source:docker:$container"
            published "$container"
        else
            echo ">>>source:${content:+$path}"
        fi
        printf '%s\n' "$options" | awk '/./ { print "option\t" $0 }'
        if [ -n "$content" ]; then
            printf 'file\t%s\n' "$path"
            printf '%s\n' "$content" | routing
        fi
        {
            [ -n "$filename" ] && printf '%s\n' "$filename"
            [ -n "$directory" ] && look find "$directory" -type f
        } | grep -iE '\.(ya?ml|toml)$' | head -n 200 | while IFS= read -r path; do
            printf 'file\t%s\n' "$path"
            look cat "$path" | routing
        done
    }
    found=""
    if command -v docker >/dev/null; then
        for line in $(docker ps --format '{{.Names}}|{{.Image}}' 2>/dev/null | tr ' ' '_'); do
            cimg="$(printf '%s' "${line#*|}" | tr '[:upper:]' '[:lower:]')"
            case "${cimg##*/}" in
                traefik|traefik:*|traefik@*)
                    found=1
                    container="${line%%|*}"
                    args="$(docker inspect --format '{{range .Args}}{{println .}}{{end}}' "$container" 2>/dev/null)"
                    environment="$(docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$container" 2>/dev/null)"
                    describe
                    ;;
            esac
        done
    fi
    container=""
    for dir in /proc/[0-9]*; do
        [ "$(cat "$dir/comm" 2>/dev/null)" = traefik ] || continue
        # The ones in containers were there already...
        grep -qE 'docker|containerd|kubepods|libpod' "$dir/cgroup" 2>/dev/null && continue
        found=1
        args="$(tr '\0' '\n' < "$dir/cmdline" 2>/dev/null)"
        environment="$({ as root cat "$dir/environ" 2>/dev/null || cat "$dir/environ" 2>/dev/null; } | tr '\0' '\n')"
        describe
    done
    if [ -n "$found" ] && command -v docker >/dev/null; then
        for name in $(docker ps --format '{{.Names}}' 2>/dev/null || true); do
            labels="$(docker inspect --format '{{range $k, $v := .Config.Labels}}{{printf "%s=%s\n" $k $v}}{{end}}' "$name" 2>/dev/null |
                grep -iE '^traefik\.(enable|http\.routers\.[^.=]+\.(rule|service|entrypoints|tls(\.certresolver)?)|http\.services\.[^.=]+\.loadbalancer\.server\.port)=' |
                without_secrets)"
            [ -n "$labels" ] || continue
            printf 'container\t%s\t%s\n' "$name" "$(docker inspect --format '{{range $p, $b := .NetworkSettings.Ports}}{{$p}},{{end}}' "$name" 2>/dev/null)"
            printf '%s\n' "$labels" | awk '{ print "label\t" $0 }'
        done
    fi
"#;

/// A container with labels for Traefik.
struct Labelled<'a> {
    name: &'a str,
    /// The first port that it has open, which Traefik takes unless a label says otherwise.
    port: Option<u16>,
    labels: Vec<(&'a str, &'a str)>,
}

pub(super) fn parse(section: &str, context: &Context) -> Option<RawProxy> {
    let mut proxy = RawProxy::new("traefik");
    let mut entrances: BTreeMap<String, u16> = BTreeMap::new();
    let mut settings: Vec<(String, String)> = Vec::new();
    let mut containers: Vec<Labelled> = Vec::new();

    for (source, body) in split_sources(section) {
        let published = published_in(body);
        let mut own = Vec::new();
        let mut file = ("", String::new());

        for line in body.lines() {
            match line.split_once('\t') {
                Some(("option", option)) => own.extend(
                    option
                        .trim_start_matches('-')
                        .split_once('=')
                        .map(|(name, value)| (name.to_lowercase(), value.trim().to_owned())),
                ),
                Some(("file", path)) => {
                    own.extend(settings_in(file.0, &file.1));
                    file = (path, String::new());
                }
                Some(("line", text)) => {
                    file.1.push_str(text);
                    file.1.push('\n');
                }
                Some(("container", container)) => {
                    let (name, ports) = container.split_once('\t').unwrap_or((container, ""));
                    let ports = ports
                        .split(',')
                        .filter_map(|port| port.strip_suffix("/tcp")?.parse().ok());
                    containers.push(Labelled {
                        name,
                        port: ports.min(),
                        labels: Vec::new(),
                    });
                }
                Some(("label", label)) => {
                    if let Some(container) = containers.last_mut() {
                        container.labels.extend(label.split_once('='));
                    }
                }
                _ => {}
            }
        }

        own.extend(settings_in(file.0, &file.1));
        entrances.extend(
            entrances_in(&own)
                .into_iter()
                .filter_map(|(name, port)| Some((name, outside(port, &published)?))),
        );
        settings.extend(own);
        proxy.config_location = proxy.config_location.or(source.filter(|source| !source.is_empty()));
    }

    let mut add = |route: TraefikRoute, target: UpstreamTarget| {
        let port = entrance_of(&route, &entrances);
        proxy.terminates_tls |= route.is_secure;
        proxy.ports.insert(port);
        proxy.rules.push(RawRule {
            host: Some(route.host),
            path: route.path,
            listener_port: port,
            target,
            root: None,
            is_apache_php: false,
        });
    };

    for container in containers {
        for route in routes_of(container.labels) {
            if let Some(port) = route.port.or(container.port) {
                let host = container.name.to_lowercase();
                add(route, UpstreamTarget::Tcp { host, port });
            }
        }
    }
    for route in routes_in(&settings) {
        if let Some(target) = route
            .address
            .as_deref()
            .and_then(|address| context.target_at(address, 80))
        {
            add(route, target);
        }
    }

    proxy.ports.extend(entrances.values());
    proxy.if_used()
}

/// The port that visitors come in at, which is the one for HTTPS when there are several.
fn entrance_of(route: &TraefikRoute, entrances: &BTreeMap<String, u16>) -> u16 {
    let usual = if route.is_secure { 443 } else { 80 };
    let named: Vec<u16> = route
        .entrances
        .iter()
        .filter_map(|name| entrances.get(name).copied())
        .collect();
    // Without a name, a rule is for all of them...
    let ports = if named.is_empty() {
        entrances.values().copied().collect()
    } else {
        named
    };

    [usual, 443]
        .into_iter()
        .find(|port| ports.contains(port))
        .or(ports.first().copied())
        .unwrap_or(usual)
}
