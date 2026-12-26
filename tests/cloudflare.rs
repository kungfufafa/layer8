use std::collections::HashMap;

use app::actions::{apply_safe_differences, sync_accounts};
use app::ai;
use app::graph::{Difference, DifferenceKind, Graph, Path, PathStatus, ProblemCode, Severity, StepNote};
use app::models::{
    App, ComputeCategory, ComputeNode, DataResource, EntityKey, Environment, EnvironmentClass, FieldState,
    GraphSetting, Hop, HopRule, Ip, Lifecycle, LinkedAccount, RelationType, Source, User, Workload,
};
use app::sources::{EdgePart, TunnelStatus, parse_discovery};
use app::topology::build_topology;
use laravel::crypt;
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

const TUNNEL: &str = "11111111-2222-4333-8444-555555555555";

const API: &str = "api.cloudflare.com/client/v4";

/// A server behind a router that keeps a tunnel open to an app that no proxy knows.
const OFFICE_SERVER: &str = "hostname vm-kantor
cpus 2
memory 4096000
available 2048000
uptime 86400.00 1000.00
system Debian GNU/Linux 12
virtualization kvm
address eth0 192.168.1.20/24
disk /dev/vda1 80000000 20000000 /
---layer8-discovery---
===listeners===
LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:((\"node\",pid=101,fd=18))
proc\t101\tnode\t/usr/bin/node\t/srv/kasir
===cloudflared===
daemon\t11111111-2222-4333-8444-555555555555\t
===approots===
approot\t/srv/kasir\tnextjs\t
===databases===
";

async fn link() -> laravel::Result<LinkedAccount> {
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare",
        token: crypt::encrypt_string("token")?,
    })
    .await
}

async fn sync() -> laravel::Result<()> {
    sync_accounts().await?;
    apply_safe_differences().await?;

    Ok(())
}

async fn connect_office_server(app: &Application) -> laravel::Result<()> {
    let _ssh = process::fake().with("ssh *", process::result().output(OFFICE_SERVER));

    app.post("/server-connections")
        .json(json!({ "host": "192.168.1.20", "port": 22, "username": "root" }))
        .acting_as(&User::factory().create().await?)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    Ok(())
}

async fn started_on(date: &str) -> laravel::Result<()> {
    GraphSetting::update_or_create(
        GraphSetting::key.eq("verification_started_on"),
        create!(GraphSetting { value: date, .. }),
    )
    .await?;

    Ok(())
}

fn at(moment: &str) -> Timestamp {
    moment.parse().expect("the moment is valid")
}

fn list(result: serde_json::Value) -> serde_json::Value {
    let count = result.as_array().map_or(0, Vec::len);

    json!({ "success": true, "result": result, "result_info": { "page": 1, "per_page": 100, "total_count": count } })
}

fn record(name: &str, kind: &str, content: &str, proxied: bool) -> serde_json::Value {
    json!({ "id": name, "name": name, "type": kind, "content": content, "proxied": proxied, "ttl": 1 })
}

fn records() -> serde_json::Value {
    json!([
        record("www.example.com", "A", "203.0.113.10", true),
        record(
            "kasir.example.com",
            "CNAME",
            &format!("{TUNNEL}.cfargotunnel.com"),
            true
        ),
        record("ssh.example.com", "CNAME", &format!("{TUNNEL}.cfargotunnel.com"), true),
        record("api.example.com", "AAAA", "100::", true),
        record("blog.example.com", "CNAME", "blog-9x1.pages.dev", true),
        record("cdn.example.com", "CNAME", "public.r2.dev", true),
        record(
            "old.example.com",
            "CNAME",
            "99999999-2222-4333-8444-555555555555.cfargotunnel.com",
            true
        ),
    ])
}

fn with_dns(fake: HttpFake) -> HttpFake {
    fake.with(&format!("{API}/zones/zone-1/dns_records*"), list(records()))
        .with(
            &format!("{API}/zones?*"),
            list(json!([{
                "id": "zone-1",
                "name": "example.com",
                "type": "full",
                "status": "active",
                "name_servers": ["amy.ns.cloudflare.com", "bob.ns.cloudflare.com"],
                "account": { "id": "acc-1", "name": "Kantor" },
            }])),
        )
}

fn with_tunnel(fake: HttpFake, status: &str) -> HttpFake {
    fake.with(
        &format!("{API}/accounts/acc-1/cfd_tunnel/{TUNNEL}/connections*"),
        list(json!([{
            "id": "client-1",
            "version": "2026.11.1",
            "conns": [
                { "colo_name": "cgk01", "origin_ip": "198.51.100.7" },
                { "colo_name": "sin08", "origin_ip": "198.51.100.7" },
                { "colo_name": "sin12", "origin_ip": "198.51.100.7" },
            ],
        }])),
    )
    .with(
        &format!("{API}/accounts/acc-1/cfd_tunnel/{TUNNEL}/configurations*"),
        json!({ "success": true, "result": { "tunnel_id": TUNNEL, "source": "cloudflare", "config": {
            "ingress": [
                { "hostname": "kasir.example.com", "service": "http://localhost:3000" },
                { "hostname": "ssh.example.com", "service": "ssh://localhost:22" },
                { "service": "http_status:404" },
            ],
            "warp-routing": { "enabled": false },
        } } }),
    )
    .with(
        &format!("{API}/accounts/acc-1/cfd_tunnel?*"),
        list(json!([{ "id": TUNNEL, "name": "kantor", "status": status, "config_src": "cloudflare" }])),
    )
}

fn with_programs(fake: HttpFake) -> HttpFake {
    let settings = |name: &str| format!("{API}/accounts/acc-1/workers/scripts/{name}/settings*");
    let bindings = |bindings: serde_json::Value| json!({ "success": true, "result": { "bindings": bindings } });

    fake.with(
        &settings("api"),
        bindings(json!([
            { "type": "d1", "name": "DB", "database_id": "d1-1" },
            { "type": "kv_namespace", "name": "SESSIONS", "namespace_id": "kv-1" },
            { "type": "queue", "name": "MAIL", "queue_name": "email" },
            { "type": "service", "name": "SENDER", "service": "pengirim" },
            { "type": "secret_text", "name": "PASSWORD" },
            { "type": "plain_text", "name": "MODE", "text": "rahasia" },
        ])),
    )
    .with(&settings("api-staging"), bindings(json!([])))
    .with(
        &settings("pengirim"),
        bindings(json!([{ "type": "r2_bucket", "name": "FILES", "bucket_name": "foto" }])),
    )
    .with(
        &format!("{API}/accounts/acc-1/workers/scripts?*"),
        list(json!([
            { "id": "api", "handlers": ["fetch"] },
            { "id": "api-staging", "handlers": ["fetch"] },
            { "id": "pengirim", "handlers": ["queue"] },
        ])),
    )
    .with(
        &format!("{API}/accounts/acc-1/workers/domains*"),
        list(json!([{ "hostname": "api.example.com", "service": "api", "environment": "production" }])),
    )
    .with(
        &format!("{API}/zones/zone-1/workers/routes*"),
        list(json!([{ "id": "route-1", "pattern": "www.example.com/api/*", "script": "api" }])),
    )
    .with(
        &format!("{API}/accounts/acc-1/pages/projects*"),
        list(json!([{
            "name": "blog",
            "subdomain": "blog-9x1.pages.dev",
            "domains": ["blog-9x1.pages.dev", "blog.example.com"],
            "deployment_configs": { "production": { "r2_buckets": { "IMAGES": { "name": "foto" } } } },
        }])),
    )
}

fn with_data(fake: HttpFake) -> HttpFake {
    fake.with(
        &format!("{API}/accounts/acc-1/r2/buckets*"),
        json!({ "success": true, "result": { "buckets": [{ "name": "arsip" }, { "name": "foto" }] } }),
    )
    .with(
        &format!("{API}/accounts/acc-1/d1/database*"),
        list(json!([{ "uuid": "d1-1", "name": "toko" }])),
    )
    .with(
        &format!("{API}/accounts/acc-1/storage/kv/namespaces*"),
        list(json!([{ "id": "kv-1", "title": "sesi" }, { "id": "kv-2", "title": "tidak-dipakai" }])),
    )
}

fn cloudflare() -> HttpFake {
    with_data(with_programs(with_tunnel(with_dns(client::fake()), "healthy")))
}

fn refusal() -> client::FakeResponse {
    client::response()
        .json(json!({ "success": false, "errors": [{ "code": 10000, "message": "Authentication error" }] }))
        .status(403)
}

async fn path_of(hostname: &str) -> laravel::Result<Path> {
    let graph = Graph::load().await?;
    let subdomain = graph.subdomain_named(hostname).expect("the subdomain exists");

    Ok(graph.path(subdomain))
}

fn labels(path: &Path) -> Vec<&str> {
    path.steps.iter().map(|step| step.label.text.as_str()).collect()
}

fn describe(differences: &[Difference]) -> Vec<(DifferenceKind, &str, Option<&str>)> {
    differences
        .iter()
        .map(|difference| (difference.kind, difference.label.as_str(), difference.field))
        .collect()
}

#[laravel::test]
async fn everything_that_runs_at_cloudflare_ends_up_in_the_inventory(app: Application) -> laravel::Result<()> {
    link().await?;
    create!(Environment {
        name: "Staging",
        class: EnvironmentClass::Nonprod,
    })
    .await?;
    connect_office_server(&app).await?;
    let _http = cloudflare();

    sync().await?;

    let graph = Graph::load().await?;
    assert_eq!(describe(&graph.compare().differences), []);

    let platform = ComputeNode::query()
        .filter(ComputeNode::category.eq(ComputeCategory::ManagedPlatform))
        .first_or_fail()
        .await?;
    let mut hosted: Vec<_> = graph
        .relating(&platform, RelationType::RunsOn)
        .map(|key| graph.label(key))
        .collect();
    hosted.sort();
    assert_eq!(platform.name, "Cloudflare");
    assert_eq!(
        hosted,
        [
            "D1 (Cloudflare)",
            "KV (Cloudflare)",
            "Proxy Cloudflare",
            "Queues (Cloudflare)",
            "R2 (Cloudflare)",
            "api (Production) web",
            "api (Staging) web",
            "blog (Production) web",
            "pengirim (Production) worker",
        ]
    );

    let mut resources = DataResource::query().pluck(DataResource::name).await?;
    resources.sort();
    assert_eq!(resources, ["arsip", "email", "foto", "sesi", "toko"]);

    let deployment = |name: &str| {
        graph
            .deployments
            .iter()
            .map(EntityKey::from)
            .find(|key| graph.label(*key) == name)
            .expect("the deployment exists")
    };
    let mut used: Vec<_> = graph
        .related(deployment("api (Production)"), RelationType::BindsTo)
        .map(|key| graph.label(key))
        .collect();
    used.sort();
    assert_eq!(
        used,
        [
            "D1 (Cloudflare) / toko",
            "KV (Cloudflare) / sesi",
            "Queues (Cloudflare) / email"
        ]
    );
    assert!(
        graph
            .related(deployment("api (Production)"), RelationType::DependsOn)
            .eq([deployment("pengirim (Production)")])
    );

    // What a Worker keeps to itself isn't anyone else's business...
    let account = LinkedAccount::query().first_or_fail().await?;
    let edge = account.observation.edge.clone().expect("the edge was read");
    assert!(!json!(edge).to_string().contains("rahasia"));
    assert_eq!(edge.unread, []);
    assert_eq!(edge.tunnels[0].connectors[0].places, ["CGK", "SIN"]);
    assert_eq!(edge.tunnels[0].connectors[0].address.as_deref(), Some("198.51.100.7"));

    let brief = ai::brief(&graph, &HashMap::new(), &[]);
    assert!(brief.contains(r#""status":"healthy""#));
    assert!(brief.contains(r#""service":"http://localhost:3000""#));
    assert!(!brief.contains("rahasia"));

    Ok(())
}

#[laravel::test]
async fn hostnames_are_followed_through_cloudflare_to_what_answers(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let _http = cloudflare();
    sync().await?;

    let till = path_of("kasir.example.com").await?;
    assert_eq!(
        labels(&till),
        [
            &format!("{TUNNEL}.cfargotunnel.com"),
            "Proxy Cloudflare",
            "kantor",
            "kasir.example.com (Production) web",
            "vm-kantor",
        ]
    );
    assert_eq!(till.status, PathStatus::Complete);
    assert_eq!(
        till.steps[2].detail.as_ref().map(|detail| detail.text.as_str()),
        Some("http://localhost:3000")
    );

    let shell = path_of("ssh.example.com").await?;
    assert_eq!(labels(&shell)[1..], ["Proxy Cloudflare", "kantor", "vm-kantor"]);
    assert_eq!(shell.status, PathStatus::Complete);

    let api = path_of("api.example.com").await?;
    assert_eq!(
        labels(&api),
        ["100::", "Proxy Cloudflare", "api (Production) web", "Cloudflare"]
    );
    assert_eq!(api.status, PathStatus::Complete);

    let blog = path_of("blog.example.com").await?;
    assert_eq!(
        labels(&blog),
        [
            "blog-9x1.pages.dev",
            "Proxy Cloudflare",
            "blog (Production) web",
            "Cloudflare"
        ]
    );

    let files = path_of("cdn.example.com").await?;
    assert_eq!(labels(&files), ["public.r2.dev", "Proxy Cloudflare", "Cloudflare"]);
    assert_eq!(files.status, PathStatus::Complete);

    let old = path_of("old.example.com").await?;
    assert!(old.has(StepNote::TunnelUnknown));

    // A program that only answers part of a website doesn't keep the rest from the server...
    let site = path_of("www.example.com").await?;
    let graph = Graph::load().await?;
    let reached: Vec<_> = site.reached.iter().map(|key| graph.label(*key)).collect();
    assert_eq!(labels(&site)[..3], ["203.0.113.10", "Proxy Cloudflare", "203.0.113.10"]);
    assert!(reached.contains(&"api (Production) web".to_owned()));

    let app = App::query()
        .filter(App::service_name.eq("kasir.example.com"))
        .first_or_fail()
        .await?;
    assert_eq!(app.framework_kind.as_deref(), Some("nextjs"));
    let workload = Workload::query()
        .filter(Workload::listen_port.eq(3000))
        .first_or_fail()
        .await?;
    assert_eq!(workload.runtime_kind, "nodejs");

    // The address of a website without a server isn't an address...
    assert_eq!(Ip::query().filter(Ip::address.eq("100::")).count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn only_what_is_really_wrong_at_cloudflare_is_a_problem(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let http = cloudflare();
    sync().await?;

    let problems = |graph: &Graph| graph.problems(&graph.paths());
    let graph = Graph::load().await?;
    let found = problems(&graph);
    let dangling: Vec<_> = found
        .iter()
        .filter(|problem| problem.code == ProblemCode::DnsDangling)
        .map(|problem| (problem.host.as_deref(), &problem.values["reason"], problem.severity))
        .collect();

    assert_eq!(
        dangling,
        [(Some("old.example.com"), &json!("tunnel_missing"), Severity::Error)]
    );
    for code in [
        ProblemCode::ProfileListen,
        ProblemCode::BackupPolicyMissing,
        ProblemCode::SharedHost,
        ProblemCode::TunnelDown,
        ProblemCode::HopUnused,
        ProblemCode::ProdWorkloadUnused,
    ] {
        assert!(
            found.iter().all(|problem| problem.code != code),
            "{code:?} is a false alarm"
        );
    }
    assert!(
        !found
            .iter()
            .any(|problem| { problem.code == ProblemCode::PaidWithoutSubscription && problem.label == "Cloudflare" })
    );

    drop(http);
    let _http = with_data(with_programs(with_tunnel(with_dns(client::fake()), "down")));
    sync().await?;

    let graph = Graph::load().await?;
    let found = problems(&graph);
    let down = found
        .iter()
        .find(|problem| problem.code == ProblemCode::TunnelDown)
        .expect("the tunnel is down");
    assert_eq!((down.label.as_str(), down.severity), ("kantor", Severity::Error));
    assert_eq!(down.values["status"], json!("down"));

    let shows_it = |hostname: &'static str| {
        let path = graph.paths().into_iter().find(|path| path.host == hostname);
        let trace = graph.trace(path.expect("the host has a path"), &found);

        trace
            .findings
            .iter()
            .any(|problem| problem.code == ProblemCode::TunnelDown)
    };
    assert!(shows_it("kasir.example.com"));
    assert!(!shows_it("blog.example.com"));

    Ok(())
}

#[laravel::test]
async fn what_the_token_may_not_read_is_told_and_never_taken_for_gone(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let http = cloudflare();
    sync().await?;
    drop(http);

    let _http = with_dns(client::fake())
        .with(&format!("{API}/accounts/*"), refusal())
        .with(&format!("{API}/zones/zone-1/workers/routes*"), refusal());
    sync().await?;

    let account = LinkedAccount::query().first_or_fail().await?;
    let edge = account.observation.edge.clone().expect("the edge was asked about");
    assert_eq!(account.failure, None);
    assert_eq!(
        edge.unread,
        [
            EdgePart::Tunnels,
            EdgePart::Workers,
            EdgePart::Routes,
            EdgePart::Pages,
            EdgePart::Buckets,
            EdgePart::Databases,
            EdgePart::Namespaces,
        ]
    );
    assert_eq!(describe(&Graph::load().await?.compare().differences), []);

    let user = User::query().first_or_fail().await?;
    app.get("/syncs")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("accounts.0.unread", 7);

    Ok(())
}

#[laravel::test]
async fn what_was_deleted_at_cloudflare_is_reported_as_gone(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let http = cloudflare();
    sync().await?;
    drop(http);

    let _http = with_dns(client::fake())
        .with(
            &format!("{API}/accounts/acc-1/r2/buckets*"),
            json!({ "result": { "buckets": [] } }),
        )
        .with(&format!("{API}/*"), list(json!([])));
    sync().await?;

    let gone: Vec<_> = Graph::load().await?.compare().differences;
    let gone = describe(&gone);
    assert!(gone.iter().all(|(kind, ..)| *kind == DifferenceKind::Gone));
    for label in [
        "kantor",
        "api (Production) web",
        "blog (Production) web",
        "D1 (Cloudflare) / toko",
        "KV (Cloudflare) / sesi",
        "R2 (Cloudflare) / foto",
        "www.example.com/api @ Proxy Cloudflare :443",
    ] {
        assert!(gone.contains(&(DifferenceKind::Gone, label, None)), "{label} is gone");
    }

    let keys: Vec<_> = Graph::load()
        .await?
        .compare()
        .differences
        .into_iter()
        .map(|it| it.key)
        .collect();
    app::actions::apply_differences(&keys).await?;

    let tunnel = Hop::query().filter(Hop::name.eq("kantor")).first_or_fail().await?;
    assert_eq!(tunnel.lifecycle, Lifecycle::Decommissioned);
    assert_eq!(
        HopRule::query()
            .filter(HopRule::lifecycle.eq(Lifecycle::Active))
            .count()
            .await?,
        0
    );
    assert_eq!(describe(&Graph::load().await?.compare().differences), []);

    Ok(())
}

#[laravel::test]
async fn a_tunnel_goes_on_through_the_proxy_on_its_server(app: Application) -> laravel::Result<()> {
    const WITH_NGINX: &str = "hostname vm-web
cpus 2
memory 4096000
available 2048000
uptime 86400.00 1000.00
system Debian GNU/Linux 12
virtualization kvm
address eth0 192.168.1.30/24
disk /dev/vda1 80000000 20000000 /
---layer8-discovery---
===listeners===
LISTEN 0      511    0.0.0.0:80         0.0.0.0:*         users:((\"nginx\",pid=11,fd=6))
LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:((\"node\",pid=101,fd=18))
proc\t101\tnode\t/usr/bin/node\t/srv/kasir
===nginx===
>>>source:/etc/nginx
http {
    server {
        listen 80;
        server_name kasir.example.com;
        location / { proxy_pass http://127.0.0.1:3000; }
    }
}
===cloudflared===
daemon\tkantor\t/etc/cloudflared/config.yml
config\tingress:
config\t  - hostname: kasir.example.com
config\t    service: http://localhost:80
config\t  - hostname: \"*.example.com\"
config\t    service: http://localhost:80
config\t  - service: http_status:404
===databases===
";
    link().await?;
    // The rules of this tunnel are only on the server...
    let _http = with_dns(client::fake())
        .with(
            &format!("{API}/accounts/acc-1/cfd_tunnel?*"),
            list(json!([{ "id": TUNNEL, "name": "kantor", "status": "healthy", "config_src": "local" }])),
        )
        .with(&format!("{API}/*"), list(json!([])));
    sync().await?;

    assert!(path_of("kasir.example.com").await?.has(StepNote::TunnelRulesUnknown));

    let _ssh = process::fake().with("ssh *", process::result().output(WITH_NGINX));
    app.post("/server-connections")
        .json(json!({ "host": "192.168.1.30", "port": 22, "username": "root" }))
        .acting_as(&User::factory().create().await?)
        .await
        .assert_redirect();

    let path = path_of("kasir.example.com").await?;
    assert_eq!(
        labels(&path)[1..],
        [
            "Proxy Cloudflare",
            "kantor",
            "nginx (vm-web)",
            "kasir.example.com (Production) web",
            "vm-web",
        ]
    );
    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(describe(&Graph::load().await?.compare().differences), []);
    assert_eq!(App::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_tunnel_without_a_known_server_waits_for_it(app: Application) -> laravel::Result<()> {
    link().await?;
    let _http = cloudflare();
    sync().await?;

    let path = path_of("kasir.example.com").await?;
    assert_eq!(labels(&path)[1..3], ["Proxy Cloudflare", "kantor"]);
    assert!(path.has(StepNote::TunnelHostUnknown));
    assert_eq!(path.status, PathStatus::Incomplete);

    connect_office_server(&app).await?;
    sync().await?;

    assert_eq!(path_of("kasir.example.com").await?.status, PathStatus::Complete);

    Ok(())
}

#[laravel::test]
async fn what_a_tunnel_brings_along_counts_from_the_day_it_is_found(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    app.travel_to(at("2027-05-01T08:00:00Z"));
    link().await?;
    let _http = cloudflare();
    sync().await?;
    connect_office_server(&app).await?;
    sync().await?;
    assert!(Hop::query().count().await? > 0);

    let graph = Graph::load_with_ages().await?;
    let stale: Vec<String> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| matches!(problem.code, ProblemCode::DataStale | ProblemCode::LinksStale))
        .map(|problem| graph.label(problem.entity))
        .collect();
    assert_eq!(stale, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn a_tunnel_is_found_by_the_address_it_connects_from(_app: Application) -> laravel::Result<()> {
    link().await?;
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "198.51.100.7" }),
    })
    .await?;
    let _http = cloudflare();
    sync().await?;

    let graph = Graph::load().await?;
    let tunnel = Hop::query().filter(Hop::name.eq("kantor")).first_or_fail().await?;
    assert!(
        graph
            .related(&tunnel, RelationType::RunsOn)
            .eq([EntityKey::from(&server)])
    );

    Ok(())
}

#[laravel::test]
async fn a_rule_that_someone_pointed_at_an_app_is_left_alone(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let _http = cloudflare();
    sync().await?;

    let mut rule = HopRule::query()
        .filter(HopRule::match_host.eq("kasir.example.com"))
        .first_or_fail()
        .await?;
    let other = Workload::query()
        .filter(Workload::role.eq("worker"))
        .first_or_fail()
        .await?;
    update!(rule {
        target_workload_id: other.id
    })
    .await?;
    sync().await?;

    let rule = HopRule::find_or_fail(rule.id).await?;
    assert_eq!(rule.target_workload_id, Some(other.id));

    Ok(())
}

#[laravel::test]
async fn workers_and_tunnels_are_drawn_on_the_map(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let _http = cloudflare();
    sync().await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let model = build_topology(&graph, &paths, &graph.problems(&paths), None);
    let title = |id: &str| model.item(id).map_or(id, |item| &item.title).to_owned();
    let lines: Vec<_> = model
        .edges
        .iter()
        .map(|edge| format!("{} -[{}]-> {}", title(&edge.source), edge.label, title(&edge.target)))
        .collect();

    for line in [
        "Internet -[]-> kasir.example.com",
        "kasir.example.com -[CNAME]-> Proxy Cloudflare",
        "Proxy Cloudflare -[]-> kantor",
        "kantor -[3000]-> kasir.example.com",
        "Proxy Cloudflare -[]-> api",
        "Proxy Cloudflare -[/api]-> api",
        "Proxy Cloudflare -[]-> blog",
        "Proxy Cloudflare -[]-> 203.0.113.10",
        "api -[memakai data]-> toko",
        "api -[memanggil]-> pengirim",
        "blog -[memakai data]-> foto",
    ] {
        assert!(lines.contains(&line.to_owned()), "{line} is missing from {lines:#?}");
    }
    assert!(!lines.contains(&"kasir.example.com -[CNAME]-> kantor".to_owned()));

    let platform = model
        .items
        .iter()
        .find(|item| item.group && item.title == "Cloudflare" && item.entity_id.is_some())
        .expect("Cloudflare is on the map");
    assert_eq!(json!(platform.layer), json!("edge"));
    assert_eq!(platform.parent_id, None);

    let tunnel = model
        .items
        .iter()
        .find(|item| item.title == "kantor")
        .expect("the tunnel is on the map");
    assert_eq!(tunnel.parent_id.as_deref().map(title), Some("vm-kantor".to_owned()));
    assert!(!tunnel.problem);

    Ok(())
}

#[laravel::test]
async fn data_at_cloudflare_needs_no_backup_from_here(app: Application) -> laravel::Result<()> {
    link().await?;
    connect_office_server(&app).await?;
    let _http = cloudflare();
    sync().await?;

    let graph = Graph::load().await?;
    for store in graph.data_stores.iter().filter(|store| store.is_kept_by_provider()) {
        assert_eq!(
            graph.field_states(store.into()).get("backup_schedule"),
            Some(&FieldState::NotApplicable)
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_pattern_tells_which_requests_a_worker_answers(_app: Application) -> laravel::Result<()> {
    link().await?;
    let route = |pattern: &str, script: Option<&str>| json!({ "id": pattern, "pattern": pattern, "script": script });
    let _http = with_dns(client::fake())
        .with(
            &format!("{API}/zones/zone-1/workers/routes*"),
            list(json!([
                route("app.example.com/*", Some("web")),
                route("https://example.com/api/*", Some("web")),
                route("shop.example.com/images*", Some("web")),
                route("*.example.net/*", Some("web")),
                route("*example.org/*", Some("web")),
                route("app.example.com/feed.xml", None),
            ])),
        )
        .with(&format!("{API}/*"), list(json!([])));
    sync().await?;

    let account = LinkedAccount::query().first_or_fail().await?;
    let edge = account.observation.edge.clone().expect("the edge was read");
    let routes: Vec<_> = edge
        .routes
        .iter()
        .map(|route| (route.host.as_str(), route.path.as_deref(), route.program.is_some()))
        .collect();

    assert_eq!(
        routes,
        [
            ("*.example.net", None, true),
            ("*.example.org", None, true),
            ("app.example.com", None, true),
            ("app.example.com", Some("/feed.xml"), false),
            ("example.com", Some("/api"), true),
            ("example.org", None, true),
            ("shop.example.com", Some("/images"), true),
        ]
    );

    Ok(())
}

#[test]
fn the_settings_of_a_tunnel_are_read_from_its_server() {
    let discovery = parse_discovery(
        r#"---layer8-discovery---
===listeners===
LISTEN 0      511    0.0.0.0:8080     0.0.0.0:*         users:(("docker-proxy",pid=11,fd=4))
===docker===
container	toko	ghcr.io/example/toko-php:latest	172.18.0.5,	0.0.0.0:8080->80/tcp,
===cloudflared===
daemon	kantor	/etc/cloudflared/config.yml
config	ingress:
config	  - hostname: App.example.com
config	    service: http://localhost:8080 # utama
config	        -
config	  -
config	    hostname: "*.example.com"
config	    path: ^/v1/
config	    service: "https://admin:rahasia@localhost:8443"
config	  - service: http_status:404
daemon	11111111-2222-4333-8444-555555555555	
daemon	kantor	/etc/cloudflared/config.yml
"#,
    );

    let [office, other] = &discovery.tunnels[..] else {
        panic!("every tunnel is listed once: {:?}", discovery.tunnels);
    };
    let rules: Vec<_> = office
        .ingress
        .iter()
        .flatten()
        .map(|rule| (rule.hostname.as_deref(), rule.path.as_deref(), rule.service.as_str()))
        .collect();

    assert_eq!(
        rules,
        [
            (Some("app.example.com"), None, "http://localhost:8080"),
            (Some("*.example.com"), Some("^/v1/"), "https://localhost:8443"),
            (None, None, "http_status:404"),
        ]
    );
    assert_eq!(other.ingress, None);
    assert_eq!(
        discovery
            .endpoint("127.0.0.1", 8080)
            .map(|endpoint| endpoint.runtime_kind.as_str()),
        Some("php_fpm")
    );
    assert_eq!(
        discovery
            .endpoint("toko", 80)
            .map(|endpoint| endpoint.runtime_kind.as_str()),
        Some("php_fpm")
    );
    assert!(discovery.endpoint("toko-lain", 80).is_none());
}

#[test]
fn a_status_that_is_new_to_cloudflare_is_still_read() {
    assert_eq!(
        serde_json::from_value::<TunnelStatus>(json!("sleeping")).ok(),
        Some(TunnelStatus::Unknown)
    );
}
