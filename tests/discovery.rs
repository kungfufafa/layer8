use std::sync::{Arc, Mutex};

use app::actions::relate;
use app::graph::{DifferenceKind, Graph, PathStatus, ProblemCode};
use app::models::{
    App, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey, Hop, HopRule, Ip,
    RelationType, ServiceKind, Subdomain, Subscription, User, Workload,
};
use app::sources::parse_discovery;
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
