//! Discovers reverse proxies, listening services, apps, and databases on a Linux server from one
//! read-only SSH script.

mod haproxy;
mod traefik;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::ops::RangeInclusive;

use laravel::db;
use serde::{Deserialize, Serialize};

use crate::sources::{ObservedIngress, databases, is_local_host, is_public};

pub(super) const MARKER: &str = "---layer8-discovery---";

/// The kinds of databases with the port that they listen at in a container, and what their program on a
/// server is called.
const ENGINES: [(&str, u16, &[&str]); 4] = [
    ("postgresql", 5432, &["postgres"]),
    ("mysql", 3306, &["mysqld", "mariadbd"]),
    ("mariadb", 3306, &["mysqld", "mariadbd"]),
    ("redis", 6379, &["redis-server", "valkey-server"]),
];

const SCRIPT: &str = r#"
echo "---layer8-discovery---"
{
@tools
extract_db_name() {
    awk '
        function clean(v) {
            gsub(/^[[:space:]"'"'"']+|[[:space:]"'"'"'\r]+$/, "", v)
            if (v ~ /^[A-Za-z0-9_][A-Za-z0-9_.-]*$/) {
                lv = tolower(v)
                if (lv != "postgres" && lv != "mysql" && lv != "sys" && lv != "information_schema" && lv != "performance_schema" && lv != "sqlite" && lv != "database") {
                    print v
                }
            }
        }
        function from_url(v) {
            gsub(/^[[:space:]"'"'"']+|[[:space:]"'"'"'\r]+$/, "", v)
            if (v ~ /^[A-Za-z0-9+.-]+:\/\/[^\/]+\//) {
                sub(/^[A-Za-z0-9+.-]+:\/\/[^\/]+\//, "", v)
                sub(/[?#].*$/, "", v)
                clean(v)
            }
        }
        /^[[:space:]]*(export[[:space:]]+)?(DB_DATABASE|POSTGRES_DB|MYSQL_DATABASE|MARIADB_DATABASE)=/ {
            sub(/^[^=]*=/, "")
            clean($0)
        }
        /^[[:space:]]*(export[[:space:]]+)?DATABASE_URL=/ {
            sub(/^[^=]*=/, "")
            from_url($0)
        }
    ' 2>/dev/null
}
published() {
    docker inspect --format '{{range $p, $b := .NetworkSettings.Ports}}{{range $b}}{{println $p .HostPort}}{{end}}{{end}}' "$1" 2>/dev/null |
        sort -u | awk 'NF == 2 { print "published\t" $1 "\t" $2 }'
}

echo "===listeners==="
{
    tcp_out="$(as root ss -tlnp 2>/dev/null || ss -tlnp 2>/dev/null || ss -tln 2>/dev/null || true)"
    printf '%s\n' "$tcp_out"
    { as root ss -xlnp 2>/dev/null || ss -xlnp 2>/dev/null || ss -xln 2>/dev/null || true; } | grep -E '/(var/)?run/.*\.sock|/tmp/.*\.sock' || true
    pids="$(printf '%s\n' "$tcp_out" | grep -oE 'pid=[0-9]+' | cut -d= -f2 | sort -u || true)"
    for pid in $pids; do
        [ -d "/proc/$pid" ] || continue
        comm="$(cat "/proc/$pid/comm" 2>/dev/null || true)"
        exe="$(readlink "/proc/$pid/exe" 2>/dev/null || true)"
        cwd="$(readlink "/proc/$pid/cwd" 2>/dev/null || true)"
        printf 'proc\t%s\t%s\t%s\t%s\n' "$pid" "$comm" "$exe" "$cwd"
    done
    ip -o addr show 2>/dev/null | awk '{ sub(/\/.*/, "", $4); print "own\t" $4 }'
} 2>/dev/null || true

echo "===docker==="
{
    if command -v docker >/dev/null; then
        for name in $(docker ps --format '{{.Names}}' 2>/dev/null || true); do
            info="$(docker inspect --format '{{.Name}}	{{.Config.Image}}	{{range .NetworkSettings.Networks}}{{.IPAddress}},{{end}}	{{range $p, $b := .NetworkSettings.Ports}}{{if $b}}{{range $b}}{{.HostIp}}:{{.HostPort}}->{{$p}},{{end}}{{end}}{{end}}' "$name" 2>/dev/null || true)"
            [ -n "$info" ] && printf 'container\t%s\n' "${info#/}"
            docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$name" 2>/dev/null | extract_db_name | sort -u | while IFS= read -r db; do
                [ -n "$db" ] && printf 'container_db\t%s\t%s\n' "$name" "$db"
            done
        done
    fi
} 2>/dev/null || true

echo "===nginx==="
{
    if [ -d /etc/nginx ]; then
        echo ">>>source:/etc/nginx"
        { as root nginx -T 2>/dev/null || nginx -T 2>/dev/null || cat /etc/nginx/nginx.conf /etc/nginx/conf.d/*.conf /etc/nginx/sites-enabled/* 2>/dev/null || true; }
    fi
    if command -v docker >/dev/null; then
        for line in $(docker ps --format '{{.Names}}|{{.Image}}' 2>/dev/null | tr ' ' '_'); do
            cname="${line%%|*}"
            cimg="$(printf '%s' "${line#*|}" | tr '[:upper:]' '[:lower:]')"
            lcname="$(printf '%s' "$cname" | tr '[:upper:]' '[:lower:]')"
            case "$cname:$cimg:$lcname" in
                *nginx*|*openresty*)
                    echo ">>>source:docker:$cname"
                    docker exec "$cname" nginx -T 2>/dev/null || true
                    ;;
            esac
        done
    fi
} 2>/dev/null || true

echo "===caddy==="
{
    if [ -r /etc/caddy/Caddyfile ]; then
        echo ">>>source:/etc/caddy/Caddyfile"
        cat /etc/caddy/Caddyfile 2>/dev/null || true
    fi
    if command -v docker >/dev/null; then
        for line in $(docker ps --format '{{.Names}}|{{.Image}}' 2>/dev/null | tr ' ' '_'); do
            cname="${line%%|*}"
            cimg="$(printf '%s' "${line#*|}" | tr '[:upper:]' '[:lower:]')"
            lcname="$(printf '%s' "$cname" | tr '[:upper:]' '[:lower:]')"
            case "$cimg:$lcname" in
                *caddy*)
                    echo ">>>source:docker:$cname"
                    docker exec "$cname" cat /etc/caddy/Caddyfile 2>/dev/null || true
                    ;;
            esac
        done
    fi
} 2>/dev/null || true

echo "===apache==="
{
    if [ -d /etc/apache2/sites-enabled ]; then
        echo ">>>source:/etc/apache2/sites-enabled"
        cat /etc/apache2/sites-enabled/* 2>/dev/null || true
    elif [ -d /etc/httpd/conf.d ]; then
        echo ">>>source:/etc/httpd/conf.d"
        cat /etc/httpd/conf.d/*.conf 2>/dev/null || true
    fi
} 2>/dev/null || true

echo "===haproxy==="
{
@haproxy
} 2>/dev/null || true

echo "===traefik==="
{
@traefik
} 2>/dev/null || true

echo "===cloudflared==="
{
    uuid='[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}'
    option() {
        printf '%s\n' "$args" | awk -v name="--$1" '
            $0 == name { getline; print; exit }
            index($0, name "=") == 1 { print substr($0, length(name) + 2); exit }
        '
    }
    variable() { printf '%s\n' "$environment" | sed -n "s/^$1=//p" | head -n 1; }
    # A program in a container sees other files...
    file() { as root cat "/proc/$pid/root$1" 2>/dev/null || cat "$1" 2>/dev/null; }
    # The token is a password, so nothing leaves the server but the ID of the tunnel in it...
    tunnel_in() { printf '%s\n' "$1" | base64 -d 2>/dev/null | grep -oE "\"t\":\"$uuid\"" | grep -oE "$uuid"; }
    for dir in /proc/[0-9]*; do
        [ "$(cat "$dir/comm" 2>/dev/null)" = cloudflared ] || continue
        pid="${dir##*/}"
        args="$(tr '\0' '\n' < "$dir/cmdline" 2>/dev/null)"
        environment="$({ as root cat "$dir/environ" 2>/dev/null || cat "$dir/environ" 2>/dev/null; } | tr '\0' '\n')"
        token="$(option token)"
        [ -n "$token" ] || token="$(variable TUNNEL_TOKEN)"
        token_file="$(option token-file)"
        [ -n "$token_file" ] || token_file="$(variable TUNNEL_TOKEN_FILE)"
        [ -n "$token" ] || [ -z "$token_file" ] || token="$(file "$token_file")"
        if [ -n "$token" ]; then
            tunnel="$(tunnel_in "$token")"
            [ -n "$tunnel" ] && printf 'daemon\t%s\t\n' "$tunnel"
            continue
        fi
        home="$(variable HOME)"
        config="$(option config)"
        [ -n "$config" ] || config="$(variable TUNNEL_CONFIG)"
        content=""
        for path in "$config" "${home:-/root}/.cloudflared/config.yml" "${home:-/root}/.cloudflared/config.yaml" \
            /etc/cloudflared/config.yml /etc/cloudflared/config.yaml /usr/local/etc/cloudflared/config.yml; do
            [ -n "$path" ] || continue
            content="$(file "$path")"
            [ -n "$content" ] && break
        done
        setting() { printf '%s\n' "$content" | sed -n "s/^$1:[[:space:]]*//p" | head -n 1 | tr -d "\"'\r"; }
        # The name comes last, unless that is a command or the value of an option...
        tunnel="$(printf '%s\n' "$args" | awk '
            /^run$/ { is_run = 1; name = ""; next }
            is_run { name = (/^-/ || before ~ /^--[^=]*$/) ? "" : $0 }
            { before = $0 }
            END { print name }
        ')"
        [ -n "$tunnel" ] || tunnel="$(setting tunnel)"
        credentials="$(option credentials-file)"
        [ -n "$credentials" ] || credentials="$(option cred-file)"
        [ -n "$credentials" ] || credentials="$(setting credentials-file)"
        if [ -n "$credentials" ] && ! printf '%s' "$tunnel" | grep -qE "^$uuid$"; then
            id="$(printf '%s' "${credentials##*/}" | grep -oE "$uuid")"
            [ -n "$id" ] || id="$(file "$credentials" | grep -oE "\"TunnelID\":\"$uuid\"" | grep -oE "$uuid")"
            tunnel="${id:-$tunnel}"
        fi
        [ -n "$tunnel" ] || continue
        printf 'daemon\t%s\t%s\n' "$tunnel" "${content:+$path}"
        printf '%s\n' "$content" | awk '
            /^[[:space:]]*(-[[:space:]]+)?(ingress|hostname|path|service):/ { print "config\t" $0; next }
            match($0, /^[[:space:]]*-/) { print "config\t" substr($0, 1, RLENGTH) }
        '
    done
} 2>/dev/null || true

echo "===approots==="
{
    seen_dirs=""
    add_dir() {
        d="$1"
        [ -d "$d" ] || return 0
        case " $seen_dirs " in *" $d "*) return 0 ;; esac
        seen_dirs="$seen_dirs $d"
        fw=""
        if [ -f "$d/artisan" ]; then fw="laravel"
        elif [ -f "$d/wp-config.php" ]; then fw="wordpress"
        elif [ -f "$d/spark" ]; then fw="codeigniter"
        elif [ -f "$d/manage.py" ]; then fw="django"
        elif [ -d "$d/.next" ] || [ -f "$d/next.config.js" ] || [ -f "$d/next.config.mjs" ] || [ -f "$d/next.config.ts" ]; then fw="nextjs"
        fi
        dbs=""
        if [ -r "$d/.env" ]; then
            dbs="$(extract_db_name < "$d/.env" | sort -u | paste -sd, - || true)"
        elif [ -r "$d/wp-config.php" ]; then
            dbs="$(sed -nE "s/.*define\([[:space:]]*['\"]DB_NAME['\"][[:space:]]*,[[:space:]]*['\"]([A-Za-z0-9_][A-Za-z0-9_.-]*)['\"].*/\1/p" "$d/wp-config.php" 2>/dev/null | sort -u | paste -sd, - || true)"
        fi
        if [ -n "$fw" ] || [ -n "$dbs" ]; then
            printf 'approot\t%s\t%s\t%s\n' "$d" "$fw" "$dbs"
        fi
    }
    for base in /var/www /srv /opt; do
        [ -d "$base" ] || continue
        for d in "$base"/*; do
            [ -d "$d" ] || continue
            add_dir "$d"
            case "$d" in */public|*/current) add_dir "${d%/*}" ;; esac
        done
    done
    if [ -n "$pids" ]; then
        for pid in $pids; do
            cwd="$(readlink "/proc/$pid/cwd" 2>/dev/null || true)"
            [ -n "$cwd" ] && [ "$cwd" != "/" ] || continue
            add_dir "$cwd"
            case "$cwd" in */public|*/current) add_dir "${cwd%/*}" ;; esac
        done
    fi
} 2>/dev/null || true

echo "===databases==="
{
@databases
    if command -v pgrep >/dev/null; then
        if pgrep -x redis-server >/dev/null 2>&1 || pgrep -x valkey-server >/dev/null 2>&1; then
            printf 'redis\tnative\n'
        fi
    fi
    if command -v docker >/dev/null; then
        for line in $(docker ps --format '{{.Names}}|{{.Image}}' 2>/dev/null | tr ' ' '_'); do
            cname="${line%%|*}"
            cimg="$(printf '%s' "${line#*|}" | tr '[:upper:]' '[:lower:]')"
            case "$cimg" in
                *redis*|*valkey*) printf 'redis\t%s\n' "$cname" ;;
            esac
        done
    fi
} 2>/dev/null || true

echo "===firewall==="
{
    # Fail2ban only shuts out single visitors...
    iptables_blocks() {
        awk '
            $1 == "-P" && $3 != "ACCEPT" { found = 1 }
            $1 == "-A" {
                target = ""
                for (i = 3; i < NF; i++) if ($i == "-j" || $i == "-g") target = $(i + 1)
                if (target != "" && target !~ /^(ACCEPT|RETURN|LOG)$/ && target !~ /^f2b-/) found = 1
            }
            END { exit !found }
        '
    }
    nft_blocks() {
        awk -v hook="$1" -v skipped="$2" '
            $1 == "table" { table = $2 " " $3 }
            $1 == "chain" { chain = $2; hooked = 0 }
            $0 ~ ("hook " hook "[ ;]") { hooked = (table !~ skipped) && (chain !~ /^f2b-/) }
            hooked && $1 == "}" { hooked = 0 }
            hooked && /(^|[ \t])(drop|reject|queue)([ \t;,]|$)/ { found = 1 }
            hooked { for (i = 1; i < NF; i++) if (($i == "jump" || $i == "goto") && $(i + 1) !~ /^f2b-/) found = 1 }
            END { exit !found }
        '
    }
    is_there() { command -v "$1" >/dev/null || [ -d "/sys/module/$2" ]; }
    is_read=""
    is_nft_read=""
    is_unsure=""
    if rules="$(as root iptables -S INPUT 2>/dev/null)"; then
        is_read=1
        printf '%s\n' "$rules" | iptables_blocks && is_unsure=1
    elif is_there iptables ip_tables; then
        is_unsure=1
    fi
    # Lists of blocked addresses can be long, but older versions can't leave them out...
    if ruleset="$(as root nft -t list ruleset 2>/dev/null || as root nft list ruleset 2>/dev/null)"; then
        is_read=1
        is_nft_read=1
        printf '%s\n' "$ruleset" | nft_blocks '(input|ingress)' '^(ip6|arp) |^[^ ]+ f2b-' && is_unsure=1
    elif is_there nft nf_tables; then
        is_unsure=1
    fi
    if [ -n "$is_read" ] && [ -z "$is_unsure" ]; then printf 'server\topen\n'; fi
    as root ufw status 2>/dev/null | awk '
        { sub(/ +#.*$/, "") }
        /^Status: active/ { is_active = 1 }
        !is_active || $NF != "Anywhere" { next }
        {
            to = ""
            for (i = 1; i < NF && $i !~ /^(ALLOW|DENY|REJECT|LIMIT)$/; i++) to = to (to == "" ? "" : " ") $i
            if ($(i + 1) ~ /^(OUT|FWD)$/) next
            decision = ($i == "DENY" || $i == "REJECT") ? "denied" : "allowed"
            if (to ~ /^[0-9][0-9,:]*(\/(tcp|udp))?$/) { print decision "\t" to; next }
            # The first rule for a port counts, and this one can be for many...
            if (decision == "denied") exit
        }
    '
    # Docker passes the ports that containers publish around the rules for incoming requests...
    is_filtered=""
    if rules="$(as root iptables -S DOCKER-USER 2>/dev/null)"; then
        printf '%s\n' "$rules" | iptables_blocks && is_filtered=1
    else
        is_filtered=1
    fi
    if [ -n "$is_nft_read" ]; then
        printf '%s\n' "$ruleset" | nft_blocks '(forward|ingress)' '^ip6 |^ip filter$|^[^ ]+ f2b-' && is_filtered=1
    elif is_there nft nf_tables; then
        is_filtered=1
    fi
    if [ -n "$is_filtered" ]; then printf 'containers\tfiltered\n'; fi
} 2>/dev/null || true
} </dev/null 2>/dev/null || true
true
"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct ServerDiscovery {
    /// False when reading legacy rows or minimal SSH outputs lacking `---layer8-discovery---`.
    pub scanned: bool,
    pub proxies: Vec<ObservedProxy>,
    pub workloads: Vec<ObservedWorkload>,
    pub stores: Vec<ObservedStore>,
    /// The programs that keep a tunnel to Cloudflare open.
    pub tunnels: Vec<ObservedDaemon>,
    /// Everything that a tunnel can send requests to, when there is one.
    pub endpoints: Vec<ObservedEndpoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedDaemon {
    /// The ID of its tunnel, or the name when only that is known here.
    pub tunnel: String,
    pub config_location: Option<String>,
    /// Its rules, or `None` when they are kept at Cloudflare.
    pub ingress: Option<Vec<ObservedIngress>>,
}

/// A program that listens on a server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedEndpoint {
    /// `localhost`, or the name or address of a container.
    pub host: String,
    /// Any port, when it's a container.
    pub port: Option<u16>,
    pub runtime_kind: String,
    pub framework_kind: Option<String>,
    pub databases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedProxy {
    pub program: String,
    pub config_location: Option<String>,
    pub terminates_tls: bool,
    pub ports: Vec<u16>,
    pub rules: Vec<ObservedRule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedRule {
    pub match_host: Option<String>,
    pub match_path: Option<String>,
    pub listener_port: u16,
    pub target_port: Option<u16>,
    pub target_service: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedWorkload {
    pub service_name: String,
    pub framework_kind: Option<String>,
    pub runtime_kind: String,
    pub listen_address: Option<String>,
    pub listen_port: Option<u16>,
    pub socket: Option<String>,
    #[serde(default)]
    pub databases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedStore {
    pub kind: String,
    /// What people call it, when that isn't the name of its container.
    #[serde(default)]
    pub name: Option<String>,
    pub container: Option<String>,
    pub resources: Vec<ObservedResource>,
    /// The port of the server that lets anyone in to it, which Layer8 got in at itself.
    #[serde(default)]
    pub open_port: Option<u16>,
}

impl ObservedStore {
    /// What tells it apart from other stores on the same server.
    pub fn label(&self) -> Option<&str> {
        self.name.as_deref().or(self.container.as_deref())
    }

    /// The port that it listens at inside its container, unless someone changed it.
    pub fn usual_port(&self) -> Option<u16> {
        self.engine().map(|(port, _)| port)
    }

    fn engine(&self) -> Option<(u16, &'static [&'static str])> {
        let engine = ENGINES.iter().find(|(kind, _, _)| *kind == self.kind);

        engine.map(|(_, port, programs)| (*port, *programs))
    }
}

/// Whether anyone reaches a program that listens at an address, as long as the server has a public address.
pub fn is_open_address(address: &str) -> bool {
    address
        .parse::<Ipv4Addr>()
        .is_ok_and(|ip| ip.is_unspecified() || is_public(address))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservedResource {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Default)]
struct Context {
    /// The addresses of the server itself.
    own: Vec<String>,
    tcp: Vec<TcpListener>,
    unix: Vec<UnixListener>,
    procs: HashMap<u32, ProcInfo>,
    containers: Vec<DockerContainer>,
    approots: HashMap<String, AppRoot>,
    firewall: Firewall,
}

/// What the firewall of a server lets through, as far as it could be read.
#[derive(Debug, Default)]
struct Firewall {
    /// Nothing filters requests to the server itself.
    is_open: bool,
    /// The ports that `ufw` lets anyone in at or not, of which the first rule for a port counts.
    rules: Vec<(RangeInclusive<u16>, bool)>,
    /// Something may filter requests to the ports that containers publish.
    filters_containers: bool,
}

#[derive(Debug)]
struct TcpListener {
    address: String,
    port: u16,
    pid: Option<u32>,
    comm: Option<String>,
}

#[derive(Debug)]
struct UnixListener {
    path: String,
    pid: Option<u32>,
    comm: Option<String>,
}

#[derive(Debug)]
struct ProcInfo {
    comm: String,
    exe: String,
    cwd: String,
}

#[derive(Debug)]
struct DockerContainer {
    name: String,
    image: String,
    ips: Vec<String>,
    port_maps: Vec<PortMap>,
    databases: Vec<String>,
}

#[derive(Debug)]
struct PortMap {
    host_ip: String,
    host_port: u16,
    /// The port inside the container with its protocol, such as `5432/tcp`.
    inside: String,
}

#[derive(Debug, Clone)]
struct AppRoot {
    dir: String,
    framework: Option<String>,
    databases: Vec<String>,
}

#[derive(Debug, Clone)]
enum UpstreamTarget {
    Tcp {
        host: String,
        port: u16,
    },
    Unix(String),
    Static,
    /// On another server, so that nothing is known about it here.
    Elsewhere {
        port: u16,
    },
}

#[derive(Debug, Clone)]
struct RawRule {
    /// `None` when it's for any host.
    host: Option<String>,
    path: Option<String>,
    listener_port: u16,
    target: UpstreamTarget,
    root: Option<String>,
    is_apache_php: bool,
}

struct RawProxy {
    program: String,
    config_location: Option<String>,
    terminates_tls: bool,
    ports: BTreeSet<u16>,
    rules: Vec<RawRule>,
}

impl RawProxy {
    fn new(program: &str) -> Self {
        Self {
            program: program.to_owned(),
            config_location: None,
            terminates_tls: false,
            ports: BTreeSet::new(),
            rules: Vec::new(),
        }
    }

    fn if_used(self) -> Option<Self> {
        (!self.ports.is_empty() || !self.rules.is_empty()).then_some(self)
    }
}

impl Firewall {
    fn lets_in_at(&self, port: u16) -> bool {
        let rule = self.rules.iter().find(|(ports, _)| ports.contains(&port));

        self.is_open || rule.is_some_and(|(_, lets_in)| *lets_in)
    }
}

impl Context {
    /// The port at which anyone gets in to a data store, as far as the server says so.
    fn open_port(&self, store: &ObservedStore) -> Option<u16> {
        let (usual_port, programs) = store.engine()?;

        if let Some(name) = &store.container {
            // Docker passes published ports around the filter of the server, but not around its own...
            if self.firewall.filters_containers {
                return None;
            }

            let container = self.containers.iter().find(|container| container.name == *name)?;
            let inside = format!("{usual_port}/tcp");
            // An app can hold a database too and only publish its website...
            let mut published = container.port_maps.iter().filter(|map| map.inside == inside);

            return published
                .find(|map| is_open_address(&map.host_ip))
                .map(|map| map.host_port);
        }

        self.tcp
            .iter()
            .filter(|listener| listener.comm.as_deref().is_some_and(|comm| programs.contains(&comm)))
            .filter(|listener| is_open_address(&listener.address))
            .map(|listener| listener.port)
            .find(|port| self.firewall.lets_in_at(*port))
    }

    /// Where an address leads to from a proxy that is often in front of other servers.
    fn target_at(&self, address: &str, usual_port: u16) -> Option<UpstreamTarget> {
        let address = ["ipv4@", "ipv6@", "unix@"]
            .iter()
            .find_map(|kind| address.strip_prefix(kind))
            .unwrap_or(address);

        if address.starts_with('/') {
            return Some(UpstreamTarget::Unix(address.to_owned()));
        }

        let address = address.replace("h2c://", "http://");
        let target = parse_endpoint(&address).or_else(|| parse_endpoint(&format!("{address}:{usual_port}")))?;
        let UpstreamTarget::Tcp { host, port } = target else {
            return Some(target);
        };
        let is_here = self.own.contains(&host) || host == "host.docker.internal";
        let is_contained = || find_container(self, &host, port).is_some();

        Some(if is_here {
            UpstreamTarget::Tcp {
                host: "127.0.0.1".to_owned(),
                port,
            }
        } else if !is_local_host(&host) && host.contains(['.', ':']) && !is_contained() {
            UpstreamTarget::Elsewhere { port }
        } else {
            UpstreamTarget::Tcp { host, port }
        })
    }
}

pub(super) fn script() -> String {
    SCRIPT
        .replace("@tools", databases::TOOLS)
        .replace("@databases", &databases::discovery_script())
        .replace("@haproxy", haproxy::SCRIPT)
        .replace("@traefik", traefik::SCRIPT)
}

pub fn parse_discovery(text: &str) -> ServerDiscovery {
    let sections = split_sections(text);
    let context = parse_context(&sections);
    let mut stores = parse_stores(sections.get("databases").copied().unwrap_or_default());

    for store in &mut stores {
        store.open_port = context.open_port(store);
    }

    let mut raw_proxies = Vec::new();
    raw_proxies.extend(parse_nginx(sections.get("nginx").copied().unwrap_or_default()));
    raw_proxies.extend(parse_caddy(sections.get("caddy").copied().unwrap_or_default()));
    raw_proxies.extend(parse_apache(sections.get("apache").copied().unwrap_or_default()));
    raw_proxies.extend(haproxy::parse(
        sections.get("haproxy").copied().unwrap_or_default(),
        &context,
    ));
    raw_proxies.extend(traefik::parse(
        sections.get("traefik").copied().unwrap_or_default(),
        &context,
    ));

    let mut proxies = Vec::new();
    let mut workloads: BTreeMap<String, ObservedWorkload> = BTreeMap::new();

    for raw in raw_proxies {
        let mut deduped: BTreeMap<_, RawRule> = BTreeMap::new();

        for rule in raw.rules {
            // What is for any host differs by port...
            let port = rule.host.is_none().then_some(rule.listener_port);
            let key = (rule.host.clone(), rule.path.clone(), port);
            match deduped.get(&key) {
                Some(existing) if existing.listener_port == 443 => {}
                _ => {
                    deduped.insert(key, rule);
                }
            }
        }

        let mut rules = Vec::new();

        for rule in deduped.into_values() {
            let (observed_rule, workload) = resolve_rule(&rule, &context);
            rules.push(observed_rule);

            if let Some(workload) = workload {
                workloads
                    .entry(workload.service_name.clone())
                    .and_modify(|existing| merge_workload(existing, &workload))
                    .or_insert(workload);
            }
        }

        if raw.ports.is_empty() && rules.is_empty() {
            continue;
        }

        proxies.push(ObservedProxy {
            program: raw.program,
            config_location: raw.config_location,
            terminates_tls: raw.terminates_tls,
            ports: raw.ports.into_iter().collect(),
            rules,
        });
    }

    let tunnels = parse_tunnels(sections.get("cloudflared").copied().unwrap_or_default());

    ServerDiscovery {
        scanned: true,
        proxies,
        workloads: workloads.into_values().collect(),
        stores,
        endpoints: if tunnels.is_empty() {
            Vec::new()
        } else {
            endpoints_of(&context)
        },
        tunnels,
    }
}

impl ServerDiscovery {
    /// What answers at an address as seen from the server.
    pub fn endpoint(&self, host: &str, port: u16) -> Option<&ObservedEndpoint> {
        let host = if is_local_host(host) { "localhost" } else { host };

        self.endpoints
            .iter()
            .find(|endpoint| endpoint.host.eq_ignore_ascii_case(host) && endpoint.port.is_none_or(|own| own == port))
    }
}

fn parse_tunnels(section: &str) -> Vec<ObservedDaemon> {
    let mut daemons: Vec<ObservedDaemon> = Vec::new();
    let mut config = String::new();
    let finish = |daemons: &mut Vec<ObservedDaemon>, config: &mut String| {
        if let Some(daemon) = daemons.last_mut()
            && daemon.config_location.is_some()
        {
            daemon.ingress = parse_ingress(config);
        }

        config.clear();
    };

    for line in section.lines() {
        if let Some(line) = line.strip_prefix("config\t") {
            config.push_str(line);
            config.push('\n');
        } else if let ["daemon", tunnel, path] = line.split('\t').collect::<Vec<_>>()[..] {
            finish(&mut daemons, &mut config);
            daemons.push(ObservedDaemon {
                tunnel: tunnel.to_owned(),
                config_location: (!path.is_empty()).then(|| path.to_owned()),
                ingress: None,
            });
        }
    }

    finish(&mut daemons, &mut config);

    // Several copies keep the same tunnel open while one of them is being replaced...
    let mut seen = BTreeSet::new();
    daemons.retain(|daemon| seen.insert(daemon.tunnel.clone()));

    daemons
}

/// Reads the list of rules in the settings of `cloudflared`, which has one level of its own.
fn parse_ingress(config: &str) -> Option<Vec<ObservedIngress>> {
    let mut rules: Vec<[Option<&str>; 3]> = Vec::new();
    let mut level = None;
    let mut lines = config.lines();

    lines.find(|line| line.trim_end() == "ingress:")?;

    for line in lines {
        let content = line.trim_start();
        let indent = line.len() - content.len();

        let field = match content.strip_prefix('-') {
            // Lists inside of a rule are about other things...
            Some(_) if level.is_some_and(|level| indent > level) => continue,
            Some(field) => {
                level = Some(indent);
                rules.push([None; 3]);
                field.trim_start()
            }
            None => content,
        };
        let Some((name, value)) = field.split_once(':') else {
            continue;
        };
        let value = value
            .split(" #")
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches(['"', '\'']);
        let (Some(rule), false) = (rules.last_mut(), value.is_empty()) else {
            continue;
        };

        match name {
            "hostname" => rule[0] = Some(value),
            "path" => rule[1] = Some(value),
            "service" => rule[2] = Some(value),
            _ => {}
        }
    }

    let rules = rules
        .into_iter()
        .filter_map(|[hostname, path, service]| ObservedIngress::new(hostname, path, service));

    Some(rules.collect())
}

fn endpoints_of(context: &Context) -> Vec<ObservedEndpoint> {
    let endpoint = |host: &str, port: u16| {
        let rule = RawRule {
            host: Some(String::new()),
            path: None,
            listener_port: port,
            target: UpstreamTarget::Tcp {
                host: host.to_owned(),
                port,
            },
            root: None,
            is_apache_php: false,
        };
        let workload = resolve_rule(&rule, context).1?;

        Some(ObservedEndpoint {
            host: host.to_owned(),
            port: Some(port),
            runtime_kind: workload.runtime_kind,
            framework_kind: workload.framework_kind,
            databases: workload.databases,
        })
    };
    let ports: BTreeSet<u16> = context
        .tcp
        .iter()
        .map(|listener| listener.port)
        .chain(
            context
                .containers
                .iter()
                .flat_map(|c| c.port_maps.iter().map(|m| m.host_port)),
        )
        .collect();
    let local = ports.into_iter().filter_map(|port| endpoint("localhost", port));
    let in_containers = context.containers.iter().flat_map(|container| {
        std::iter::once(&container.name)
            .chain(&container.ips)
            .filter_map(|host| {
                Some(ObservedEndpoint {
                    port: None,
                    ..endpoint(host, 0)?
                })
            })
            .collect::<Vec<_>>()
    });

    local.chain(in_containers).collect()
}

fn split_sections(text: &str) -> HashMap<&str, &str> {
    let mut sections = HashMap::new();
    let mut current: Option<(&str, usize)> = None;
    let mut offset = 0;

    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix("===").and_then(|s| s.strip_suffix("==="))
            && let Some((prev, start)) = current.replace((name, offset + line.len()))
        {
            sections.insert(prev, &text[start..offset]);
        }
        offset += line.len();
    }

    if let Some((prev, start)) = current {
        sections.insert(prev, &text[start..]);
    }

    sections
}

fn parse_context(sections: &HashMap<&str, &str>) -> Context {
    let mut context = Context::default();

    for line in sections.get("listeners").copied().unwrap_or_default().lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("proc\t") {
            let parts: Vec<&str> = rest.split('\t').collect();
            if let [pid, comm, exe, cwd] = parts[..]
                && let Ok(pid) = pid.parse()
            {
                context.procs.insert(
                    pid,
                    ProcInfo {
                        comm: comm.to_owned(),
                        exe: exe.to_owned(),
                        cwd: cwd.to_owned(),
                    },
                );
            }
            continue;
        }

        if let Some(address) = line.strip_prefix("own\t") {
            context.own.push(address.to_owned());
        } else if let Some(unix) = parse_unix_listener(line) {
            context.unix.push(unix);
        } else if let Some(tcp) = parse_tcp_listener(line) {
            context.tcp.push(tcp);
        }
    }

    let mut by_name: HashMap<String, usize> = HashMap::new();
    for line in sections.get("docker").copied().unwrap_or_default().lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["container", name, image, ips, ports] => {
                let ips = ips
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                let port_maps = ports.split(',').filter_map(parse_port_map).collect();
                let idx = context.containers.len();
                by_name.insert(name.to_owned(), idx);
                context.containers.push(DockerContainer {
                    name: name.to_owned(),
                    image: image.to_owned(),
                    ips,
                    port_maps,
                    databases: Vec::new(),
                });
            }
            ["container_db", name, db] => {
                if let Some(&idx) = by_name.get(name)
                    && !context.containers[idx].databases.iter().any(|existing| existing == db)
                {
                    context.containers[idx].databases.push(db.to_owned());
                }
            }
            _ => {}
        }
    }

    for line in sections.get("approots").copied().unwrap_or_default().lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.first() == Some(&"approot")
            && let Some(dir) = fields.get(1).copied().filter(|s| !s.is_empty())
        {
            let framework = fields.get(2).copied().filter(|s| !s.is_empty()).map(str::to_owned);
            let databases = fields
                .get(3)
                .copied()
                .unwrap_or_default()
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            context.approots.insert(
                dir.trim_end_matches('/').to_owned(),
                AppRoot {
                    dir: dir.trim_end_matches('/').to_owned(),
                    framework,
                    databases,
                },
            );
        }
    }

    context.firewall = parse_firewall(sections.get("firewall").copied().unwrap_or_default());

    context
}

fn parse_firewall(section: &str) -> Firewall {
    let mut firewall = Firewall::default();

    for line in section.lines() {
        match line.trim().split('\t').collect::<Vec<_>>()[..] {
            ["server", "open"] => firewall.is_open = true,
            ["containers", "filtered"] => firewall.filters_containers = true,
            [decision @ ("allowed" | "denied"), ports] => {
                let ports = tcp_ports_in(ports).into_iter();
                firewall.rules.extend(ports.map(|ports| (ports, decision == "allowed")));
            }
            _ => {}
        }
    }

    firewall
}

/// Reads ports such as `5432/tcp`, `80,443` or `6000:6007/tcp`, of which none are for TCP when they're for UDP.
fn tcp_ports_in(ports: &str) -> Vec<RangeInclusive<u16>> {
    let (ports, protocol) = ports.split_once('/').unwrap_or((ports, "tcp"));
    if protocol != "tcp" {
        return Vec::new();
    }

    ports
        .split(',')
        .filter_map(|part| {
            let (first, last) = part.split_once(':').unwrap_or((part, part));

            Some(first.parse().ok()?..=last.parse().ok()?)
        })
        .collect()
}

fn parse_tcp_listener(line: &str) -> Option<TcpListener> {
    let mut parts = line.split_whitespace();
    let state = parts.next()?;
    if state != "LISTEN" {
        return None;
    }
    let _recv_q = parts.next()?;
    let _send_q = parts.next()?;
    let local = parts.next()?;
    let (address, port) = split_host_port(local)?;
    let (pid, comm) = parse_ss_user(line);

    Some(TcpListener {
        address,
        port,
        pid,
        comm,
    })
}

fn parse_unix_listener(line: &str) -> Option<UnixListener> {
    let mut parts = line.split_whitespace();
    let first = parts.next()?;
    if first != "u_str" && first != "u_seq" {
        return None;
    }
    let path = line
        .split_whitespace()
        .find(|token| token.starts_with('/') && token.contains(".sock"))?
        .to_owned();
    let (pid, comm) = parse_ss_user(line);

    Some(UnixListener { path, pid, comm })
}

fn parse_ss_user(line: &str) -> (Option<u32>, Option<String>) {
    let Some(start) = line.find("users:((") else {
        return (None, None);
    };
    let tail = &line[start + "users:((".len()..];
    let comm = tail
        .strip_prefix('"')
        .and_then(|s| s.split('"').next())
        .map(str::to_owned);
    let pid = tail
        .split("pid=")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse().ok());

    (pid, comm)
}

fn parse_port_map(token: &str) -> Option<PortMap> {
    let (host_part, container_part) = token.trim().split_once("->")?;
    let (host_ip, host_port) = split_host_port(host_part)?;
    let inside = container_part.trim();
    let _container_port: u16 = inside.split('/').next()?.parse().ok()?;

    Some(PortMap {
        host_ip,
        host_port,
        inside: inside.to_owned(),
    })
}

fn split_host_port(value: &str) -> Option<(String, u16)> {
    let value = value.trim();
    let (host, port_str) = if let Some(rest) = value.strip_prefix('[') {
        let (addr, after) = rest.split_once("]:")?;
        (addr, after)
    } else {
        value.rsplit_once(':')?
    };
    let port = port_str.parse().ok()?;
    let address = match host {
        "*" | "0.0.0.0" => "0.0.0.0",
        "::" | "" => "::",
        other => other,
    };

    Some((address.to_owned(), port))
}

fn parse_stores(section: &str) -> Vec<ObservedStore> {
    let mut stores: Vec<ObservedStore> = databases::parse(section)
        .into_iter()
        .map(|store| ObservedStore {
            kind: store.kind().to_owned(),
            name: None,
            container: store.place.container,
            resources: store
                .databases
                .into_iter()
                .map(|db| ObservedResource {
                    name: db.name,
                    kind: "database".to_owned(),
                })
                .collect(),
            open_port: None,
        })
        .collect();

    for line in section.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if let ["redis", target] = fields[..] {
            let container = (target != "native").then(|| target.to_owned());
            let already = stores
                .iter()
                .any(|store| store.kind == "redis" && store.container == container);
            if !already {
                stores.push(ObservedStore {
                    kind: "redis".to_owned(),
                    name: None,
                    container,
                    resources: vec![ObservedResource {
                        name: "cache".to_owned(),
                        kind: "cache".to_owned(),
                    }],
                    open_port: None,
                });
            }
        }
    }

    stores
}

fn split_sources(text: &str) -> Vec<(Option<String>, &str)> {
    let mut parts = Vec::new();
    let mut current: Option<(Option<String>, usize)> = None;
    let mut offset = 0;

    for line in text.split_inclusive('\n') {
        if let Some(source) = line.trim().strip_prefix(">>>source:") {
            if let Some((prev, start)) = current.replace((Some(source.trim().to_owned()), offset + line.len())) {
                parts.push((prev, &text[start..offset]));
            }
        } else if current.is_none() && !line.trim().is_empty() {
            current = Some((None, offset));
        }
        offset += line.len();
    }

    if let Some((prev, start)) = current {
        parts.push((prev, &text[start..]));
    }

    parts
}

/// The ports of a container, with the ones of the server that lead there.
fn published_in(body: &str) -> HashMap<u16, u16> {
    body.lines()
        .filter_map(|line| {
            let (inside, outside) = line.strip_prefix("published\t")?.split_once('\t')?;

            Some((inside.strip_suffix("/tcp")?.parse().ok()?, outside.trim().parse().ok()?))
        })
        .collect()
}

/// The port of the server for one of a proxy, which only differs when that runs in a container.
fn outside(port: u16, published: &HashMap<u16, u16>) -> Option<u16> {
    if published.is_empty() {
        Some(port)
    } else {
        published.get(&port).copied()
    }
}

fn parse_nginx(section: &str) -> Option<RawProxy> {
    let sources = split_sources(section);
    if sources.is_empty() {
        return None;
    }

    let mut config_location = None;
    let mut terminates_tls = false;
    let mut ports = BTreeSet::new();
    let mut rules = Vec::new();

    for (source, body) in sources {
        if config_location.is_none()
            && let Some(src) = source
        {
            config_location = Some(src);
        }

        let cleaned = strip_comments(body);
        let mut upstreams = HashMap::new();
        let mut server_blocks = Vec::new();
        collect_nginx_blocks(&cleaned, &mut upstreams, &mut server_blocks);

        for block in server_blocks {
            let (block_ports, block_tls, block_rules) = parse_nginx_server(&block, &upstreams);
            ports.extend(block_ports);
            terminates_tls |= block_tls;
            rules.extend(block_rules);
        }
    }

    if ports.is_empty() && rules.is_empty() {
        return None;
    }

    Some(RawProxy {
        program: "nginx".to_owned(),
        config_location,
        terminates_tls,
        ports,
        rules,
    })
}

fn collect_nginx_blocks(text: &str, upstreams: &mut HashMap<String, UpstreamTarget>, servers: &mut Vec<String>) {
    let mut pos = 0;

    while let Some((header, body, next)) = next_brace_block(text, pos) {
        pos = next;
        let directive = header
            .rsplit(';')
            .next()
            .unwrap_or(&header)
            .split_whitespace()
            .collect::<Vec<_>>();
        match directive.first().copied() {
            Some("http") => collect_nginx_blocks(&body, upstreams, servers),
            Some("upstream") if directive.len() >= 2 => {
                let name = directive[1];
                for stmt in body.split(';') {
                    let parts: Vec<&str> = stmt.split_whitespace().collect();
                    if parts.len() >= 2
                        && parts[0] == "server"
                        && let Some(target) = parse_endpoint(parts[1])
                    {
                        upstreams.insert(name.to_owned(), target);
                        break;
                    }
                }
            }
            Some("server") => servers.push(body),
            _ => {}
        }
    }
}

fn parse_nginx_server(body: &str, upstreams: &HashMap<String, UpstreamTarget>) -> (BTreeSet<u16>, bool, Vec<RawRule>) {
    let (top, locations) = split_nested_blocks(body);
    let mut ports = BTreeSet::new();
    let mut is_tls = false;
    let mut hosts = Vec::new();
    let mut root: Option<String> = None;
    let mut server_target: Option<UpstreamTarget> = None;
    let mut is_redirect = false;

    for stmt in top.split(';') {
        let tokens: Vec<&str> = stmt.split_whitespace().collect();
        let Some(&directive) = tokens.first() else { continue };

        match directive {
            "listen" => {
                if let Some(addr) = tokens.get(1)
                    && let Some(port) = parse_listen_port(addr)
                {
                    ports.insert(port);
                }
                if tokens.contains(&"ssl") {
                    is_tls = true;
                }
            }
            "server_name" => {
                for &name in &tokens[1..] {
                    if let Some(host) = clean_hostname(name) {
                        hosts.push(host);
                    }
                }
            }
            "ssl_certificate" => is_tls = true,
            "root" => {
                if let Some(&dir) = tokens.get(1) {
                    root = Some(dir.trim_matches(|c| c == '"' || c == '\'').to_owned());
                }
            }
            "proxy_pass" => {
                if let Some(&dest) = tokens.get(1) {
                    server_target = parse_proxy_target(dest, upstreams);
                }
            }
            "fastcgi_pass" => {
                if let Some(&dest) = tokens.get(1) {
                    server_target = parse_endpoint(dest);
                }
            }
            "return"
                if tokens
                    .get(1)
                    .is_some_and(|code| matches!(*code, "301" | "302" | "307" | "308"))
                    && tokens.get(2).is_some_and(|url| url.starts_with("https://")) =>
            {
                is_redirect = true;
            }
            _ => {}
        }
    }

    if hosts.is_empty() {
        return (ports, is_tls, Vec::new());
    }

    let listener_port = if ports.contains(&443) {
        443
    } else {
        ports.iter().copied().next().unwrap_or(80)
    };

    let mut passes = Vec::new();
    let mut leads_to_cpanel = false;

    for (header, loc_body) in locations {
        let header_tokens: Vec<&str> = header.split_whitespace().collect();
        if header_tokens.first() != Some(&"location") {
            continue;
        }
        let path = header_tokens
            .iter()
            .skip(1)
            .find(|tok| !matches!(**tok, "=" | "~" | "~*" | "^~"))
            .map(|p| (*p).to_owned());
        let match_path = path.filter(|p| p != "/" && !p.starts_with("\\.") && !p.contains('('));

        let mut target = None;
        let mut loc_root = root.clone();
        let mut loc_redirect = false;

        for stmt in loc_body.split(';') {
            let tokens: Vec<&str> = stmt.split_whitespace().collect();
            match tokens.first().copied() {
                Some("proxy_pass") => {
                    if let Some(&dest) = tokens.get(1) {
                        target = parse_proxy_target(dest, upstreams);
                    }
                }
                Some("fastcgi_pass") => {
                    if let Some(&dest) = tokens.get(1) {
                        target = parse_endpoint(dest);
                    }
                }
                Some("root") => {
                    if let Some(&dir) = tokens.get(1) {
                        loc_root = Some(dir.trim_matches(|c| c == '"' || c == '\'').to_owned());
                    }
                }
                Some("return")
                    if tokens
                        .get(1)
                        .is_some_and(|code| matches!(*code, "301" | "302" | "307" | "308"))
                        && tokens.get(2).is_some_and(|url| url.starts_with("https://")) =>
                {
                    loc_redirect = true;
                }
                _ => {}
            }
        }

        if loc_redirect && target.is_none() {
            continue;
        }

        match target {
            Some(target) if is_cpanel_program(&target) => leads_to_cpanel = true,
            Some(target) => passes.push((match_path, target, loc_root)),
            None => {}
        }
    }

    // cPanel gives every site that it writes a `mail.` name for mail programs, unless someone made that one...
    if leads_to_cpanel {
        let names = hosts.clone();
        hosts.retain(|host| {
            host.strip_prefix("mail.")
                .is_none_or(|site| !names.iter().any(|name| name == site))
        });
    }

    let mut rules = Vec::new();

    for (path, target, loc_root) in &passes {
        for host in &hosts {
            rules.push(RawRule {
                host: Some(host.clone()),
                path: path.clone(),
                listener_port,
                target: target.clone(),
                root: loc_root.clone(),
                is_apache_php: false,
            });
        }
    }

    if passes.is_empty() && !is_redirect {
        let fallback = server_target.or_else(|| root.as_ref().map(|_| UpstreamTarget::Static));
        if let Some(target) = fallback {
            for host in &hosts {
                rules.push(RawRule {
                    host: Some(host.clone()),
                    path: None,
                    listener_port,
                    target: target.clone(),
                    root: root.clone(),
                    is_apache_php: false,
                });
            }
        }
    }

    (ports, is_tls, rules)
}

fn parse_caddy(section: &str) -> Option<RawProxy> {
    let sources = split_sources(section);
    if sources.is_empty() {
        return None;
    }

    let mut config_location = None;
    let mut terminates_tls = false;
    let mut ports = BTreeSet::new();
    let mut rules = Vec::new();

    for (source, body) in sources {
        if config_location.is_none()
            && let Some(src) = source
        {
            config_location = Some(src);
        }

        let cleaned = strip_comments(body);
        let mut pos = 0;

        while let Some((header, block_body, next)) = next_brace_block(&cleaned, pos) {
            pos = next;
            let header = header.trim();
            // Skip global options block `{ ... }` and named snippets `(name) { ... }`...
            if header.is_empty() || header.starts_with('(') {
                continue;
            }

            let mut hosts = Vec::new();
            let mut is_http_only = false;

            for raw_label in header.split([',', ' ', '\t']) {
                let raw_label = raw_label.trim();
                if raw_label.is_empty() {
                    continue;
                }
                let (http_only, without_scheme) = if let Some(rest) = raw_label.strip_prefix("http://") {
                    (true, rest)
                } else if let Some(rest) = raw_label.strip_prefix("https://") {
                    (false, rest)
                } else {
                    (false, raw_label)
                };
                let host_part = without_scheme.split('/').next().unwrap_or_default();
                let host_part = host_part.split(':').next().unwrap_or_default();
                if let Some(host) = clean_hostname(host_part) {
                    hosts.push(host);
                    is_http_only |= http_only;
                }
            }

            if hosts.is_empty() {
                continue;
            }

            let listener_port = if is_http_only {
                ports.insert(80);
                80
            } else {
                ports.insert(80);
                ports.insert(443);
                terminates_tls = true;
                443
            };

            let (top, nested) = split_nested_blocks(&block_body);
            let mut root = None;
            let mut has_file_server = false;
            let mut found_rule = false;
            let lines = top.lines().chain(nested.iter().flat_map(|(header, _)| header.lines()));

            for line in lines {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                match tokens.first().copied() {
                    Some("root") => {
                        if let Some(path) = tokens.last() {
                            root = Some((*path).trim_matches('"').to_owned());
                        }
                    }
                    Some("file_server") => has_file_server = true,
                    Some("reverse_proxy") => {
                        let (path, target) = parse_caddy_directive(&tokens[1..]);
                        if let Some(target) = target {
                            found_rule = true;
                            for host in &hosts {
                                rules.push(RawRule {
                                    host: Some(host.clone()),
                                    path: path.clone(),
                                    listener_port,
                                    target: target.clone(),
                                    root: root.clone(),
                                    is_apache_php: false,
                                });
                            }
                        }
                    }
                    Some("php_fastcgi") => {
                        let (path, target) = parse_caddy_directive(&tokens[1..]);
                        if let Some(target) = target {
                            found_rule = true;
                            for host in &hosts {
                                rules.push(RawRule {
                                    host: Some(host.clone()),
                                    path: path.clone(),
                                    listener_port,
                                    target: target.clone(),
                                    root: root.clone(),
                                    is_apache_php: false,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }

            if !found_rule
                && has_file_server
                && let Some(root) = root
            {
                for host in &hosts {
                    rules.push(RawRule {
                        host: Some(host.clone()),
                        path: None,
                        listener_port,
                        target: UpstreamTarget::Static,
                        root: Some(root.clone()),
                        is_apache_php: false,
                    });
                }
            }
        }
    }

    if ports.is_empty() && rules.is_empty() {
        return None;
    }

    Some(RawProxy {
        program: "caddy".to_owned(),
        config_location,
        terminates_tls,
        ports,
        rules,
    })
}

fn parse_caddy_directive(tokens: &[&str]) -> (Option<String>, Option<UpstreamTarget>) {
    let mut path = None;
    let mut target = None;

    for &token in tokens {
        if token.starts_with('@') {
            continue;
        }
        if token.starts_with('/') && !token.contains(".sock") {
            path = Some(token.trim_end_matches('*').to_owned()).filter(|p| p != "/");
            continue;
        }
        if let Some(parsed) = parse_endpoint(token) {
            target = Some(parsed);
            break;
        }
    }

    (path, target)
}

fn parse_apache(section: &str) -> Option<RawProxy> {
    let sources = split_sources(section);
    if sources.is_empty() {
        return None;
    }

    let mut config_location = None;
    let mut terminates_tls = false;
    let mut ports = BTreeSet::new();
    let mut rules = Vec::new();

    for (source, body) in sources {
        if config_location.is_none()
            && let Some(src) = source
        {
            config_location = Some(src);
        }

        let cleaned = strip_comments(body);
        let lower = cleaned.to_lowercase();
        let mut search = 0;

        while let Some(rel_start) = lower[search..].find("<virtualhost") {
            let start = search + rel_start;
            let Some(rel_open_end) = cleaned[start..].find('>') else {
                break;
            };
            let header = &cleaned[start + "<virtualhost".len()..start + rel_open_end];
            let body_start = start + rel_open_end + 1;
            let Some(rel_close) = lower[body_start..].find("</virtualhost>") else {
                break;
            };
            let vhost = &cleaned[body_start..body_start + rel_close];
            search = body_start + rel_close + "</virtualhost>".len();

            let port = header.split_whitespace().find_map(parse_listen_port).unwrap_or(80);
            ports.insert(port);

            let mut hosts = Vec::new();
            let mut root = None;
            let mut is_tls = port == 443;
            let mut proxy_rules: Vec<(Option<String>, UpstreamTarget)> = Vec::new();
            let mut socket = None;
            let mut is_redirect = false;

            for line in vhost.lines() {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                let Some(directive) = tokens.first().map(|d| d.to_lowercase()) else {
                    continue;
                };

                match directive.as_str() {
                    "servername" | "serveralias" => {
                        for &name in &tokens[1..] {
                            if let Some(host) = clean_hostname(name) {
                                hosts.push(host);
                            }
                        }
                    }
                    "sslengine" if tokens.get(1).is_some_and(|v| v.eq_ignore_ascii_case("on")) => {
                        is_tls = true;
                    }
                    "documentroot" => {
                        if let Some(&dir) = tokens.get(1) {
                            root = Some(dir.trim_matches('"').to_owned());
                        }
                    }
                    "proxypass" => {
                        if let (Some(&p), Some(&dest)) = (tokens.get(1), tokens.get(2))
                            && dest != "!"
                            && let Some(target) = parse_endpoint(dest)
                        {
                            let path = Some(p.to_owned()).filter(|p| p != "/");
                            proxy_rules.push((path, target));
                        }
                    }
                    "sethandler" => {
                        let joined = tokens[1..].join(" ").trim_matches('"').to_owned();
                        if let Some(rest) = joined.strip_prefix("proxy:unix:")
                            && let Some(sock) = rest.split('|').next()
                        {
                            socket = Some(sock.to_owned());
                        }
                    }
                    "redirect" | "redirectmatch" if tokens.iter().any(|t| t.starts_with("https://")) => {
                        is_redirect = true;
                    }
                    _ => {}
                }
            }

            terminates_tls |= is_tls;

            if hosts.is_empty() {
                continue;
            }

            if !proxy_rules.is_empty() {
                for (path, target) in proxy_rules {
                    for host in &hosts {
                        rules.push(RawRule {
                            host: Some(host.clone()),
                            path: path.clone(),
                            listener_port: port,
                            target: target.clone(),
                            root: root.clone(),
                            is_apache_php: false,
                        });
                    }
                }
            } else if let Some(sock) = socket {
                for host in &hosts {
                    rules.push(RawRule {
                        host: Some(host.clone()),
                        path: None,
                        listener_port: port,
                        target: UpstreamTarget::Unix(sock.clone()),
                        root: root.clone(),
                        is_apache_php: false,
                    });
                }
            } else if !is_redirect && let Some(root_dir) = root {
                for host in &hosts {
                    rules.push(RawRule {
                        host: Some(host.clone()),
                        path: None,
                        listener_port: port,
                        target: UpstreamTarget::Static,
                        root: Some(root_dir.clone()),
                        is_apache_php: true,
                    });
                }
            }
        }
    }

    if ports.is_empty() && rules.is_empty() {
        return None;
    }

    Some(RawProxy {
        program: "apache".to_owned(),
        config_location,
        terminates_tls,
        ports,
        rules,
    })
}

fn resolve_rule(rule: &RawRule, context: &Context) -> (ObservedRule, Option<ObservedWorkload>) {
    let target_port = match rule.target {
        UpstreamTarget::Tcp { port, .. } | UpstreamTarget::Elsewhere { port } => Some(port),
        UpstreamTarget::Unix(_) | UpstreamTarget::Static => None,
    };
    let observed_rule = ObservedRule {
        match_host: rule.host.clone(),
        match_path: rule.path.clone(),
        listener_port: rule.listener_port,
        target_port,
        target_service: rule.host.clone(),
    };
    // Without a host, nobody knows what the app behind it is called...
    let Some(service_name) = rule.host.clone() else {
        return (observed_rule, None);
    };
    let approot = rule.root.as_deref().and_then(|root| find_approot(root, context));

    match &rule.target {
        UpstreamTarget::Tcp { host, port } => {
            let is_local = is_local_host(host);
            let container = find_container(context, host, *port);
            let tcp_listener = if is_local {
                context.tcp.iter().find(|l| l.port == *port)
            } else {
                None
            };

            let mut listen_port = Some(*port);
            let mut listen_address = tcp_listener
                .map(|l| l.address.clone())
                .or_else(|| is_local.then(|| "127.0.0.1".to_owned()));
            let mut runtime_kind = String::new();
            let mut framework_kind = approot.and_then(|a| a.framework.clone());
            let mut databases: BTreeSet<String> = approot
                .map(|a| a.databases.iter().cloned().collect())
                .unwrap_or_default();

            if let Some(container) = container {
                runtime_kind = infer_runtime_from_image(&container.image);
                databases.extend(container.databases.iter().cloned());
                if is_local && let Some(map) = container.port_maps.iter().find(|m| m.host_port == *port) {
                    listen_address = Some(if map.host_ip.is_empty() {
                        "127.0.0.1".to_owned()
                    } else {
                        map.host_ip.clone()
                    });
                }
            } else if let Some(listener) = tcp_listener {
                let proc_info = listener.pid.and_then(|pid| context.procs.get(&pid));
                runtime_kind = infer_runtime_from_proc(listener.comm.as_deref(), proc_info);
                if let Some(proc_info) = proc_info
                    && let Some(cwd_app) = find_approot(&proc_info.cwd, context)
                {
                    if framework_kind.is_none() {
                        framework_kind = cwd_app.framework.clone();
                    }
                    databases.extend(cwd_app.databases.iter().cloned());
                }
            } else if is_local {
                // If the proxy targets a local port that isn't listening, check whether the matching
                // app root's process is listening on a different port so PortMismatch can fire...
                if let Some(matched) = approot
                    && let Some(other_listener) = listener_for_approot(&matched.dir, context)
                {
                    listen_port = Some(other_listener.port);
                    listen_address = Some(other_listener.address.clone());
                    let proc_info = other_listener.pid.and_then(|pid| context.procs.get(&pid));
                    runtime_kind = infer_runtime_from_proc(other_listener.comm.as_deref(), proc_info);
                }
            }

            let workload = ObservedWorkload {
                service_name,
                framework_kind,
                runtime_kind,
                listen_address,
                listen_port,
                socket: None,
                databases: databases.into_iter().collect(),
            };

            (observed_rule, Some(workload))
        }
        UpstreamTarget::Unix(socket) => {
            let unix = context.unix.iter().find(|u| u.path == *socket);
            let proc_info = unix.and_then(|u| u.pid).and_then(|pid| context.procs.get(&pid));
            let runtime_kind = if socket.contains("php") {
                "php_fpm".to_owned()
            } else {
                infer_runtime_from_proc(unix.and_then(|u| u.comm.as_deref()), proc_info)
            };
            let mut framework_kind = approot.and_then(|a| a.framework.clone());
            let mut databases: BTreeSet<String> = approot
                .map(|a| a.databases.iter().cloned().collect())
                .unwrap_or_default();

            if let Some(proc_info) = proc_info
                && let Some(cwd_app) = find_approot(&proc_info.cwd, context)
            {
                if framework_kind.is_none() {
                    framework_kind = cwd_app.framework.clone();
                }
                databases.extend(cwd_app.databases.iter().cloned());
            }

            let workload = ObservedWorkload {
                service_name,
                framework_kind,
                runtime_kind,
                listen_address: None,
                listen_port: None,
                socket: Some(socket.clone()),
                databases: databases.into_iter().collect(),
            };

            (observed_rule, Some(workload))
        }
        UpstreamTarget::Static => {
            let framework_kind = approot.and_then(|a| a.framework.clone());
            let runtime_kind = if rule.is_apache_php && framework_kind.is_some() {
                "php_apache"
            } else {
                "static"
            };
            let databases = approot.map(|a| a.databases.clone()).unwrap_or_default();
            let workload = ObservedWorkload {
                service_name,
                framework_kind,
                runtime_kind: runtime_kind.to_owned(),
                listen_address: None,
                listen_port: None,
                socket: None,
                databases,
            };

            (observed_rule, Some(workload))
        }
        UpstreamTarget::Elsewhere { .. } => (observed_rule, None),
    }
}

fn find_approot<'a>(path: &str, context: &'a Context) -> Option<&'a AppRoot> {
    let clean = path.trim_end_matches('/');
    let parent = clean.strip_suffix("/public").or_else(|| clean.strip_suffix("/current"));

    context
        .approots
        .get(clean)
        .or_else(|| parent.and_then(|p| context.approots.get(p)))
}

fn listener_for_approot<'a>(dir: &str, context: &'a Context) -> Option<&'a TcpListener> {
    context.tcp.iter().find(|listener| {
        let Some(proc_info) = listener.pid.and_then(|pid| context.procs.get(&pid)) else {
            return false;
        };
        let cwd = proc_info.cwd.trim_end_matches('/');
        cwd == dir || cwd.starts_with(&format!("{dir}/"))
    })
}

fn find_container<'a>(context: &'a Context, host: &str, port: u16) -> Option<&'a DockerContainer> {
    context.containers.iter().find(|container| {
        // Docker Swarm numbers the containers of a service, such as `web.1.x7k2`...
        let service = container.name.split('.').next().unwrap_or_default();

        container.name.eq_ignore_ascii_case(host)
            || service.eq_ignore_ascii_case(host)
            || container.ips.iter().any(|ip| ip == host)
            || (is_local_host(host) && container.port_maps.iter().any(|m| m.host_port == port))
    })
}

fn merge_workload(existing: &mut ObservedWorkload, other: &ObservedWorkload) {
    if existing.framework_kind.is_none() {
        existing.framework_kind.clone_from(&other.framework_kind);
    }
    if existing.runtime_kind.is_empty() || (existing.runtime_kind == "static" && !other.runtime_kind.is_empty()) {
        existing.runtime_kind.clone_from(&other.runtime_kind);
    }
    if existing.listen_port.is_none() && existing.socket.is_none() {
        existing.listen_address.clone_from(&other.listen_address);
        existing.listen_port = other.listen_port;
        existing.socket.clone_from(&other.socket);
    }
    for db in &other.databases {
        if !existing.databases.contains(db) {
            existing.databases.push(db.clone());
        }
    }
}

fn infer_runtime_from_image(image: &str) -> String {
    let lower = image.to_lowercase();
    if lower.contains("php") {
        "php_fpm"
    } else if lower.contains("node") || lower.contains("next") || lower.contains("bun") {
        "nodejs"
    } else if lower.contains("python") || lower.contains("django") || lower.contains("gunicorn") {
        "python"
    } else if lower.contains("java") || lower.contains("openjdk") || lower.contains("temurin") {
        "java"
    } else if lower.contains("dotnet") {
        "dotnet"
    } else {
        "docker"
    }
    .to_owned()
}

fn infer_runtime_from_proc(comm: Option<&str>, proc_info: Option<&ProcInfo>) -> String {
    let text = format!(
        "{} {}",
        comm.or_else(|| proc_info.map(|p| p.comm.as_str())).unwrap_or_default(),
        proc_info.map_or("", |p| p.exe.as_str())
    )
    .to_lowercase();

    if text.contains("php-fpm") || text.contains("php") {
        "php_fpm"
    } else if text.contains("node") || text.contains("bun") || text.contains("deno") || text.contains("next-server") {
        "nodejs"
    } else if text.contains("python")
        || text.contains("gunicorn")
        || text.contains("uvicorn")
        || text.contains("granian")
    {
        "python"
    } else if text.contains("java") {
        "java"
    } else if text.contains("dotnet") {
        "dotnet"
    } else {
        ""
    }
    .to_owned()
}

/// The ports at which cPanel's own programs answer on its server, such as cPanel itself at 2082, its
/// webmail at 2095 and its calendars at 2079.
const CPANEL_PORTS: [u16; 11] = [2077, 2078, 2079, 2080, 2082, 2083, 2086, 2087, 2090, 2095, 2096];

/// Whether a proxy passes on to one of cPanel's own programs, which isn't part of anyone's infrastructure.
fn is_cpanel_program(target: &UpstreamTarget) -> bool {
    matches!(target, UpstreamTarget::Tcp { host, port } if is_local_host(host) && CPANEL_PORTS.contains(port))
}

fn parse_proxy_target(raw: &str, upstreams: &HashMap<String, UpstreamTarget>) -> Option<UpstreamTarget> {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    let without_scheme = cleaned
        .strip_prefix("http://")
        .or_else(|| cleaned.strip_prefix("https://"))
        .unwrap_or(cleaned);
    let authority = without_scheme.split('/').next().unwrap_or_default();

    if let Some(upstream) = upstreams.get(authority) {
        return Some(upstream.clone());
    }

    parse_endpoint(cleaned)
}

fn parse_endpoint(raw: &str) -> Option<UpstreamTarget> {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'');

    if let Some(rest) = cleaned.strip_prefix("unix:") {
        let path = rest.trim_start_matches("//");
        let path = path.split(':').next().unwrap_or(path);
        return (!path.is_empty()).then(|| UpstreamTarget::Unix(path.to_owned()));
    }

    let (default_port, without_scheme) = if let Some(rest) = cleaned.strip_prefix("https://") {
        (Some(443), rest)
    } else if let Some(rest) = cleaned.strip_prefix("http://") {
        (Some(80), rest)
    } else {
        (None, cleaned)
    };
    let authority = without_scheme.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('$') {
        return None;
    }

    if let Some((host, port)) = split_host_port(authority) {
        return Some(UpstreamTarget::Tcp {
            host: host.to_lowercase(),
            port,
        });
    }

    default_port.map(|port| UpstreamTarget::Tcp {
        host: authority.to_lowercase(),
        port,
    })
}

fn parse_listen_port(raw: &str) -> Option<u16> {
    let raw = raw.trim();
    if let Some((_, port)) = split_host_port(raw) {
        return Some(port);
    }
    raw.parse().ok()
}

fn clean_hostname(raw: &str) -> Option<String> {
    let host = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim_end_matches('.')
        .to_lowercase();

    if host.is_empty()
        || host == "_"
        || host == "localhost"
        || !host.contains('.')
        || host.starts_with('~')
        || host.contains('$')
        || host.parse::<IpAddr>().is_ok()
    {
        return None;
    }

    let valid = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '*'));
    valid.then_some(host)
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for line in text.lines() {
        let mut in_single = false;
        let mut in_double = false;
        let mut prev = '\0';

        for ch in line.chars() {
            match ch {
                '\'' if !in_double && prev != '\\' => in_single = !in_single,
                '"' if !in_single && prev != '\\' => in_double = !in_double,
                '#' if !in_single && !in_double => break,
                _ => {}
            }
            out.push(ch);
            prev = ch;
        }
        out.push('\n');
    }

    out
}

fn split_nested_blocks(body: &str) -> (String, Vec<(String, String)>) {
    let mut top = String::new();
    let mut nested = Vec::new();
    let mut pos = 0;

    while let Some((header, inner, next)) = next_brace_block(body, pos) {
        if let Some(semi) = header.rfind(';') {
            top.push_str(&header[..=semi]);
            top.push('\n');
            nested.push((header[semi + 1..].trim().to_owned(), inner));
        } else {
            nested.push((header, inner));
        }
        pos = next;
    }

    top.push_str(&body[pos..]);
    (top, nested)
}

fn next_brace_block(text: &str, from: usize) -> Option<(String, String, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    let mut open = None;
    let mut in_single = false;
    let mut in_double = false;

    while i < bytes.len() {
        let ch = bytes[i];
        let escaped = i > from && bytes[i - 1] == b'\\';
        match ch {
            b'\'' if !in_double && !escaped => in_single = !in_single,
            b'"' if !in_single && !escaped => in_double = !in_double,
            b'{' if !in_single && !in_double => {
                open = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }

    let open = open?;
    let header = text[from..open].trim().to_owned();
    let mut depth = 1usize;
    let mut j = open + 1;
    in_single = false;
    in_double = false;

    while j < bytes.len() && depth > 0 {
        let ch = bytes[j];
        let escaped = bytes[j - 1] == b'\\';
        match ch {
            b'\'' if !in_double && !escaped => in_single = !in_single,
            b'"' if !in_single && !escaped => in_double = !in_double,
            b'{' if !in_single && !in_double => depth += 1,
            b'}' if !in_single && !in_double => depth -= 1,
            _ => {}
        }
        j += 1;
    }

    if depth != 0 {
        return None;
    }

    let body = text[open + 1..j - 1].to_owned();
    Some((header, body, j))
}
