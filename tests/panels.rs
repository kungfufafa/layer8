use app::graph::{Difference, DifferenceKind, Graph, Path, PathStatus, ProblemCode};
use app::models::{
    App, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey, Environment,
    Hop, HopRule, Lifecycle, LinkedAccount, Provider, RelationType, Subdomain, SyncFailure, User, Workload,
};
use app::sources::PortCheck;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::process::{self, Invocation};
use laravel::testing::prelude::*;
use serde_json::Value;

/// Stands for everything in the answers that must not be kept.
const SECRET: &str = "s3cr3t-value";

async fn link(app: &Application, user: &User, source: &str, address: &str) {
    app.post("/linked-accounts")
        .json(json!({ "source": source, "name": source, "address": address, "token": "panel-token" }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
}

async fn sync(app: &Application, user: &User) {
    app.post("/syncs").acting_as(user).await.assert_redirect();
}

async fn differences() -> laravel::Result<Vec<Difference>> {
    Ok(Graph::load().await?.compare().differences)
}

fn summary(differences: &[Difference]) -> Vec<(DifferenceKind, &str, Option<&str>)> {
    differences
        .iter()
        .map(|difference| (difference.kind, difference.label.as_str(), difference.field))
        .collect()
}

async fn host(hostname: &str, address: &str) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: address,
    })
    .await?;

    Ok(())
}

async fn path_of(hostname: &str) -> laravel::Result<Path> {
    let graph = Graph::load().await?;

    Ok(graph.path(graph.subdomain_named(hostname).expect("the subdomain exists")))
}

fn labels(path: &Path) -> Vec<&str> {
    path.steps.iter().map(|step| step.label.text.as_str()).collect()
}

/// The apps on a server, in order of their names.
async fn apps_on(server: &str) -> laravel::Result<Vec<String>> {
    let graph = Graph::load().await?;
    let server = graph
        .compute_nodes
        .iter()
        .find(|node| node.name == server)
        .expect("the server exists");
    let mut names: Vec<String> = graph
        .workloads
        .iter()
        .filter(|workload| workload.lifecycle == Lifecycle::Active)
        .filter(|workload| {
            graph
                .related(*workload, RelationType::RunsOn)
                .any(|on| on == EntityKey::from(server))
        })
        .filter_map(|workload| {
            let deployment = graph.deployments.iter().find(|one| one.id == workload.deployment_id)?;
            let app = graph.apps.iter().find(|app| app.id == deployment.app_id)?;

            Some(app.service_name.clone())
        })
        .collect();
    names.sort();

    Ok(names)
}

async fn stores() -> laravel::Result<Vec<(String, String)>> {
    let stores = DataStore::query().order_by(DataStore::name).get().await?;

    Ok(stores.into_iter().map(|store| (store.name, store.kind)).collect())
}

async fn assert_no_secrets(app: &Application, user: &User) -> laravel::Result<()> {
    for account in LinkedAccount::query().get().await? {
        assert!(!serde_json::to_string(&account.observation)?.contains(SECRET));
    }

    app.get("/syncs")
        .acting_as(user)
        .await
        .assert_ok()
        .assert_dont_see(SECRET);

    Ok(())
}

fn coolify(http: HttpFake, applications: Value, databases: Value, of_first: &[&str]) -> HttpFake {
    let resources: Vec<Value> = of_first
        .iter()
        .map(|uuid| json!({ "uuid": uuid, "name": uuid }))
        .collect();
    let server = |uuid: &str, name: &str, ip: &str| json!({ "id": 1, "uuid": uuid, "name": name, "ip": ip, "user": "root", "port": 22 });
    let proxy = json!({ "type": "TRAEFIK", "status": "running", "last_saved_proxy_configuration": SECRET });

    http.with("coolify.example.com/api/v1/servers/srv-own*", {
        let mut details = server("srv-own", "localhost", "host.docker.internal");
        details["proxy"] = proxy.clone();
        details["settings"] = json!({ "public_ipv4": "203.0.113.20", "sentinel_token": SECRET });
        details["resources"] = json!(resources);
        details
    })
    .with("coolify.example.com/api/v1/servers/srv-worker*", {
        let mut details = server("srv-worker", "Worker", "203.0.113.21");
        details["proxy"] = proxy;
        details["settings"] = json!({ "public_ipv4": null });
        details["resources"] = json!([{ "uuid": "app-landing", "name": "landing" }]);
        details
    })
    .with(
        "coolify.example.com/api/v1/servers",
        json!([
            server("srv-own", "localhost", "host.docker.internal"),
            server("srv-worker", "Worker", "203.0.113.21"),
        ]),
    )
    .with("coolify.example.com/api/v1/applications", applications)
    .with(
        "coolify.example.com/api/v1/services/svc-blog",
        json!({
            "uuid": "svc-blog",
            "name": "blog",
            "docker_compose": SECRET,
            "applications": [{ "uuid": "a1", "name": "wordpress", "fqdn": "https://blog.example.com", "image": "wordpress:latest" }],
            "databases": [{ "uuid": "d1", "name": "mariadb", "image": "mariadb:11" }],
        }),
    )
    .with(
        "coolify.example.com/api/v1/services",
        json!([{ "uuid": "svc-blog", "name": "blog", "docker_compose_raw": SECRET }]),
    )
    .with("coolify.example.com/api/v1/databases", databases)
    .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

fn coolify_app(uuid: &str, name: &str, fqdn: Option<&str>, port: &str) -> Value {
    json!({
        "uuid": uuid,
        "name": name,
        "fqdn": fqdn,
        "build_pack": "nixpacks",
        "ports_exposes": port,
        "docker_compose_domains": null,
        "manual_webhook_secret_github": SECRET,
        "http_basic_auth_password": SECRET,
    })
}

fn coolify_apps() -> Vec<Value> {
    vec![
        coolify_app(
            "app-shop",
            "shop",
            Some("https://shop.example.com,https://www.shop.example.com"),
            "3000",
        ),
        // Another app takes care of a part of the same website...
        coolify_app("app-api", "shop-api", Some("https://shop.example.com:8080/api"), "8080"),
        coolify_app("app-queue", "queue", None, "3000"),
        coolify_app("app-landing", "landing", Some("http://landing.example.com"), "80"),
    ]
}

fn coolify_database() -> Value {
    json!({
        "uuid": "db-shop",
        "name": "shop-db",
        "database_type": "standalone-postgresql",
        "image": "postgres:17-alpine",
        "postgres_db": "shop",
        "postgres_user": "shop",
        "postgres_password": SECRET,
        "internal_db_url": format!("postgres://shop:{SECRET}@db-shop:5432/shop"),
    })
}

const ON_FIRST: [&str; 5] = ["app-shop", "app-api", "app-queue", "svc-blog", "db-shop"];

#[laravel::test]
async fn apps_in_coolify_are_found_behind_its_proxy(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    create!(Domain::factory() { name: "example.com" }).await?;
    host("shop.example.com", "203.0.113.20").await?;
    host("landing.example.com", "203.0.113.21").await?;

    let http = coolify(
        client::fake(),
        json!(coolify_apps()),
        json!([coolify_database()]),
        &ON_FIRST,
    );
    link(&app, &user, "coolify", "https://coolify.example.com").await;
    http.assert_sent(|request| request.has_header("authorization", "Bearer panel-token"));

    assert_eq!(summary(&differences().await?), []);
    assert_eq!(
        apps_on("coolify.example.com").await?,
        ["blog.example.com", "queue", "shop-api", "shop.example.com"]
    );
    assert_eq!(apps_on("worker").await?, ["landing.example.com"]);
    let store = |name: &str, kind: &str| (name.to_owned(), kind.to_owned());
    assert_eq!(
        stores().await?,
        [
            store("blog/mariadb (coolify.example.com)", "mariadb"),
            store("shop-db (coolify.example.com)", "postgresql"),
        ]
    );
    assert_eq!(DataResource::query().first_or_fail().await?.name, "shop");

    // Nobody pays a provider for a panel of one's own...
    assert_eq!(Provider::query().count().await?, 0);
    let hop = Hop::query().order_by(Hop::id).first_or_fail().await?;
    assert_eq!(hop.managed_by.as_deref(), Some("coolify"));

    let path = path_of("shop.example.com").await?;
    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(
        labels(&path),
        [
            "203.0.113.20",
            "203.0.113.20",
            "traefik (coolify.example.com)",
            "shop.example.com (Production) web",
            "coolify.example.com",
        ]
    );
    assert_eq!(path_of("landing.example.com").await?.status, PathStatus::Complete);

    let graph = Graph::load().await?;
    let wrong = [
        ProblemCode::PortMismatch,
        ProblemCode::DuplicateMatch,
        ProblemCode::ListenerConflict,
    ];
    assert!(
        !graph
            .problems(&graph.paths())
            .iter()
            .any(|problem| wrong.contains(&problem.code))
    );

    assert_no_secrets(&app, &user).await
}

#[laravel::test]
async fn a_panel_server_that_someone_changes_is_not_added_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = coolify(client::fake(), json!(coolify_apps()), json!([]), &ON_FIRST);
    link(&app, &user, "coolify", "https://coolify.example.com").await;
    let worker = ComputeNode::query()
        .filter(ComputeNode::name.eq("worker"))
        .first_or_fail()
        .await?;

    app.put(format!("/compute-nodes/{}", worker.id))
        .json(json!({
            "name": "server-gudang",
            "category": "host",
            "recorded_public_ip": null,
            "details": { "lifecycle": "active" },
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(ComputeNode::find_or_fail(worker.id).await?.recorded_public_ip(), None);
    sync(&app, &user).await;

    assert_eq!(ComputeNode::query().count().await?, 2);
    assert_eq!(apps_on("server-gudang").await?, ["landing.example.com"]);

    Ok(())
}

#[laravel::test]
async fn what_is_removed_in_a_panel_is_reported_and_kept(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    {
        let _http = coolify(
            client::fake(),
            json!(coolify_apps()),
            json!([coolify_database()]),
            &ON_FIRST,
        );
        link(&app, &user, "coolify", "https://coolify.example.com").await;
    }
    // Someone else's app on the same server isn't up to Coolify...
    let server = ComputeNode::query()
        .filter(ComputeNode::name.eq("coolify.example.com"))
        .first_or_fail()
        .await?;
    let own = create!(App {
        service_name: "monitoring"
    })
    .await?;
    let deployment = create!(Deployment {
        app: &own,
        environment_id: Environment::query().first_or_fail().await?.id,
    })
    .await?;
    let own = create!(Workload {
        deployment: &deployment,
        role: "web",
    })
    .await?;
    app::actions::relate(&own, RelationType::RunsOn, &server).await?;

    let left = json!([coolify_app(
        "app-landing",
        "landing",
        Some("http://landing.example.com"),
        "80"
    )]);
    let _http = coolify(client::fake(), left.clone(), json!([]), &["svc-blog"]);
    sync(&app, &user).await;

    use DifferenceKind::Gone;
    let gone = [
        (Gone, "queue (Production) web", None),
        (Gone, "shop-api (Production) web", None),
        (Gone, "shop-db (coolify.example.com)", None),
        (Gone, "shop.example.com (Production) web", None),
    ];
    let found = differences().await?;
    assert!(found.iter().all(|difference| difference.kind == Gone));
    let found: Vec<_> = summary(&found);
    for expected in &gone {
        assert!(found.contains(expected), "{expected:?} isn't in {found:?}");
    }
    // The rules of shop.example.com with and without /api, and the one of www.shop.example.com...
    assert_eq!(found.len(), 4 + 3);

    // It's also noticed by the same panel when it was unlinked for a while...
    let account = LinkedAccount::query().first_or_fail().await?;
    app.delete(format!("/linked-accounts/{}", account.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(summary(&differences().await?), []);
    link(&app, &user, "coolify", "https://coolify.example.com").await;
    assert_eq!(differences().await?.len(), 7);

    let keys: Vec<_> = differences()
        .await?
        .into_iter()
        .map(|difference| difference.key)
        .collect();
    app::actions::apply_differences(&keys).await?;
    assert_eq!(summary(&differences().await?), []);
    assert_eq!(Workload::find_or_fail(own.id).await?.lifecycle, Lifecycle::Active);
    assert_eq!(apps_on("coolify.example.com").await?.len(), 2);

    Ok(())
}

#[laravel::test]
async fn an_app_that_someone_retired_is_not_added_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = coolify(client::fake(), json!(coolify_apps()), json!([]), &ON_FIRST);
    link(&app, &user, "coolify", "https://coolify.example.com").await;
    let workloads = Workload::query().count().await?;
    let mut queue = App::query()
        .filter(App::service_name.eq("queue"))
        .first_or_fail()
        .await?;
    update!(queue {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;

    sync(&app, &user).await;

    assert_eq!(Workload::query().count().await?, workloads);
    assert_eq!(summary(&differences().await?), []);

    Ok(())
}

fn dokploy() -> HttpFake {
    let answer = |answer: Value| {
        move |request: &Request| {
            if request.has_header("x-api-key", "panel-token") {
                client::response().json(answer.clone())
            } else {
                client::response()
                    .status(401)
                    .json(json!({ "message": "UNAUTHORIZED" }))
            }
        }
    };
    let application = |id: &str, name: &str, server: Option<&str>, domains: Value| {
        json!({
            "applicationId": id,
            "name": name,
            "appName": format!("{name}-{id}"),
            "serverId": server,
            "buildType": "nixpacks",
            "env": SECRET,
            "refreshToken": SECRET,
            "domains": domains,
        })
    };
    let domain = |host: &str, https: bool, port: u16, enabled: bool| json!({ "domainId": host, "host": host, "https": https, "port": port, "path": "/", "enabled": enabled });
    let postgres = |id: &str, database: &str| {
        json!({
            "postgresId": id,
            "name": "db",
            "appName": format!("db-{id}"),
            "serverId": null,
            "databaseName": database,
            "databaseUser": "app",
            "databasePassword": SECRET,
            "externalPort": if id == "a" { json!(15432) } else { json!(null) },
            "env": SECRET,
        })
    };

    client::fake()
        .with(
            "dokploy.example.com/api/project.all",
            answer(json!([
                {
                    "projectId": "p1",
                    "name": "Toko",
                    "environments": [{
                        "environmentId": "e1",
                        "name": "production",
                        "applications": [
                            { "applicationId": "one", "name": "shop", "applicationStatus": "done" },
                            { "applicationId": "two", "name": "worker", "applicationStatus": "done" },
                        ],
                        "compose": [{ "composeId": "four", "name": "blog", "composeStatus": "done" }],
                        "postgres": [{ "postgresId": "a", "name": "db", "applicationStatus": "done" }],
                        "redis": [],
                    }],
                },
                {
                    "projectId": "p2",
                    "name": "Kantor",
                    "environments": [{
                        "environmentId": "e2",
                        "name": "production",
                        "applications": [{ "applicationId": "three", "name": "worker", "applicationStatus": "done" }],
                        "compose": [],
                        "postgres": [{ "postgresId": "b", "name": "db", "applicationStatus": "done" }],
                    }],
                },
            ])),
        )
        .with(
            "dokploy.example.com/api/server.all",
            json!([{ "serverId": "s1", "name": "Edge", "ipAddress": "10.0.0.7", "sshKeyId": SECRET }]),
        )
        .with("dokploy.example.com/api/settings.getIp", json!("203.0.113.30"))
        .with(
            "dokploy.example.com/api/application.one?applicationId=one",
            application(
                "one",
                "shop",
                None,
                json!([
                    domain("test.example.com", false, 3000, false),
                    domain("shop.example.com", true, 3000, true),
                    domain("admin.example.com", true, 9000, true),
                ]),
            ),
        )
        .with(
            "dokploy.example.com/api/application.one?applicationId=two",
            application("two", "worker", None, json!([])),
        )
        .with(
            "dokploy.example.com/api/application.one?applicationId=three",
            application("three", "worker", None, json!([])),
        )
        .with(
            "dokploy.example.com/api/compose.one?composeId=four",
            json!({
                "composeId": "four",
                "name": "blog",
                "appName": "compose-blog-four",
                "serverId": "s1",
                "composeFile": SECRET,
                "domains": [domain("blog.example.com", false, 80, true)],
            }),
        )
        .with(
            "dokploy.example.com/api/postgres.one?postgresId=a",
            postgres("a", "shop"),
        )
        .with(
            "dokploy.example.com/api/postgres.one?postgresId=b",
            postgres("b", "office"),
        )
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

#[laravel::test]
async fn apps_in_dokploy_are_found_on_every_server(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    host("admin.example.com", "203.0.113.30").await?;
    let _http = dokploy();
    app.swap(PortCheck::fake(["203.0.113.30:15432"]));

    app.post("/linked-accounts")
        .json(
            json!({ "source": "dokploy", "name": "Panel", "address": "https://dokploy.example.com", "token": "wrong" }),
        )
        .acting_as(&user)
        .await
        .assert_invalid(&["token"]);
    link(&app, &user, "dokploy", "https://dokploy.example.com").await;

    assert_eq!(summary(&differences().await?), []);
    // Two projects can use the same names...
    assert_eq!(
        apps_on("dokploy.example.com").await?,
        ["shop.example.com", "worker (worker-three)", "worker (worker-two)"]
    );
    assert_eq!(apps_on("edge").await?, ["blog.example.com"]);
    let names: Vec<_> = stores().await?.into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["db-a (dokploy.example.com)", "db-b (dokploy.example.com)"]);
    assert_eq!(open_databases().await?, ["db-a (dokploy.example.com)"]);

    let path = path_of("admin.example.com").await?;
    assert_eq!(path.status, PathStatus::Complete);
    assert!(labels(&path).contains(&"shop.example.com (Production) web"));
    let graph = Graph::load().await?;
    assert!(
        !graph
            .problems(&graph.paths())
            .iter()
            .any(|problem| problem.code == ProblemCode::PortMismatch)
    );
    assert_eq!(
        graph.server_at("10.0.0.7").map(|server| server.name.as_str()),
        Some("edge")
    );

    assert_no_secrets(&app, &user).await
}

#[laravel::test]
async fn a_refused_panel_keeps_what_was_known(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    {
        let _http = dokploy();
        link(&app, &user, "dokploy", "https://dokploy.example.com").await;
    }
    let _http = client::fake().with("*", 401);
    sync(&app, &user).await;

    let account = LinkedAccount::query().first_or_fail().await?;
    assert_eq!(account.failure, Some(SyncFailure::Unauthorized));
    assert_eq!(account.observation.hosts.len(), 2);
    assert_eq!(summary(&differences().await?), []);

    Ok(())
}

fn container(name: &str, image: &str, labels: Value, ports: Value) -> Value {
    json!({
        "Id": name,
        "Names": [format!("/{name}")],
        "Image": image,
        "Command": SECRET,
        "Labels": labels,
        "Ports": ports,
        "State": "running",
    })
}

fn portainer(http: HttpFake, status: u8, containers: Value) -> HttpFake {
    let environment = |id: u8, name: &str, kind: u8, url: &str, status: u8| {
        json!({
            "Id": id, "Name": name, "Type": kind, "URL": url, "PublicURL": "", "Status": status,
            "AzureCredentials": { "AuthenticationKey": SECRET }, "EdgeKey": SECRET,
        })
    };

    http.with(
        "portainer.example.com:9443/api/endpoints/1/docker/containers/json*",
        containers,
    )
    .with(
        "portainer.example.com:9443/api/endpoints",
        json!([
            environment(1, "local", 1, "unix:///var/run/docker.sock", status),
            environment(2, "Lama", 2, "tcp://10.0.0.9:9001", 2),
            environment(3, "cluster", 7, "", 1),
        ]),
    )
    .with("cloudflare-dns.com/dns-query*", |request: &Request| {
        if request.url().contains("portainer.example.com") {
            client::response().json(json!({ "Status": 0, "Answer": [{ "type": 1, "data": "203.0.113.20" }] }))
        } else {
            client::response().json(json!({ "Status": 3 }))
        }
    })
}

fn containers() -> Value {
    let replica = |number: u8| {
        container(
            &format!("toko-web-{number}"),
            "ghcr.io/example/toko:1.4",
            json!({
                "com.docker.compose.project": "toko",
                "com.docker.compose.service": "web",
                "traefik.enable": "true",
                "traefik.http.routers.toko.rule": "Host(`toko.example.com`)",
                "traefik.http.routers.toko.tls": "true",
                "traefik.http.services.toko.loadbalancer.server.port": "3000",
            }),
            json!([{ "PrivatePort": 3000, "Type": "tcp" }]),
        )
    };

    json!([
        container(
            "traefik",
            "traefik:v3.5",
            json!({}),
            json!([{ "IP": "0.0.0.0", "PrivatePort": 443, "PublicPort": 443, "Type": "tcp" }])
        ),
        container(
            "portainer",
            "portainer/portainer-ce:lts",
            json!({}),
            json!([{ "PrivatePort": 9443, "PublicPort": 9443, "Type": "tcp" }])
        ),
        replica(1),
        replica(2),
        container(
            "toko-db-1",
            "postgres:17",
            json!({ "com.docker.compose.project": "toko", "com.docker.compose.service": "db" }),
            json!([{ "PrivatePort": 5432, "Type": "tcp" }])
        ),
        container(
            "grafana",
            "grafana/grafana",
            json!(null),
            json!([{ "IP": "0.0.0.0", "PrivatePort": 3000, "PublicPort": 8300, "Type": "tcp" }])
        ),
        container("cron", "example/cron", json!({}), json!([])),
        container(
            "cache.1.k2j3h4g5f6d7s8a9q0w1e2r3t",
            "redis:8",
            json!({ "com.docker.swarm.service.name": "cache" }),
            json!(null)
        ),
    ])
}

#[laravel::test]
async fn containers_in_portainer_become_apps(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    host("toko.example.com", "203.0.113.20").await?;
    {
        let _http = portainer(client::fake(), 1, containers());
        link(&app, &user, "portainer", "https://portainer.example.com:9443").await;
    }

    assert_eq!(summary(&differences().await?), []);
    assert_eq!(ComputeNode::query().count().await?, 1);
    assert_eq!(apps_on("portainer.example.com").await?, ["grafana", "toko.example.com"]);
    let names: Vec<_> = stores().await?.into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        ["cache (portainer.example.com)", "toko-db-1 (portainer.example.com)"]
    );
    assert_eq!(path_of("toko.example.com").await?.status, PathStatus::Complete);
    assert_no_secrets(&app, &user).await?;

    // Nothing is known about a server that Portainer can't reach...
    let _http = portainer(client::fake(), 2, json!([]));
    sync(&app, &user).await;
    assert_eq!(summary(&differences().await?), []);

    Ok(())
}

#[laravel::test]
async fn portainer_leaves_the_apps_of_another_panel_alone(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let of_coolify = json!([
        container(
            "app-shop-093412",
            "app-shop:latest",
            json!({
                "traefik.enable": "true",
                "traefik.http.routers.http-0-shop.rule": "Host(`shop.example.com`)",
                "traefik.http.routers.http-1-shop.rule": "Host(`www.shop.example.com`)",
            }),
            json!([{ "PrivatePort": 3000, "Type": "tcp" }]),
        ),
        container(
            "db-shop",
            "postgres:17-alpine",
            json!({}),
            json!([{ "PrivatePort": 5432, "PublicPort": 5432, "Type": "tcp" }])
        ),
    ]);
    let _http = coolify(
        portainer(client::fake(), 1, of_coolify),
        json!(coolify_apps()),
        json!([coolify_database()]),
        &ON_FIRST,
    );
    link(&app, &user, "coolify", "https://coolify.example.com").await;
    let apps = App::query().count().await?;
    let rules = HopRule::query().count().await?;

    link(&app, &user, "portainer", "https://portainer.example.com:9443").await;

    assert_eq!(App::query().count().await?, apps);
    assert_eq!(HopRule::query().count().await?, rules);
    assert_eq!(summary(&differences().await?), []);

    Ok(())
}

/// What a server with its own proxy in front of the same shop says about itself.
const SPECS: &str = "hostname panel
cpus 4
memory 8192000
available 4096000
uptime 86400.00 1000.00
system Ubuntu 24.04 LTS
virtualization kvm
address eth0 203.0.113.20/24
disk /dev/vda1 80000000 20000000 /
---layer8-discovery---
===listeners===
LISTEN 0 511 127.0.0.1:3000 0.0.0.0:* users:((\"node\",pid=101,fd=18))
proc\t101\tnode\t/usr/bin/node\t/var/www/shop
===docker===
container\tdb-shop\tpostgres:17-alpine\t172.18.0.2,\t5432/tcp,
===nginx===
>>>source:/etc/nginx
http {
    server {
        listen 443 ssl;
        server_name shop.example.com;
        location / {
            proxy_pass http://127.0.0.1:3000;
        }
    }
}
===databases===
container\tdb-shop
store\tpostgres\t17.2
database\t8192000\tshop
";

#[laravel::test]
async fn a_server_that_speaks_for_itself_is_believed_first(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _ssh = process::fake().with("ssh *", |_: &Invocation| process::result().output(SPECS));
    let coolify_with =
        |apps: Value, databases: Value, of_first: &[&str]| coolify(client::fake(), apps, databases, of_first);
    let http = coolify_with(json!(coolify_apps()), json!([coolify_database()]), &ON_FIRST);
    app.post("/server-connections")
        .json(json!({ "host": "203.0.113.20", "port": 22, "username": "root" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let server = ComputeNode::query().first_or_fail().await?;
    assert_eq!(Hop::query().count().await?, 1);

    link(&app, &user, "coolify", "https://coolify.example.com").await;

    assert_eq!(summary(&differences().await?), []);
    // Only the queue is new, because nothing leads to it that the server could have noticed...
    assert_eq!(apps_on(&server.name).await?, ["queue", "shop.example.com"]);
    assert_eq!(stores().await?.len(), 1);
    assert_eq!(ComputeNode::query().count().await?, 2);
    assert_eq!(Hop::query().count().await?, 2);

    drop(http);
    let left = json!([coolify_app(
        "app-landing",
        "landing",
        Some("http://landing.example.com"),
        "80"
    )]);
    let _http = coolify_with(left, json!([]), &["svc-blog"]);
    sync(&app, &user).await;
    assert_eq!(
        summary(&differences().await?),
        [(DifferenceKind::Gone, "queue (Production) web", None)]
    );

    Ok(())
}

fn list(items: Value) -> Value {
    json!({ "kind": "List", "apiVersion": "v1", "metadata": { "resourceVersion": "1" }, "items": items })
}

fn kubernetes() -> HttpFake {
    let node = |name: &str, address: &str| {
        json!({
            "metadata": { "name": name, "uid": name },
            "spec": { "podCIDR": "10.42.0.0/24" },
            "status": { "addresses": [
                { "type": "InternalIP", "address": address },
                { "type": "Hostname", "address": name },
            ] },
        })
    };
    let service = |namespace: &str, name: &str, port: u16| {
        json!({
            "metadata": { "name": name, "namespace": namespace },
            "spec": { "type": "ClusterIP", "selector": { "app": name }, "ports": [{ "name": "http", "port": port, "targetPort": 8080, "protocol": "TCP" }] },
        })
    };
    let workload = |namespace: &str, name: &str, image: &str| {
        json!({
            "metadata": { "name": name, "namespace": namespace, "annotations": { "note": SECRET } },
            "spec": { "replicas": 1, "selector": { "matchLabels": { "app": name } }, "template": {
                "metadata": { "labels": { "app": name } },
                "spec": { "containers": [{ "name": name, "image": image, "env": [{ "name": "DB_PASSWORD", "value": SECRET }] }] },
            } },
        })
    };
    let path = |path: &str, service: &str| json!({ "path": path, "pathType": "Prefix", "backend": { "service": { "name": service, "port": { "name": "http" } } } });

    client::fake()
        .with(
            "k8s.example.com:6443/api/v1/nodes",
            list(json!([node("k3s-1", "10.0.0.11"), node("k3s-2", "10.0.0.12")])),
        )
        .with(
            "k8s.example.com:6443/api/v1/services",
            list(json!([
                { "metadata": { "name": "kubernetes", "namespace": "default" }, "spec": { "ports": [{ "name": "https", "port": 443 }] } },
                service("kube-system", "coredns", 53),
                service("toko", "web", 80),
                service("toko", "api", 8000),
                service("toko", "db", 5432),
            ])),
        )
        .with(
            "k8s.example.com:6443/apis/apps/v1/deployments",
            list(json!([
                workload("kube-system", "coredns", "rancher/mirrored-coredns:1.12"),
                workload("toko", "web", "ghcr.io/example/toko:2"),
                workload("toko", "api", "ghcr.io/example/api:2"),
            ])),
        )
        .with(
            "k8s.example.com:6443/apis/apps/v1/statefulsets",
            list(json!([workload("toko", "db", "postgres:17")])),
        )
        .with(
            "k8s.example.com:6443/apis/networking.k8s.io/v1/ingresses",
            list(json!([{
                "metadata": { "name": "toko", "namespace": "toko" },
                "spec": {
                    "ingressClassName": "traefik",
                    "tls": [{ "hosts": ["toko.example.com"], "secretName": "toko-tls" }],
                    "rules": [{ "host": "toko.example.com", "http": { "paths": [path("/api", "api"), path("/", "web")] } }],
                },
                "status": { "loadBalancer": { "ingress": [{ "ip": "203.0.113.40" }] } },
            }])),
        )
        .with("k8s.example.com:6443/apis/gateway.networking.k8s.io/*", 404)
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

#[laravel::test]
async fn a_kubernetes_cluster_runs_on_the_servers_that_are_known(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    host("toko.example.com", "203.0.113.40").await?;
    let first = create!(ComputeNode {
        name: "k3s-1",
        category: ComputeCategory::Host,
    })
    .await?;
    let _http = kubernetes();
    link(&app, &user, "kubernetes", "https://k8s.example.com:6443").await;

    assert_eq!(summary(&differences().await?), []);
    let cluster = ComputeNode::query()
        .filter(ComputeNode::name.eq("kubernetes"))
        .first_or_fail()
        .await?;
    assert_eq!(cluster.category, ComputeCategory::Cluster);
    // The other node isn't in the inventory, and nothing more than its name is known about it...
    assert_eq!(ComputeNode::query().count().await?, 2);
    let graph = Graph::load().await?;
    assert!(
        graph
            .related(&cluster, RelationType::RunsOn)
            .eq([EntityKey::from(&first)])
    );
    assert_eq!(apps_on("kubernetes").await?, ["toko.example.com", "toko/api"]);
    assert_eq!(
        stores().await?,
        [("toko/db (kubernetes)".to_owned(), "postgresql".to_owned())]
    );
    assert_eq!(Hop::query().first_or_fail().await?.kind, "ingress");

    let path = path_of("toko.example.com").await?;
    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(
        labels(&path)[2..],
        [
            "traefik (kubernetes)",
            "toko.example.com (Production) web",
            "kubernetes",
            "k3s-1"
        ]
    );

    assert_no_secrets(&app, &user).await
}

/// The databases that anyone can reach, as far as those are a problem.
async fn open_databases() -> laravel::Result<Vec<String>> {
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths()).into_iter();

    Ok(problems
        .filter(|problem| problem.code == ProblemCode::DatabaseExposed)
        .map(|problem| problem.label)
        .collect())
}

#[laravel::test]
async fn a_database_that_coolify_makes_public_is_reported(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let database = |is_public: bool, port: Value| {
        let mut database = coolify_database();
        database["is_public"] = json!(is_public);
        database["public_port"] = port;
        json!([database])
    };
    app.swap(PortCheck::fake(["203.0.113.20:5433"]));

    {
        let _http = coolify(
            client::fake(),
            json!(coolify_apps()),
            database(false, json!(5433)),
            &ON_FIRST,
        );
        link(&app, &user, "coolify", "https://coolify.example.com").await;
        assert!(open_databases().await?.is_empty());
    }

    {
        let _http = coolify(
            client::fake(),
            json!(coolify_apps()),
            database(true, json!(5433)),
            &ON_FIRST,
        );
        sync(&app, &user).await;
        assert_eq!(open_databases().await?, ["shop-db (coolify.example.com)"]);
    }

    {
        let _http = coolify(
            client::fake(),
            json!(coolify_apps()),
            database(true, json!({})),
            &ON_FIRST,
        );
        sync(&app, &user).await;
        assert!(open_databases().await?.is_empty());
    }

    // Another server behind the same address could be the one that answers...
    {
        let worker = json!({
            "uuid": "srv-worker", "name": "Worker", "ip": "203.0.113.21", "settings": { "public_ipv4": "203.0.113.20" },
        });
        let _http = coolify(
            client::fake().with("coolify.example.com/api/v1/servers/srv-worker*", worker),
            json!(coolify_apps()),
            database(true, json!("5433")),
            &ON_FIRST,
        );
        sync(&app, &user).await;
        assert!(open_databases().await?.is_empty());
    }

    let _http = coolify(
        client::fake(),
        json!(coolify_apps()),
        database(true, json!("5433")),
        &ON_FIRST,
    );
    sync(&app, &user).await;
    assert_eq!(open_databases().await?, ["shop-db (coolify.example.com)"]);

    // Coolify doesn't know what a router or a firewall of the provider keeps out...
    app.swap(PortCheck::fake([]));
    sync(&app, &user).await;
    assert!(open_databases().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_database_that_a_container_publishes_is_reported(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let database = |name: &str, address: &str| {
        let port = json!([{ "IP": address, "PrivatePort": 5432, "PublicPort": 15432, "Type": "tcp" }]);

        container(name, "postgres:17", json!({}), port)
    };
    let documents = container("docs", "mongo:7", json!({}), json!([]));
    let containers = json!([database("open", "0.0.0.0"), database("inside", "127.0.0.1"), documents]);
    let _http = portainer(client::fake(), 1, containers);
    app.swap(PortCheck::fake(["203.0.113.20:15432"]));
    link(&app, &user, "portainer", "https://portainer.example.com:9443").await;

    assert_eq!(open_databases().await?, ["open (portainer.example.com)"]);
    let kinds: Vec<_> = stores().await?.into_iter().map(|(_, kind)| kind).collect();
    assert!(kinds.contains(&"mongodb".to_owned()), "{kinds:?}");

    Ok(())
}
