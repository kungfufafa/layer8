use std::future::IntoFuture;

use app::actions::sync_accounts;
use app::ai::agents::Assistant;
use app::graph::Graph;
use app::models::{ApiToken, Clearance, DnsRecord, EntityType, LinkedAccount, Role, Source, Subdomain, User};
use laravel::ai::Agent;
use laravel::http::Method;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;

/// Who may use a route.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    /// Not up to the role: logging in, setting up, and what the framework serves.
    Outside,
    Anyone,
    Editors,
    Admins,
    /// Anyone with a token of their own instead of a login, only to read.
    Tokens,
}

use Who::{Admins, Anyone, Editors, Outside, Tokens};

/// Every route besides the inventory below, by its methods without `HEAD`.
const ROUTES: &[(&str, Who)] = &[
    ("GET /setup", Outside),
    ("POST /setup", Outside),
    ("GET /login", Outside),
    ("POST /login", Outside),
    ("GET /two-factor-challenge", Outside),
    ("POST /two-factor-challenge", Outside),
    ("GET /reset-password", Outside),
    ("GET /calendar.ics", Outside),
    ("PUT /reset-password", Outside),
    ("GET /api/version", Outside),
    ("GET /api/v1/inventory", Tokens),
    ("GET /api/v1/problems", Tokens),
    ("GET /api/v1/topology", Tokens),
    ("GET /api/v1/renewals", Tokens),
    ("GET /api/v1/ansible", Tokens),
    ("GET /api/v1/terraform", Tokens),
    ("GET /api/v1/ssh-config", Tokens),
    ("GET /api/v1/prometheus-targets", Tokens),
    ("GET /metrics", Outside),
    ("POST /broadcasting/auth", Outside),
    ("GET|POST /_workflow/resume", Outside),
    ("GET /api/{fallback}", Outside),
    ("GET /{fallback}", Outside),
    ("POST /logout", Anyone),
    ("GET /onboarding", Anyone),
    ("POST /onboarding", Anyone),
    ("POST /onboarding/records", Admins),
    ("GET /password/edit", Anyone),
    ("PUT|PATCH /password", Anyone),
    ("POST /two-factor", Anyone),
    ("PUT|PATCH /two-factor", Anyone),
    ("DELETE /two-factor", Anyone),
    ("POST /two-factor/recovery-codes", Anyone),
    ("GET /api-tokens", Anyone),
    ("POST /api-tokens", Anyone),
    ("DELETE /api-tokens/{api_token:id}", Anyone),
    ("POST /calendar-feed", Anyone),
    ("DELETE /calendar-feed", Anyone),
    ("GET /", Anyone),
    ("GET /backups", Anyone),
    ("GET /backup-destinations", Anyone),
    ("GET /backup-destinations/{backup_destination}", Anyone),
    ("GET /backup-destinations/{backup_destination}/files", Anyone),
    ("GET /backup-destinations/{backup_destination}/names", Anyone),
    ("GET /backup-destinations/{backup_destination}/size", Anyone),
    ("GET /backup-destinations/{backup_destination}/folders", Anyone),
    ("GET /conversations", Anyone),
    ("POST /conversations", Anyone),
    ("GET /conversations/{conversation}", Anyone),
    ("DELETE /conversations/{conversation}", Anyone),
    ("POST /conversations/{conversation}/messages", Anyone),
    ("GET /evaluations", Anyone),
    ("GET /mail-checks", Anyone),
    ("GET /zone-checks", Anyone),
    ("GET /monitors", Anyone),
    ("GET /maintenance-windows", Anyone),
    ("GET /problems", Anyone),
    ("GET /renewals", Anyone),
    ("GET /syncs", Anyone),
    ("GET /changes", Anyone),
    ("GET /templates", Anyone),
    ("GET /exports/{export}", Anyone),
    ("GET /settings/edit", Anyone),
    ("GET /topology", Anyone),
    ("GET /api/topology", Anyone),
    ("GET /api/topology/view", Anyone),
    ("GET /api/topology/mermaid", Anyone),
    ("POST /project-assignments", Editors),
    ("POST /deletions", Editors),
    ("POST /syncs", Editors),
    ("POST /applied-differences", Editors),
    ("POST /ignored-differences", Editors),
    ("DELETE /ignored-differences/{ignored_difference}", Editors),
    ("POST /changes/{change}/restoration", Editors),
    ("POST /verifications", Editors),
    ("POST /templates/{template}/applications", Editors),
    ("GET /paths/create", Editors),
    ("POST /paths", Editors),
    ("GET /imports/create", Editors),
    ("GET /imports/{import}", Editors),
    ("POST /imports", Editors),
    ("PUT|PATCH /imports/{import}", Editors),
    ("DELETE /imports/{import}", Editors),
    ("POST /imports/{import}/check", Editors),
    ("POST /imports/{import}/confirmation", Editors),
    ("DELETE /imports/{import}/confirmation", Editors),
    ("POST /kept-records", Editors),
    ("DELETE /kept-records/{kept_record}", Editors),
    ("POST /mail-checks", Editors),
    ("POST /zone-checks", Editors),
    ("POST /monitors", Editors),
    ("PUT|PATCH /monitors/{monitor}", Editors),
    ("DELETE /monitors/{monitor}", Editors),
    ("POST /monitors/{monitor}/pause", Editors),
    ("DELETE /monitors/{monitor}/pause", Editors),
    ("POST /monitors/{monitor}/check", Editors),
    ("POST /maintenance-windows", Editors),
    ("PUT|PATCH /maintenance-windows/{maintenance_window}", Editors),
    ("DELETE /maintenance-windows/{maintenance_window}", Editors),
    ("POST /evaluations", Editors),
    ("POST /findings/{finding}/dismissal", Editors),
    ("DELETE /findings/{finding}/dismissal", Editors),
    ("POST /backup-destinations/{backup_destination}/files", Editors),
    ("DELETE /backup-destinations/{backup_destination}/files", Editors),
    ("POST /storage-transfers", Editors),
    ("DELETE /storage-transfers/{storage_transfer}", Editors),
    ("POST /storage-transfers/{storage_transfer}/retry", Editors),
    ("POST /linked-accounts", Admins),
    ("PUT|PATCH /linked-accounts/{linked_account}", Admins),
    ("DELETE /linked-accounts/{linked_account}", Admins),
    ("POST /server-connections", Admins),
    ("DELETE /server-connections/{server_connection}", Admins),
    ("POST /backup-destinations", Admins),
    ("PUT|PATCH /backup-destinations/{backup_destination}", Admins),
    ("PUT|PATCH /backup-destinations/{backup_destination}/access", Admins),
    ("DELETE /backup-destinations/{backup_destination}", Admins),
    ("GET /backup-destinations/{backup_destination}/authorization", Admins),
    ("GET /auth/google/callback", Admins),
    ("GET /auth/microsoft/callback", Admins),
    ("POST /backup-destinations/{backup_destination}/check", Admins),
    ("POST /backup-destinations/{backup_destination}/host-key", Admins),
    ("POST /backup-destinations/{backup_destination}/encryption", Admins),
    ("DELETE /backup-destinations/{backup_destination}/encryption", Admins),
    ("POST /backup-destinations/{backup_destination}/key-disclosure", Admins),
    ("POST /removed-storage-keys", Admins),
    ("POST /rclone-installation", Admins),
    ("POST /backup-plans", Admins),
    ("POST /file-plans", Admins),
    ("PUT|PATCH /backup-plans/{backup_plan}", Admins),
    ("DELETE /backup-plans/{backup_plan}", Admins),
    ("PUT|PATCH /self-backup-plan", Admins),
    ("DELETE /self-backup-plan", Admins),
    ("POST /self-backups", Admins),
    ("POST /backups", Admins),
    ("GET /backups/{backup}/files/{file}", Admins),
    ("POST /backups/{backup}/restores", Admins),
    ("POST /backups/{backup}/test", Admins),
    ("POST /notification-channels", Admins),
    ("PUT|PATCH /notification-channels/{notification_channel}", Admins),
    ("DELETE /notification-channels/{notification_channel}", Admins),
    ("POST /notification-channels/{notification_channel}/pause", Admins),
    ("DELETE /notification-channels/{notification_channel}/pause", Admins),
    ("POST /telegram-chats", Admins),
    ("POST /telegram-messages", Admins),
    ("POST /channel-tests", Admins),
    ("POST /ai-connections", Admins),
    ("PUT|PATCH /ai-connections/{ai_connection}", Admins),
    ("DELETE /ai-connections/{ai_connection}", Admins),
    ("POST /ai-models", Admins),
    ("POST /published-differences", Admins),
    ("POST /zone-edits", Admins),
    ("POST /zone-edits/{zone_edit}/reversal", Admins),
    ("PUT|PATCH /settings", Admins),
    ("POST /kinds", Admins),
    ("DELETE /kinds/{kind}", Admins),
    ("GET /users", Admins),
    ("POST /users", Admins),
    ("PUT|PATCH /users/{user}", Admins),
    ("DELETE /users/{user}", Admins),
    ("PUT|PATCH /users/{user}/access", Admins),
    ("DELETE /users/{user}/calendar-feed", Admins),
    ("POST /users/{user}/password-reset", Admins),
    ("DELETE /users/{user}/two-factor", Admins),
];

/// The inventory, which anyone may read and editors may change, by its path and its id.
const INVENTORY: &[(&str, &str)] = &[
    ("domains", "domain"),
    ("subdomains", "subdomain"),
    ("dns-records", "dns_record"),
    ("networks", "network"),
    ("ips", "ip"),
    ("hops", "hop"),
    ("hop-listeners", "hop_listener"),
    ("hop-rules", "hop_rule"),
    ("certificates", "certificate"),
    ("compute-nodes", "compute_node"),
    ("environments", "environment"),
    ("apps", "app"),
    ("deployments", "deployment"),
    ("workloads", "workload"),
    ("data-stores", "data_store"),
    ("data-resources", "data_resource"),
    ("external-services", "external_service"),
    ("policies", "policy"),
    ("clients", "client"),
    ("projects", "project"),
    ("providers", "provider"),
    ("subscriptions", "subscription"),
    ("teams", "team"),
    ("people", "person"),
];

fn decided() -> Vec<(String, Who)> {
    let mut routes: Vec<_> = ROUTES.iter().map(|(route, who)| ((*route).to_owned(), *who)).collect();

    for (path, id) in INVENTORY {
        routes.push((format!("GET /{path}"), Anyone));
        routes.push((format!("POST /{path}"), Editors));
        routes.push((format!("PUT|PATCH /{path}/{{{id}}}"), Editors));
        routes.push((format!("DELETE /{path}/{{{id}}}"), Editors));
    }

    routes
}

#[laravel::test]
async fn every_route_is_decided(app: Application) {
    let routes: Vec<String> = app
        .routes()
        .iter()
        .map(|route| {
            let methods: Vec<_> = route
                .methods
                .iter()
                .filter(|method| *method != "HEAD")
                .cloned()
                .collect();

            format!("{} {}", methods.join("|"), route.uri)
        })
        .collect();
    let decided: Vec<String> = decided().into_iter().map(|(route, _)| route).collect();

    let undecided: Vec<_> = routes.iter().filter(|route| !decided.contains(route)).collect();
    assert!(
        undecided.is_empty(),
        "Decide who may use these, here and in src/http/middleware/roles.rs: {undecided:#?}"
    );
    let gone: Vec<_> = decided.iter().filter(|route| !routes.contains(route)).collect();
    assert!(gone.is_empty(), "These routes are gone: {gone:#?}");
}

#[laravel::test]
async fn each_role_may_use_what_its_routes_allow(app: Application) -> laravel::Result<()> {
    let _http = client::fake().prevent_stray_requests();
    let users = [
        User::factory().create().await?,
        User::factory().editor().create().await?,
        User::factory().viewer().create().await?,
    ];
    let placeholder = regex::Regex::new(r"\{\w+\}")?;

    for (route, who) in decided() {
        if who == Outside {
            continue;
        }

        let (methods, uri) = route.split_once(' ').unwrap_or_default();
        let method = Method::from_bytes(methods.split('|').next().unwrap_or_default().as_bytes())?;
        // Nothing has this id, so what is allowed ends before it changes anything.
        let uri = placeholder.replace_all(uri, "999999").into_owned();

        for user in &users {
            if who == Tokens {
                let (_, token) = ApiToken::issue(user, "skrip", None, None).await?;
                let status = app.request(method.clone(), &uri).token(&token).await.status();
                assert!(
                    status.is_success() || status == 422,
                    "{route} as {:?} answered {status}",
                    user.role
                );
                app.request(method.clone(), &uri)
                    .acting_as(user)
                    .await
                    .assert_status(401);
                continue;
            }
            let may = match who {
                Anyone | Outside | Tokens => true,
                Editors => user.role != Role::Viewer,
                Admins => user.role == Role::Admin,
            };
            let mut request = app.request(method.clone(), &uri).acting_as(user);
            if method != Method::GET {
                request = request.json(json!({}));
            }
            let status = request.await.status();

            assert_eq!(status == 403, !may, "{route} as {:?} answered {status}", user.role);
        }
    }

    Ok(())
}

/// Cloudflare hosts example.com, and has 192.0.2.10 for www.example.com.
fn cloudflare() -> HttpFake {
    client::fake()
        .with(
            "cloudflare.com/client/v4/zones/zone-1/dns_records*",
            |request: &Request| match request.method().as_str() {
                "GET" => json!({ "result": [{
                    "id": "r1",
                    "name": "www.example.com",
                    "type": "A",
                    "content": "192.0.2.10",
                    "proxied": false,
                    "ttl": 300,
                }] }),
                _ => json!({ "success": true, "result": {} }),
            },
        )
        .with(
            "cloudflare.com/client/v4/zones?*",
            json!({ "result": [{ "id": "zone-1", "name": "example.com", "type": "full" }] }),
        )
        .with("*", json!([]))
}

fn record_input(subdomain_id: u64, target: &str, publish: bool) -> serde_json::Value {
    json!({
        "subdomain_id": subdomain_id,
        "record_type": "A",
        "target": target,
        "proxied": null,
        "publish": publish,
        "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
    })
}

#[laravel::test]
async fn an_editor_can_not_publish_by_any_path(app: Application) -> laravel::Result<()> {
    let editor = User::factory().editor().create().await?;
    let http = cloudflare();
    let subdomain = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.20",
    })
    .await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare"
    })
    .await?;
    sync_accounts().await?;
    let difference_key = async || -> laravel::Result<String> {
        let differences = Graph::load().await?.compare().differences;
        let difference = differences
            .into_iter()
            .find(|difference| difference.entity_type == EntityType::DnsRecord)
            .expect("Cloudflare has another address");

        Ok(difference.key)
    };

    let refused = [
        app.post("/dns-records")
            .json(record_input(subdomain.id, "192.0.2.30", true)),
        app.post("/dns-records").form([("subdomain_id", "1"), ("publish", "1")]),
        app.put(format!("/dns-records/{}", record.id))
            .json(record_input(subdomain.id, "192.0.2.30", true)),
        app.patch(format!("/dns-records/{}?publish=true", record.id))
            .json(record_input(subdomain.id, "192.0.2.30", false)),
        app.delete(format!("/dns-records/{}?publish=1", record.id)),
        app.post("/published-differences")
            .json(json!({ "key": difference_key().await? })),
        app.post("/zone-edits")
            .json(json!({ "domain_id": 1, "fixes": [], "remove": ["www.example.com A 192.0.2.10"] })),
        app.post("/zone-edits/1/reversal"),
    ];
    for request in refused {
        request.acting_as(&editor).await.assert_forbidden();
    }

    http.assert_not_sent(|request| request.method() != "GET");
    assert_eq!(DnsRecord::query().count().await?, 1);
    assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "192.0.2.20");

    // What an editor keeps to Layer8 is still theirs to change, and an admin may publish it.
    app.put(format!("/dns-records/{}", record.id))
        .json(record_input(subdomain.id, "192.0.2.30", false))
        .acting_as(&editor)
        .await
        .assert_valid(&[]);
    http.assert_not_sent(|request| request.method() != "GET");

    app.post("/published-differences")
        .json(json!({ "key": difference_key().await? }))
        .acting_as(&User::factory().create().await?)
        .await
        .assert_valid(&[]);
    http.assert_sent(|request| {
        request.method() == "PATCH"
            && request.url().ends_with("/dns_records/r1")
            && request.data()["content"] == "192.0.2.30"
    });

    Ok(())
}

#[laravel::test]
async fn an_admin_adds_someone_and_changes_what_they_may_do(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/users")
        .json(json!({
            "name": "Sari",
            "email": "Sari@example.com",
            "role": "viewer",
            "password": "kata sandi aman",
            "access": { "sees_all_clients": true },
        }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let sari = User::query()
        .filter(User::email.eq("sari@example.com"))
        .first_or_fail()
        .await?;
    assert_eq!(sari.role, Role::Viewer);

    let logged_in = app
        .post("/login")
        .json(json!({ "email": "sari@example.com", "password": "kata sandi aman" }))
        .await;
    logged_in.assert_redirect_to("/");
    let as_sari = |method: Method, uri: &str| app.request(method, uri).with_cookies_from(&logged_in);

    as_sari(Method::POST, "/domains")
        .json(json!({}))
        .await
        .assert_forbidden();

    app.put(format!("/users/{}", sari.id))
        .json(json!({ "role": "editor" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    as_sari(Method::POST, "/domains")
        .json(json!({}))
        .await
        .assert_status(422);
    as_sari(Method::GET, "/users").await.assert_forbidden();

    app.delete(format!("/users/{}", sari.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.assert_model_missing(&sari).await;
    as_sari(Method::GET, "/").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn the_last_admin_stays_an_admin(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = User::factory().editor().create().await?;

    app.put(format!("/users/{}", admin.id))
        .json(json!({ "role": "editor" }))
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("role", "Layer8 harus punya setidaknya satu admin.")]);
    app.delete(format!("/users/{}", admin.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["role"]);
    assert_eq!(User::find_or_fail(admin.id).await?.role, Role::Admin);

    app.put(format!("/users/{}", editor.id))
        .json(json!({ "role": "admin" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.put(format!("/users/{}", admin.id))
        .json(json!({ "role": "viewer" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert_eq!(User::find_or_fail(admin.id).await?.role, Role::Viewer);

    Ok(())
}

#[laravel::test]
async fn two_admins_can_not_take_away_each_other_at_once(app: Application) -> laravel::Result<()> {
    let (first, second) = (User::factory().create().await?, User::factory().create().await?);

    let (demoted, removed) = tokio::join!(
        app.put(format!("/users/{}", second.id))
            .json(json!({ "role": "viewer" }))
            .acting_as(&first)
            .into_future(),
        app.delete(format!("/users/{}", first.id))
            .acting_as(&second)
            .into_future(),
    );

    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;
    assert_eq!(admins.len(), 1, "{:?} {:?}", demoted.status(), removed.status());

    Ok(())
}

#[laravel::test]
async fn setup_and_the_console_choose_a_role(app: Application) -> laravel::Result<()> {
    app.command("user:create")
        .expects_question("Name", "Sari")
        .expects_question("Email address", "Sari@example.com")
        .expects_password("Password", "kata sandi aman")
        .expects_choice("Role", Role::Editor)
        .await
        .assert_successful();

    let sari = User::query()
        .filter(User::email.eq("sari@example.com"))
        .first_or_fail()
        .await?;
    assert_eq!(sari.role, Role::Editor);

    Ok(())
}

#[laravel::test]
async fn the_ai_does_no_more_for_someone_than_they_may(_app: Application) -> laravel::Result<()> {
    for (role, may_change) in [(Role::Admin, true), (Role::Editor, true), (Role::Viewer, false)] {
        let access = Clearance {
            role,
            limits: None,
            storages: Default::default(),
        };
        let assistant = Assistant::new("Server".to_owned(), None, "Asia/Jakarta".to_owned(), access).await?;
        let tools = assistant.tools();

        assert!(tools.find("find_items").is_some());
        assert_eq!(tools.find("propose_changes").is_some(), may_change, "{role:?}");
        assert_eq!(
            tools.find("read_accounts_and_servers").is_some(),
            may_change,
            "{role:?}"
        );
    }

    Ok(())
}
