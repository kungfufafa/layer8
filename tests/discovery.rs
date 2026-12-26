use std::sync::{Arc, Mutex};

use app::actions::{apply_differences, relate};
use app::graph::{DifferenceKind, Graph, PathStatus, ProblemCode};
use app::models::{
    App, Client, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey,
    EntityType, Hop, HopRule, Ip, Project, RelationType, ServiceKind, Subdomain, Subscription, User, Workload,
};
use app::sources::{PortCheck, parse_discovery};
use laravel::model::create;
use laravel::process::{self, Invocation, ProcessFake};
use laravel::testing::prelude::*;

const BASE_SPECS: &str = "hostname app-vps
cpus 4
memory 8192000
available 4096000
uptime 86400.00 1000.00
system Ubuntu 24.04 LTS
virtualization kvm
address eth0 203.0.113.10/24
disk /dev/vda1 80000000 20000000 /
";

const FULL_DISCOVERY: &str = r#"---layer8-discovery---
===listeners===
State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process
LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:(("node",pid=101,fd=18))
u_str  LISTEN 0      511    /run/php/php8.3-fpm.sock 0 * 12345 users:(("php-fpm8.3",pid=102,fd=7))
proc	101	node	/usr/bin/node	/var/www/web
proc	102	php-fpm8.3	/usr/sbin/php-fpm8.3	/var/www/portal
===docker===
container	api-app	ghcr.io/example/api-node:latest	172.18.0.5,	127.0.0.1:4000->4000/tcp,
container_db	api-app	api_db
container	pg-main	postgres:17	172.18.0.2,	5432/tcp,
===nginx===
>>>source:/etc/nginx
http {
    upstream web_backend {
        server 127.0.0.1:3000;
    }

    server {
        listen 80;
        server_name web.example.com portal.example.com static.example.com;
        return 301 https://$host$request_uri;
    }

    server {
        listen 443 ssl;
        server_name web.example.com;
        ssl_certificate /etc/letsencrypt/live/web.example.com/fullchain.pem;

        location / {
            proxy_pass http://web_backend;
        }
    }

    server {
        listen 443 ssl;
        server_name api.example.com;
        ssl_certificate /etc/letsencrypt/live/api.example.com/fullchain.pem;

        location / {
            proxy_pass http://api-app:4000;
        }
    }

    server {
        listen 443 ssl;
        server_name portal.example.com;
        root /var/www/portal/public;
        ssl_certificate /etc/letsencrypt/live/portal.example.com/fullchain.pem;

        location ~ \.php$ {
            fastcgi_pass unix:/run/php/php8.3-fpm.sock;
        }
    }

    server {
        listen 443 ssl;
        server_name static.example.com;
        root /var/www/static;
        ssl_certificate /etc/letsencrypt/live/static.example.com/fullchain.pem;
    }
}
===caddy===
===apache===
===approots===
approot	/var/www/portal	laravel	portal_db
===databases===
container	pg-main
store	postgres	17.2
database	8192000	portal_db
database	4096000	api_db
store	mysql	8.0.40
database	2048000	legacy_db
redis	native
"#;

fn ssh_with(output: Arc<Mutex<String>>) -> ProcessFake {
    process::fake().with("ssh *", move |_: &Invocation| {
        process::result().output(output.lock().expect("output lock").clone())
    })
}

fn connect_payload() -> serde_json::Value {
    json!({ "host": "203.0.113.10", "port": 22, "username": "root" })
}

#[laravel::test]
async fn ssh_discovery_builds_a_complete_trace_from_nginx_apps_and_databases(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let portal = create!(Subdomain::factory() { hostname: "portal.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &portal,
        record_type: "A",
        target: "203.0.113.10",
    })
    .await?;

    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{FULL_DISCOVERY}")));
    let _ssh = ssh_with(output);

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    let server = ComputeNode::query().first_or_fail().await?;
    let sub = create!(Subscription {
        service_kind: ServiceKind::Vps,
        plan_name: "VPS 8 GB",
        currency: "IDR",
    })
    .await?;
    relate(&sub, RelationType::Covers, &server).await?;

    assert!(Ip::query().filter(Ip::address.eq("203.0.113.10")).exists().await?);
    assert_eq!(Hop::query().count().await?, 1);
    assert_eq!(HopRule::query().count().await?, 4);
    assert_eq!(App::query().count().await?, 4);
    assert_eq!(Workload::query().count().await?, 4);
    assert_eq!(DataStore::query().count().await?, 3);
    assert_eq!(DataResource::query().count().await?, 4);

    let server = ComputeNode::query().first_or_fail().await?;
    let graph = Graph::load().await?;
    assert!(graph.data_stores.iter().all(|store| {
        graph
            .related(store, RelationType::RunsOn)
            .eq([EntityKey::from(&server)])
    }));

    let portal_app = App::query()
        .filter(App::service_name.eq("portal.example.com"))
        .first_or_fail()
        .await?;
    assert_eq!(portal_app.framework_kind.as_deref(), Some("laravel"));

    let portal_db = DataResource::query()
        .filter(DataResource::name.eq("portal_db"))
        .first_or_fail()
        .await?;
    let portal_deployment = Deployment::query()
        .filter(Deployment::app_id.eq(portal_app.id))
        .first_or_fail()
        .await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let problems = graph.problems(&paths);
    let path = graph.path(graph.find::<Subdomain>(portal.id).expect("portal exists"));
    let trace = graph.trace(path.clone(), &problems);

    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(trace.data, [EntityKey::from(&portal_db)]);
    assert_eq!(trace.subscriptions, [EntityKey::from(&sub)]);
    assert!(graph.compare().differences.is_empty());
    assert!(
        graph
            .compare()
            .confirmed
            .contains_key(&EntityKey::from(&portal_deployment))
    );

    let forbidden = [
        ProblemCode::TlsTerminationUnknown,
        ProblemCode::PathIncomplete,
        ProblemCode::ProfileListen,
        ProblemCode::ProfileOwner,
        ProblemCode::ProfilePic,
    ];
    for problem in &problems {
        assert!(!forbidden.contains(&problem.code), "unexpected problem: {problem:?}");
    }

    Ok(())
}

#[laravel::test]
async fn caddy_configs_are_parsed_with_inline_proxy_blocks(_app: Application) -> laravel::Result<()> {
    let text = r#"===listeners===
LISTEN 0 511 127.0.0.1:3000 0.0.0.0:* users:(("node",pid=10,fd=12))
proc	10	node	/usr/bin/node	/srv/app
===caddy===
>>>source:/etc/caddy/Caddyfile
{
    email ops@example.com
}
example.com {
    reverse_proxy 127.0.0.1:3000
}
api.example.com {
    reverse_proxy 127.0.0.1:4000 {
        header_up Host {host}
    }
}
"#;

    let discovery = parse_discovery(text);
    assert!(discovery.scanned);
    assert_eq!(discovery.proxies.len(), 1);
    let caddy = &discovery.proxies[0];
    assert_eq!(caddy.program, "caddy");
    assert!(caddy.terminates_tls);
    assert_eq!(caddy.ports, [80, 443]);
    assert_eq!(caddy.rules.len(), 2);
    assert_eq!(caddy.rules[0].match_host.as_deref(), Some("api.example.com"));
    assert_eq!(caddy.rules[0].target_port, Some(4000));
    assert_eq!(caddy.rules[1].match_host.as_deref(), Some("example.com"));
    assert_eq!(caddy.rules[1].target_port, Some(3000));
    assert_eq!(discovery.workloads.len(), 2);

    Ok(())
}

#[laravel::test]
async fn subsequent_syncs_auto_apply_changes_and_hold_removals(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{FULL_DISCOVERY}")));
    let _ssh = ssh_with(output.clone());

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    // web.example.com changes port 3000 -> 3001, docs.example.com + docs_db are added, static.example.com is removed...
    let updated = FULL_DISCOVERY
        .replace("127.0.0.1:3000", "127.0.0.1:3001")
        .replace(
            "    server {\n        listen 443 ssl;\n        server_name static.example.com;\n        root /var/www/static;\n        ssl_certificate /etc/letsencrypt/live/static.example.com/fullchain.pem;\n    }",
            "    server {\n        listen 443 ssl;\n        server_name docs.example.com;\n        ssl_certificate /etc/letsencrypt/live/docs.example.com/fullchain.pem;\n        location / {\n            proxy_pass http://127.0.0.1:5000;\n        }\n    }",
        )
        .replace(
            "database\t4096000\tapi_db",
            "database\t4096000\tapi_db\ndatabase\t1024000\tdocs_db",
        );
    *output.lock().expect("output lock") = format!("{BASE_SPECS}{updated}");

    app.post("/syncs").acting_as(&user).await.assert_redirect();

    let web_rule = HopRule::query()
        .filter(HopRule::match_host.eq("web.example.com"))
        .first_or_fail()
        .await?;
    assert_eq!(web_rule.target_port, Some(3001));
    assert!(
        App::query()
            .filter(App::service_name.eq("docs.example.com"))
            .exists()
            .await?
    );
    assert!(
        DataResource::query()
            .filter(DataResource::name.eq("docs_db"))
            .exists()
            .await?
    );

    // The removed vhost is kept for confirmation and reported as a problem...
    assert!(
        HopRule::query()
            .filter(HopRule::match_host.eq("static.example.com"))
            .exists()
            .await?
    );
    let graph = Graph::load().await?;
    let differences = graph.compare().differences;
    assert!(
        differences
            .iter()
            .any(|difference| difference.kind == DifferenceKind::Gone
                && difference.label.starts_with("static.example.com @ ")),
        "expected gone static.example.com, got {differences:?}"
    );
    let problems = graph.problems(&graph.paths());
    assert!(problems.iter().any(|problem| {
        problem.code == ProblemCode::DiffersFromProvider && problem.label.starts_with("static.example.com @ ")
    }));

    Ok(())
}

#[laravel::test]
async fn proxy_pointing_at_a_wrong_local_port_reports_port_mismatch(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mismatch = r#"---layer8-discovery---
===listeners===
LISTEN 0 511 127.0.0.1:9000 0.0.0.0:* users:(("node",pid=201,fd=18))
proc	201	node	/usr/bin/node	/var/www/shop
===docker===
===nginx===
>>>source:/etc/nginx
server {
    listen 443 ssl;
    server_name shop.example.com;
    root /var/www/shop/public;
    location / {
        proxy_pass http://127.0.0.1:8080;
    }
}
===caddy===
===apache===
===approots===
approot	/var/www/shop	nextjs	
===databases===
"#;
    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{mismatch}")));
    let _ssh = ssh_with(output);

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    assert!(
        problems.iter().any(|problem| problem.code == ProblemCode::PortMismatch),
        "expected PortMismatch, got {problems:?}"
    );

    Ok(())
}

#[laravel::test]
async fn what_a_server_shows_itself_is_no_mistake(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let websites = r#"---layer8-discovery---
===listeners===
LISTEN 0 511 127.0.0.1:9000 0.0.0.0:* users:(("php-fpm",pid=201,fd=18))
===docker===
===nginx===
>>>source:/etc/nginx
server {
    listen 443 ssl;
    server_name shop.example.com;
    root /var/www/shop/public;
    location ~ \.php$ {
        fastcgi_pass 127.0.0.1:9000;
    }
    location /ws {
        proxy_pass http://127.0.0.1:6001;
    }
}
server {
    listen 443 ssl;
    server_name docs.example.com;
    root /var/www/docs/public;
    location ~ \.php$ {
        fastcgi_pass 127.0.0.1:9000;
    }
}
server {
    listen 80;
    server_name 127.0.0.1;
    location / {
        proxy_pass http://127.0.0.1:9000;
    }
}
===caddy===
===apache===
===approots===
approot	/var/www/shop	laravel	
approot	/var/www/docs	laravel	
===databases===
"#;
    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{websites}")));
    let _ssh = ssh_with(output);

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let names = App::query()
        .order_by(App::service_name)
        .pluck(App::service_name)
        .await?;
    assert_eq!(names, ["docs.example.com", "shop.example.com"]);

    let rule = HopRule::query()
        .filter(HopRule::match_path.eq("/ws"))
        .first_or_fail()
        .await?;
    assert_eq!(rule.target_port, Some(6001));

    let graph = Graph::load().await?;
    let codes: Vec<_> = graph
        .problems(&graph.paths())
        .iter()
        .map(|problem| problem.code)
        .collect();
    assert!(!codes.contains(&ProblemCode::PortMismatch), "{codes:?}");
    assert!(!codes.contains(&ProblemCode::ListenConflict), "{codes:?}");

    Ok(())
}

#[laravel::test]
async fn haproxy_shows_which_host_goes_where(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let balancer = r#"---layer8-discovery---
===listeners===
LISTEN 0 511 127.0.0.1:3000 0.0.0.0:* users:(("node",pid=101,fd=18))
proc	101	node	/usr/bin/node	/srv/shop
own	127.0.0.1
own	10.0.0.2
===haproxy===
>>>source:/etc/haproxy/haproxy.cfg
global
defaults
frontend www
bind *:80
bind :::443 ssl
  acl is_api hdr(host) -i api.example.com api.example.net:443
  acl is_docs req.hdr(host),lower -m end .docs.example.com
  acl is_old path_beg /v1 /v2
  use_backend api_old if is_api is_old
  use_backend api if is_api !is_blocked
  use_backend web if { ssl_fc_sni shop.example.com } { other } || { hdr(host) -i shop.example.net }
  use_backend web if is_docs
  use_backend %[req.hdr(host),lower,map(/etc/haproxy/hosts.map)]
default_backend web
backend api
server api1 10.0.0.5:4000
server api2 10.0.0.6:4000
backend api_old
server spare 10.0.0.7:4000 spare
server old 10.0.0.8:4000
backend web
server web1 10.0.0.2:3000
listen stats
bind *:8404
peers
server lb1 10.0.0.2:1024
===approots===
approot	/srv/shop	nextjs	
===databases===
"#;
    let discovery = parse_discovery(balancer);
    let haproxy = &discovery.proxies[0];
    assert_eq!(haproxy.ports, [80, 443]);
    assert!(haproxy.terminates_tls);

    let rules: Vec<_> = haproxy
        .rules
        .iter()
        .map(|rule| (rule.match_host.as_deref(), rule.match_path.as_deref(), rule.target_port))
        .collect();
    assert_eq!(
        rules,
        [
            (None, None, Some(3000)),
            (Some("*.docs.example.com"), None, Some(3000)),
            (Some("api.example.com"), None, Some(4000)),
            (Some("api.example.com"), Some("/v1"), Some(4000)),
            (Some("api.example.com"), Some("/v2"), Some(4000)),
            (Some("api.example.net"), None, Some(4000)),
            (Some("api.example.net"), Some("/v1"), Some(4000)),
            (Some("api.example.net"), Some("/v2"), Some(4000)),
            (Some("shop.example.com"), None, Some(3000)),
            (Some("shop.example.net"), None, Some(3000)),
        ]
    );

    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{balancer}")));
    let _ssh = ssh_with(output);

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    // The API is on other servers, which know themselves what runs there...
    let names = App::query()
        .order_by(App::service_name)
        .pluck(App::service_name)
        .await?;
    assert_eq!(names, ["*.docs.example.com", "shop.example.com", "shop.example.net"]);

    let hop = Hop::query().first_or_fail().await?;
    assert_eq!(hop.name, "haproxy (app-vps)");
    assert_eq!(hop.config_location.as_deref(), Some("/etc/haproxy/haproxy.cfg"));
    assert_eq!(HopRule::query().count().await?, 10);

    let shop = Workload::query()
        .filter(Workload::listen_port.eq(3000))
        .first_or_fail()
        .await?;
    assert_eq!(shop.runtime_kind, "nodejs");
    assert!(Graph::load().await?.compare().differences.is_empty());

    Ok(())
}

#[laravel::test]
async fn haproxy_in_a_container_is_reached_at_the_ports_of_the_server(_app: Application) -> laravel::Result<()> {
    let discovery = parse_discovery(
        "===docker===
container	web	ghcr.io/example/node:22	172.18.0.4,	
===haproxy===
>>>source:docker:lb
published	8443/tcp	443
listen www
bind :8080,:8443 ssl
bind 127.0.0.1:9000
server web1 web:3000
",
    );

    let proxy = &discovery.proxies[0];
    assert_eq!(proxy.config_location.as_deref(), Some("docker:lb"));
    assert_eq!(proxy.ports, [443]);
    assert_eq!(proxy.rules.len(), 1);
    assert_eq!(proxy.rules[0].match_host, None);
    assert_eq!(proxy.rules[0].listener_port, 443);
    assert!(discovery.workloads.is_empty());

    Ok(())
}

const TRAEFIK_DISCOVERY: &str = r#"---layer8-discovery---
===listeners===
LISTEN 0 511 0.0.0.0:5000 0.0.0.0:* users:(("python3",pid=77,fd=5))
proc	77	python3	/usr/bin/python3.12	/opt/reports
own	172.17.0.1
===docker===
container	proxy	traefik:v3.1	172.18.0.2,	0.0.0.0:80->80/tcp,0.0.0.0:443->8443/tcp,
container	shop-app	ghcr.io/example/shop-node:latest	172.18.0.5,	
container_db	shop-app	shop_db
container	docs.1.x7k2	nginx:alpine	10.0.1.5,	
===traefik===
>>>source:docker:proxy
published	80/tcp	80
published	8443/tcp	443
option	--providers.file.directory=/etc/traefik/dynamic
file	/etc/traefik/traefik.yml
line	entryPoints:
line	  web:
line	    address: ":80"
line	  public:
line	    address: ":8443/tcp"
line	  traefik:
line	    address: ":8080"
file	/etc/traefik/dynamic/sites.yml
line	http:
line	  routers:
line	    "reports.example.com":
line	      rule: 'Host(`reports.example.com`) && (PathPrefix(`/daily`) || PathPrefix(`/weekly`))'
line	      entryPoints:
line	      - public
line	      service: reports
line	    remote:
line	      rule: "Host(`remote.example.com`)"
line	      service: remote
line	      tls: {}
line	  services:
line	    reports:
line	      loadBalancer:
line	        servers:
line	        - url: "http://host.docker.internal:5000"
line	    remote:
line	      loadBalancer:
line	        servers:
line	          - url: "http://10.9.0.3:8080"
file	/etc/traefik/dynamic/docs.toml
line	[http.routers.docs]
line	  rule = "Host(`docs.example.com`)"
line	  entryPoints = [
line	    "web",
line	    "public"
line	]
line	  service = "docs"
line	  [http.routers.docs.tls]
line	[[http.services.docs.loadBalancer.servers]]
line	  url = "http://docs:80"
container	shop-app	9229/tcp,3000/tcp,
label	traefik.enable=true
label	traefik.http.routers.shop.rule=Host(`shop.example.com`) || Host(`www.shop.example.com`)
label	traefik.http.routers.shop.entrypoints=web
label	traefik.http.routers.shop.service=noop@internal
label	traefik.http.routers.shop-secure.rule=Host(`shop.example.com`) || Host(`www.shop.example.com`)
label	traefik.http.routers.shop-secure.entrypoints=public
label	traefik.http.routers.shop-secure.tls.certresolver=le
container	hidden	80/tcp,
label	traefik.enable=false
label	traefik.http.routers.hidden.rule=Host(`hidden.example.com`)
===databases===
container	pg-main
store	postgres	17.2
database	8192000	shop_db
"#;

#[laravel::test]
async fn traefik_shows_the_apps_in_its_labels_and_files(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let shop = create!(Subdomain::factory() { hostname: "shop.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &shop,
        record_type: "A",
        target: "203.0.113.10",
    })
    .await?;

    let discovery = parse_discovery(TRAEFIK_DISCOVERY);
    let traefik = &discovery.proxies[0];
    assert_eq!(traefik.program, "traefik");
    assert_eq!(traefik.ports, [80, 443]);

    let rules: Vec<_> = traefik
        .rules
        .iter()
        .map(|rule| {
            (
                rule.match_host.as_deref().unwrap_or_default(),
                rule.match_path.as_deref(),
                rule.listener_port,
                rule.target_port,
            )
        })
        .collect();
    assert_eq!(
        rules,
        [
            ("docs.example.com", None, 443, Some(80)),
            ("remote.example.com", None, 443, Some(8080)),
            ("reports.example.com", Some("/daily"), 443, Some(5000)),
            ("reports.example.com", Some("/weekly"), 443, Some(5000)),
            ("shop.example.com", None, 443, Some(3000)),
            ("www.shop.example.com", None, 443, Some(3000)),
        ]
    );

    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{TRAEFIK_DISCOVERY}")));
    let _ssh = ssh_with(output);

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let apps = App::query()
        .order_by(App::service_name)
        .pluck(App::service_name)
        .await?;
    assert_eq!(
        apps,
        [
            "docs.example.com",
            "reports.example.com",
            "shop.example.com",
            "www.shop.example.com"
        ]
    );

    let graph = Graph::load().await?;
    let path = graph.path(graph.find::<Subdomain>(shop.id).expect("shop exists"));
    let trace = graph.trace(path.clone(), &[]);
    let shop_db = DataResource::query()
        .filter(DataResource::name.eq("shop_db"))
        .first_or_fail()
        .await?;
    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(trace.data, [EntityKey::from(&shop_db)]);
    assert!(graph.compare().differences.is_empty());

    let reports = Workload::query()
        .filter(Workload::listen_port.eq(5000))
        .first_or_fail()
        .await?;
    assert_eq!(reports.runtime_kind, "python");

    Ok(())
}

#[laravel::test]
async fn a_second_proxy_on_a_server_is_not_taken_for_the_first(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let output = Arc::new(Mutex::new(format!("{BASE_SPECS}{FULL_DISCOVERY}")));
    let _ssh = ssh_with(output.clone());

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(Hop::query().count().await?, 1);

    let traefik = "===traefik===
>>>source:/etc/traefik/traefik.toml
option	--entrypoints.other.address=:8088
===databases===";
    *output.lock().expect("output lock") =
        format!("{BASE_SPECS}{}", FULL_DISCOVERY.replace("===databases===", traefik));
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    let names = Hop::query().order_by(Hop::name).pluck(Hop::name).await?;
    assert_eq!(names, ["nginx (app-vps)", "traefik (app-vps)"]);

    Ok(())
}

/// A server block as cPanel's `ea-nginx` writes it in front of Apache, after its template `server.conf.tt`.
fn cpanel_site(names: &str, root: &str) -> String {
    format!(
        r#"server {{
    server_name {names};
    listen 80;
    listen [::]:80;

    set $USER_ID 1001;

    access_log /var/log/cpanel-server-traffic/web/traffic-nginx.log traffic_log;

    set $CPANEL_APACHE_PROXY_PASS $scheme://apache_backend_${{scheme}}_127_0_0_1;

    # For includes:
    set $CPANEL_APACHE_PROXY_IP 127.0.0.1;
    set $CPANEL_APACHE_PROXY_SSL_IP 127.0.0.1;
    set $CPANEL_SERVICE_SUBDOMAIN 0;

    listen 443 ssl;
    listen [::]:443 ssl;

    http2 on;

    ssl_certificate /var/cpanel/ssl/apache_tls/example.com/combined;
    ssl_certificate_key /var/cpanel/ssl/apache_tls/example.com/combined;

    root "{root}";

    location /cpanelwebcall {{
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass http://127.0.0.1:2082/cpanelwebcall;
    }}

    location /Microsoft-Server-ActiveSync {{
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass http://127.0.0.1:2090/Microsoft-Server-ActiveSync;
    }}

    location = /favicon.ico {{
        allow all;
        log_not_found off;
        access_log off;
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass $CPANEL_APACHE_PROXY_PASS;
    }}

    location / {{
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass $CPANEL_APACHE_PROXY_PASS;
    }}

    include conf.d/server-includes/*.conf;
    include conf.d/users/alice/*.conf;
}}
"#
    )
}

/// The server block that `ea-nginx` adds for the service subdomains of a site, which Apache sends on to
/// cPanel's own programs.
fn cpanel_services(names: &str, root: &str) -> String {
    format!(
        r#"server {{
    listen 80;
    listen [::]:80;

    listen 443 ssl;
    listen [::]:443 ssl;

    http2 on;

    ssl_certificate /var/cpanel/ssl/apache_tls/example.com/combined;
    ssl_certificate_key /var/cpanel/ssl/apache_tls/example.com/combined;

    server_name  {names};

    set $CPANEL_APACHE_PROXY_PASS $scheme://apache_backend_${{scheme}}_127_0_0_1;
    set $CPANEL_SERVICE_SUBDOMAIN 1;

    location /.well-known/acme-challenge {{
        root "{root}";
        disable_symlinks if_not_owner;

        # pass to Apache
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass $CPANEL_APACHE_PROXY_PASS;
    }}

    location / {{
        # Force https for service subdomains
        if ($scheme = http) {{
            return 301 https://$host$request_uri;
        }}

        # pass to Apache
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass $CPANEL_APACHE_PROXY_PASS;
    }}
}}
"#
    )
}

/// cPanel keeps the sites of Apache in `/etc/apache2/conf/httpd.conf`, so only its NGINX shows them.
fn cpanel_discovery() -> String {
    let services = "autoconfig autodiscover cpanel cpcalendars cpcontacts webdisk webmail";
    let services_of = |domain: &str| {
        services
            .split(' ')
            .map(|service| format!("{service}.{domain}"))
            .collect::<Vec<_>>()
            .join(" ")
    };

    format!(
        r#"---layer8-discovery---
===listeners===
State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process
LISTEN 0      511    0.0.0.0:80         0.0.0.0:*         users:(("nginx",pid=201,fd=6))
LISTEN 0      511    0.0.0.0:443        0.0.0.0:*         users:(("nginx",pid=201,fd=8))
LISTEN 0      511    127.0.0.1:81       0.0.0.0:*         users:(("httpd",pid=202,fd=3))
LISTEN 0      511    127.0.0.1:444      0.0.0.0:*         users:(("httpd",pid=202,fd=4))
LISTEN 0      45     0.0.0.0:2082       0.0.0.0:*         users:(("cpsrvd",pid=203,fd=4))
LISTEN 0      45     0.0.0.0:2083       0.0.0.0:*         users:(("cpsrvd",pid=203,fd=5))
proc	201	nginx	/usr/sbin/nginx	/
proc	202	httpd	/usr/sbin/httpd	/
proc	203	cpsrvd	/usr/local/cpanel/cpsrvd	/usr/local/cpanel
===docker===
===nginx===
>>>source:/etc/nginx
# configuration file /etc/nginx/nginx.conf:
http {{
    include /etc/nginx/conf.d/*.conf;
}}

# configuration file /etc/nginx/conf.d/ea-nginx.conf:
upstream apache_backend_https_127_0_0_1 {{
    server 127.0.0.1:444;
}}
upstream apache_backend_http_127_0_0_1 {{
    server 127.0.0.1:81;
}}

# configuration file /etc/nginx/conf.d/default.conf:
server {{
    listen 80;
    listen 443 ssl;
    server_name 127.0.0.1 localhost $hostname;

    location / {{
        include conf.d/includes-optional/cpanel-proxy.conf;
        proxy_pass http://$CPANEL_APACHE_PROXY_IP:$CPANEL_APACHE_PROXY_PORT;
    }}
}}

# configuration file /etc/nginx/conf.d/users/alice.conf:
#### main domain for alice ##
{main}{main_services}
#### sub domains for alice ##
{blog}{blog_services}{mail}
#### addon domains for alice ##
{addon}{addon_services}===caddy===
===apache===
===approots===
===databases===
"#,
        main = cpanel_site(
            "example.com www.example.com mail.example.com 203.0.113.10",
            "/home/alice/public_html"
        ),
        main_services = cpanel_services(&services_of("example.com"), "/home/alice/public_html"),
        blog = cpanel_site("blog.example.com www.blog.example.com", "/home/alice/blog"),
        blog_services = cpanel_services(&services_of("blog.example.com"), "/home/alice/blog"),
        // Someone made this one, so cPanel leaves `mail.example.net` out of the addon domain below...
        mail = cpanel_site("mail.example.net www.mail.example.net", "/home/alice/mail-archive"),
        addon = cpanel_site(
            "example.example.com www.example.example.com example.net www.example.net",
            "/home/alice/example.net"
        ),
        addon_services = cpanel_services(&services_of("example.net"), "/home/alice/example.net"),
    )
}

#[laravel::test]
async fn the_names_that_cpanel_gives_its_own_programs_are_left_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _ssh = ssh_with(Arc::new(Mutex::new(format!("{BASE_SPECS}{}", cpanel_discovery()))));

    app.post("/server-connections")
        .json(connect_payload())
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let apps = App::query()
        .order_by(App::service_name)
        .pluck(App::service_name)
        .await?;
    assert_eq!(
        apps,
        [
            "blog.example.com",
            "example.com",
            "example.example.com",
            "example.net",
            "mail.example.net",
            "www.blog.example.com",
            "www.example.com",
            "www.example.example.com",
            "www.example.net",
            "www.mail.example.net",
        ]
    );
    let rules: Vec<_> = HopRule::query()
        .order_by(HopRule::match_host)
        .get()
        .await?
        .into_iter()
        .map(|rule| (rule.match_host.unwrap_or_default(), rule.match_path, rule.target_port))
        .collect();
    assert!(
        rules.iter().all(|(_, path, port)| path.is_none() && port.is_none()),
        "expected only the sites themselves, got {rules:?}"
    );
    assert_eq!(rules.len(), apps.len());

    let site = App::query()
        .filter(App::service_name.eq("example.com"))
        .first_or_fail()
        .await?;
    let deployment = Deployment::query()
        .filter(Deployment::app_id.eq(site.id))
        .first_or_fail()
        .await?;
    let workload = Workload::query()
        .filter(Workload::deployment_id.eq(deployment.id))
        .first_or_fail()
        .await?;
    assert_eq!(workload.listen_port, None);

    Ok(())
}

#[laravel::test]
async fn a_server_at_the_address_of_another_client_settles_after_a_sync(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let project_of = async |name: &str| -> laravel::Result<Project> {
        let client = create!(Client { name }).await?;
        create!(Project::factory() { client: &client }).await
    };
    let taken = create!(Ip { address: "10.0.0.5" }).await?;
    relate(&taken, RelationType::BelongsToProject, &project_of("B").await?).await?;
    let server = create!(ComputeNode {
        name: "app-vps",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "10.0.0.5" })
    })
    .await?;
    relate(&server, RelationType::BelongsToProject, &project_of("A").await?).await?;
    let specs = BASE_SPECS.replace("203.0.113.10", "10.0.0.5");
    let _ssh = ssh_with(Arc::new(Mutex::new(format!("{specs}{FULL_DISCOVERY}"))));

    app.post("/server-connections")
        .json(json!({ "host": "10.0.0.5", "port": 22, "username": "root" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let keys: Vec<_> = Graph::load()
        .await?
        .compare()
        .differences
        .into_iter()
        .map(|difference| difference.key)
        .collect();
    apply_differences(&keys).await?;
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    let left: Vec<_> = Graph::load()
        .await?
        .compare()
        .differences
        .into_iter()
        .filter(|difference| difference.entity_type == EntityType::Ip)
        .map(|difference| difference.label)
        .collect();
    assert_eq!(left, Vec::<String>::new());
    assert_eq!(Ip::query().filter(Ip::address.eq("10.0.0.5")).count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn servers_behind_one_address_are_not_told_apart_by_an_open_port(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let output = Arc::new(Mutex::new(String::new()));
    let _ssh = ssh_with(output.clone());
    app.swap(PortCheck::fake(["db.example.com:5432", "nat.example.com:5432"]));

    for (host, port, expected) in [
        ("nat.example.com", 2201, &[][..]),
        ("db.example.com", 22, &["db.example.com:22"]),
        // Another one behind the same address could be the one that answers...
        ("db.example.com", 2201, &[]),
    ] {
        *output.lock().expect("output lock") = format!(
            "{}---layer8-discovery---\n===docker===\ncontainer\tpg\tpostgres:17\t172.18.0.2,\t0.0.0.0:5432->5432/tcp\n===databases===\ncontainer\tpg\nstore\tpostgres\t17.2\n",
            BASE_SPECS
                .replace("203.0.113.10", "10.0.0.10")
                .replace("app-vps", &format!("{host}:{port}")),
        );
        app.post("/server-connections")
            .json(json!({ "host": host, "port": port, "username": "root" }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);

        let graph = Graph::load().await?;
        let found: Vec<_> = graph
            .problems(&graph.paths())
            .into_iter()
            .filter(|problem| problem.code == ProblemCode::DatabaseExposed)
            .map(|problem| problem.values["server"].clone())
            .collect();
        assert_eq!(found, expected, "{host}:{port}");
    }

    Ok(())
}

#[laravel::test]
async fn a_database_that_a_server_opens_is_reported(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let output = Arc::new(Mutex::new(String::new()));
    let _ssh = ssh_with(output.clone());
    app.swap(PortCheck::fake(["203.0.113.10:3306", "203.0.113.10:15432"]));
    let contained = |ports: &str| {
        format!(
            "===docker===\ncontainer\tpg-main\tpostgres:17\t172.18.0.2,\t{ports}\n===databases===\ncontainer\tpg-main\nstore\tpostgres\t17.2\ndatabase\t1000\tshop\n"
        )
    };
    let native = |address: &str| {
        format!(
            "===listeners===\nLISTEN 0 151 {address}:3306 0.0.0.0:* users:((\"mysqld\",pid=9,fd=3))\n===databases===\nstore\tmysql\t8.0.40\ndatabase\t1000\tshop\n"
        )
    };
    let server = |address: &str| BASE_SPECS.replace("203.0.113.10", address);

    for (name, specs, discovery, open_port) in [
        (
            "published",
            server("203.0.113.10"),
            contained("0.0.0.0:15432->5432/tcp,:::15432->5432/tcp"),
            Some(15432),
        ),
        (
            "only for the server",
            server("203.0.113.10"),
            contained("127.0.0.1:15432->5432/tcp"),
            None,
        ),
        (
            "at a public address",
            server("203.0.113.10"),
            contained("203.0.113.10:15432->5432/tcp"),
            Some(15432),
        ),
        (
            "behind a firewall of the provider",
            server("203.0.113.10"),
            contained("0.0.0.0:5432->5432/tcp"),
            None,
        ),
        (
            "another port",
            server("203.0.113.10"),
            contained("0.0.0.0:8080->8080/tcp,5432/tcp"),
            None,
        ),
        (
            "with a private address that a cloud leads the public one to",
            server("10.0.0.10"),
            contained("0.0.0.0:15432->5432/tcp"),
            Some(15432),
        ),
        (
            "published behind a filter",
            server("203.0.113.10"),
            contained("0.0.0.0:15432->5432/tcp") + "===firewall===\ncontainers\tfiltered\n",
            None,
        ),
        (
            "native",
            server("203.0.113.10"),
            native("0.0.0.0") + "===firewall===\nserver\topen\n",
            Some(3306),
        ),
        (
            "native for the server",
            server("203.0.113.10"),
            native("127.0.0.1") + "===firewall===\nserver\topen\n",
            None,
        ),
        (
            "native behind a filter",
            server("203.0.113.10"),
            native("*") + "===firewall===\n",
            None,
        ),
        (
            "native and let in",
            server("203.0.113.10"),
            native("*") + "===firewall===\nallowed\t22/tcp\nallowed\t3306/tcp\n",
            Some(3306),
        ),
        (
            "native in a range that is let in",
            server("203.0.113.10"),
            native("*") + "===firewall===\nallowed\t80,3300:3310\n",
            Some(3306),
        ),
        (
            "native and let in for UDP",
            server("203.0.113.10"),
            native("*") + "===firewall===\nallowed\t3306/udp\n",
            None,
        ),
        (
            "native and let in after another port was denied",
            server("203.0.113.10"),
            native("*") + "===firewall===\ndenied\t5432\nallowed\t3306/tcp\n",
            Some(3306),
        ),
        (
            "native and denied before it's let in",
            server("203.0.113.10"),
            native("*") + "===firewall===\ndenied\t3300:3310/tcp\nallowed\t3306/tcp\n",
            None,
        ),
    ] {
        *output.lock().expect("output lock") = format!("{specs}---layer8-discovery---\n{discovery}");
        if name == "published" {
            app.post("/server-connections")
                .json(connect_payload())
                .acting_as(&user)
                .await
                .assert_valid(&[]);
        } else {
            app.post("/syncs").acting_as(&user).await.assert_redirect();
        }

        let graph = Graph::load().await?;
        let problems = graph.problems(&graph.paths());
        let found = problems
            .iter()
            .find(|problem| problem.code == ProblemCode::DatabaseExposed);
        assert_eq!(
            found.and_then(|problem| problem.values["port"].as_u64()),
            open_port,
            "{name}"
        );
    }

    Ok(())
}
