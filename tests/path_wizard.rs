use app::actions::relate;
use app::graph::{Graph, PathStatus};
use app::models::{
    App, BackupDestination, BackupPlan, BackupSource, Change, Client, ComputeCategory, ComputeNode, DataStore,
    Deployment, DestinationKind, DnsRecord, Domain, Engine, EntityKey, EntityType, Environment, EnvironmentClass,
    Exposure, Frequency, Hop, HopCategory, HopListener, HopRule, HostType, Ip, Monitor, Ownership, Project, Provider,
    RelationType, Role, ServerConnection, ServiceKind, Subdomain, Subscription, TlsMode, User, Workload,
};
use app::sources::Place;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::civil::Date;
use serde_json::Value;

async fn setup_base() -> laravel::Result<(User, Client, Project, Environment, Domain)> {
    let admin = create!(User::factory() {
        name: "Sari",
        role: Role::Admin
    })
    .await?;
    let client = create!(Client { name: "Klien Utama" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Portal Utama"
    })
    .await?;
    let env = create!(Environment {
        name: "Production",
        class: EnvironmentClass::Prod
    })
    .await?;
    let provider = create!(Provider {
        name: "Registrar Utama",
        category: "registrar",
    })
    .await?;
    let domain = create!(Domain { name: "contoh.id" }).await?;
    relate(&domain, RelationType::BelongsToProject, &project).await?;
    relate(&domain, RelationType::RegisteredAt, &provider).await?;
    relate(&domain, RelationType::DnsHostedAt, &provider).await?;
    let subscription = create!(Subscription {
        plan_name: "Domain contoh.id",
        service_kind: ServiceKind::Domain,
        provider: &provider,
        expires_on: Date::constant(2027, 12, 31),
        auto_renew: true,
    })
    .await?;
    relate(&subscription, RelationType::Covers, &domain).await?;
    relate(&provider, RelationType::BelongsToProject, &project).await?;

    Ok((admin, client, project, env, domain))
}

#[laravel::test]
async fn wizard_creates_a_complete_path_with_zero_problems_and_records_author(app: Application) -> laravel::Result<()> {
    let (admin, _client, project, env, _domain) = setup_base().await?;

    let response = app
        .post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": {
                "mode": "new",
                "hostname": "app.contoh.id",
                "lifecycle": "active",
            },
            "dns": {
                "mode": "new",
                "record_type": "A",
                "target": "198.51.100.10",
                "proxied": false,
            },
            "ip": {
                "mode": "new",
                "address": "198.51.100.10",
                "exposure": "public",
            },
            "hop": {
                "mode": "new",
                "hops": [{
                    "mode": "new",
                    "name": "nginx-utama",
                    "category": "proxy",
                    "kind": "nginx",
                    "tls_mode": "terminate",
                    "port": 443,
                    "protocol": "tcp",
                    "runs_on_server": true,
                }],
            },
            "server": {
                "mode": "new",
                "name": "vm-utama-1",
                "category": "host",
                "host_type": "vps",
                "environment_id": env.id,
                "ownership": "self_owned",
                "site": "Jakarta",
            },
            "app": {
                "mode": "new",
                "service_name": "app.contoh.id",
                "framework_kind": "laravel",
                "environment_id": env.id,
                "role": "web",
                "runtime_kind": "php",
                "listen_port": 8080,
            },
        }))
        .await;

    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq("app.contoh.id"))
        .first_or_fail()
        .await?;
    response.assert_redirect_to(format!("/subdomains?item={}", subdomain.id));

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path = paths
        .iter()
        .find(|path| path.subdomain_id == subdomain.id)
        .expect("path created for app.contoh.id");
    assert_eq!(path.status, PathStatus::Complete);
    assert!(path.workload_id.is_some());
    assert_eq!(path.servers.len(), 1);
    assert_eq!(path.listeners.len(), 1);

    let problems = graph.problems(&paths);
    assert!(
        problems.is_empty(),
        "expected zero problems in Masalah for a complete wizard path, found: {problems:#?}"
    );

    let changes = Change::query().get().await?;
    assert!(changes.len() >= 10, "every created entity should have a history entry");
    for change in &changes {
        assert_eq!(
            change.changed_by, "Sari",
            "author must be recorded on every history row"
        );
    }

    Ok(())
}

#[laravel::test]
async fn wizard_supports_skipped_steps_without_invalid_rules(app: Application) -> laravel::Result<()> {
    let (admin, _client, project, env, _domain) = setup_base().await?;

    let response = app
        .post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": {
                "mode": "new",
                "hostname": "partial.contoh.id",
                "lifecycle": "planned",
            },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": {
                "mode": "new",
                "name": "vm-partial",
                "category": "host",
                "host_type": "vps",
                "environment_id": env.id,
                "ownership": "self_owned",
                "site": "Bandung",
            },
            "app": {
                "mode": "new",
                "service_name": "partial.contoh.id",
                "environment_id": env.id,
                "role": "web",
                "listen_port": 3000,
            },
        }))
        .await;

    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq("partial.contoh.id"))
        .first_or_fail()
        .await?;
    response.assert_redirect_to(format!("/subdomains?item={}", subdomain.id));

    assert_eq!(DnsRecord::query().count().await?, 0);
    assert_eq!(Ip::query().count().await?, 0);
    assert_eq!(Hop::query().count().await?, 0);
    assert_eq!(HopRule::query().count().await?, 0);
    assert_eq!(ComputeNode::query().count().await?, 1);
    assert_eq!(Workload::query().count().await?, 1);

    let graph = Graph::load().await?;
    let path = graph.path(&subdomain);
    assert_eq!(path.status, PathStatus::NoDns);

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": { "mode": "new", "hostname": "hoponly.contoh.id" },
            "dns": { "mode": "new", "record_type": "A", "target": "198.51.100.22" },
            "ip": { "mode": "new", "address": "198.51.100.22", "exposure": "public" },
            "hop": {
                "mode": "new",
                "hops": [{ "mode": "new", "name": "edge-proxy", "category": "proxy", "port": 443, "protocol": "tcp" }],
            },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_valid(&[]);

    assert_eq!(Hop::query().count().await?, 1);
    assert_eq!(HopListener::query().count().await?, 1);
    assert_eq!(HopRule::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn wizard_rolls_back_all_steps_and_maps_validation_errors_to_the_right_step(
    app: Application,
) -> laravel::Result<()> {
    let (admin, _client, project, _env, _domain) = setup_base().await?;

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": { "mode": "new", "hostname": "rollback.contoh.id" },
            "dns": { "mode": "new", "record_type": "A", "target": "198.51.100.55" },
            "ip": { "mode": "new", "address": "198.51.100.55", "exposure": "public" },
            "hop": {
                "mode": "new",
                "hops": [{ "mode": "new", "name": "proxy-rb", "category": "proxy", "port": 443, "protocol": "tcp" }],
            },
            "server": { "mode": "new", "name": "vm-rb", "category": "host" },
            "app": {
                "mode": "new",
                "service_name": "rollback.contoh.id",
                "environment_id": null,
                "role": "web",
                "listen_port": 8080,
            },
        }))
        .await
        .assert_invalid(&["app.environment_id"]);

    assert_eq!(Subdomain::query().count().await?, 0);
    assert_eq!(DnsRecord::query().count().await?, 0);
    assert_eq!(Ip::query().count().await?, 0);
    assert_eq!(Hop::query().count().await?, 0);
    assert_eq!(HopListener::query().count().await?, 0);
    assert_eq!(HopRule::query().count().await?, 0);
    assert_eq!(ComputeNode::query().count().await?, 0);
    assert_eq!(App::query().count().await?, 0);
    assert_eq!(Deployment::query().count().await?, 0);
    assert_eq!(Workload::query().count().await?, 0);
    assert_eq!(Change::query().count().await?, 0);

    let env = Environment::query().first_or_fail().await?;
    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": { "mode": "new", "hostname": "badpath.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": {
                "mode": "new",
                "hops": [{
                    "mode": "new",
                    "name": "proxy-badpath",
                    "category": "proxy",
                    "port": 443,
                    "protocol": "tcp",
                    "match_path": "api-without-slash",
                }],
            },
            "server": { "mode": "skip" },
            "app": {
                "mode": "new",
                "service_name": "badpath.contoh.id",
                "environment_id": env.id,
                "role": "web",
                "listen_port": 8080,
            },
        }))
        .await
        .assert_invalid(&["hop.hops.0.match_path"]);

    assert_eq!(Subdomain::query().count().await?, 0);
    assert_eq!(Hop::query().count().await?, 0);
    assert_eq!(App::query().count().await?, 0);

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "subdomain": {
                "mode": "new",
                "hostname": "secret.contoh.id",
                "notes": "password=supersecretpassword123",
            },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["subdomain.notes"]);
    assert_eq!(Subdomain::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn duplicate_path_reuses_shared_infra_and_excludes_secrets_monitors_backups_and_synced_data(
    app: Application,
) -> laravel::Result<()> {
    let (admin, _client, project, env, domain) = setup_base().await?;

    let source_sub = create!(Subdomain {
        hostname: "lama.contoh.id",
        domain: &domain,
        notes: "catatan-rahasia-lama",
    })
    .await?;
    relate(&source_sub, RelationType::BelongsToProject, &project).await?;
    create!(DnsRecord {
        subdomain: &source_sub,
        record_type: "A",
        target: "198.51.100.88",
        proxied: true,
        attributes: json!({ "account_id": 42, "discovered": true, "record_id": "cf-rec-99" }),
    })
    .await?;
    let ip = create!(Ip {
        address: "198.51.100.88",
        exposure: Exposure::Public,
    })
    .await?;
    relate(&ip, RelationType::BelongsToProject, &project).await?;
    let server = create!(ComputeNode {
        name: "vps-bersama",
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
        environment: &env,
        ownership: Ownership::SelfOwned,
        site: "Jakarta",
        provider_ref: "sync-instance-999",
        attributes: json!({ "account_id": 42, "discovered": true }),
    })
    .await?;
    relate(&server, RelationType::BelongsToProject, &project).await?;
    let hop = create!(Hop {
        name: "nginx-bersama",
        category: HopCategory::Proxy,
        kind: "nginx",
        tls_mode: TlsMode::Terminate,
        attributes: json!({ "discovered": true, "server_id": server.id }),
    })
    .await?;
    relate(&hop, RelationType::BelongsToProject, &project).await?;
    relate(&hop, RelationType::RunsOn, &server).await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16,
        protocol: "tcp",
    })
    .await?;
    let existing_app = create!(App {
        service_name: "lama.contoh.id",
        framework_kind: "laravel",
        tier: 2u8,
    })
    .await?;
    relate(&existing_app, RelationType::BelongsToProject, &project).await?;
    let deployment = create!(Deployment {
        app: &existing_app,
        environment: &env,
    })
    .await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        runtime_category: "runtime",
        runtime_kind: "php",
        listen_port: 8080u16,
        attributes: json!({ "discovered": true }),
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &server).await?;
    create!(HopRule {
        listener: &listener,
        match_host: "lama.contoh.id",
        match_path: "/v1",
        target_workload: &workload,
        target_port: 8080u16,
    })
    .await?;

    create!(ServerConnection {
        compute_node_id: server.id,
        host: "10.9.8.7",
        port: 22,
        username: "ssh-user-rahasia",
        host_key: "",
    })
    .await?;
    create!(Monitor {
        subdomain_id: source_sub.id,
        name: "Monitor lama",
    })
    .await?;
    let store = create!(DataStore {
        name: "db-lama",
        kind: "postgresql",
    })
    .await?;
    let dest = create!(BackupDestination {
        name: "Gudang backup",
        kind: DestinationKind::Other,
        config: "{}",
    })
    .await?;
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: dest.id,
        source: BackupSource::Database(Place {
            engine: Engine::Postgres,
            container: None,
        }),
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;

    let page = app
        .get(format!("/paths/create?from={}", source_sub.id))
        .acting_as(&admin)
        .await;
    page.assert_ok();
    let body = page.text();
    assert!(
        !body.contains("ssh-user-rahasia"),
        "SSH login must never appear in duplicate"
    );
    assert!(!body.contains("sync-instance-999"), "provider_ref must never be copied");
    assert!(
        !body.contains("cf-rec-99"),
        "synced DNS attributes must never be copied"
    );
    assert!(!body.contains("catatan-rahasia-lama"), "notes must not be copied");
    assert!(!body.contains("Monitor lama"), "monitors must never be copied");
    assert!(!body.contains("Gudang backup"), "backup plans must never be copied");

    let inertia = page.assert_inertia();
    inertia.component("Paths/Create");
    let duplicate: Value = inertia.prop("duplicate").expect("duplicate prop").clone();
    assert_eq!(duplicate["source_hostname"], "lama.contoh.id");
    assert_eq!(duplicate["subdomain"]["hostname"], "");
    assert_eq!(duplicate["dns"]["mode"], "new");
    assert_eq!(duplicate["dns"]["target"], "198.51.100.88");
    assert_eq!(duplicate["dns"]["proxied"], true);
    assert_eq!(duplicate["ip"]["mode"], "existing");
    assert_eq!(duplicate["ip"]["ip_id"], ip.id);
    assert_eq!(duplicate["hop"]["mode"], "existing");
    assert_eq!(duplicate["hop"]["hops"][0]["hop_id"], hop.id);
    assert_eq!(duplicate["hop"]["hops"][0]["listener_id"], listener.id);
    assert_eq!(duplicate["hop"]["hops"][0]["match_path"], "/v1");
    assert_eq!(duplicate["server"]["mode"], "existing");
    assert_eq!(duplicate["server"]["compute_node_id"], server.id);
    assert_eq!(duplicate["app"]["mode"], "new");
    assert_eq!(duplicate["app"]["workload_id"], workload.id);
    assert_eq!(duplicate["app"]["listen_port"], 8080);

    let mut payload = duplicate;
    payload["subdomain"]["hostname"] = json!("baru.contoh.id");
    app.post("/paths")
        .acting_as(&admin)
        .json(payload)
        .await
        .assert_valid(&[]);

    assert_eq!(Ip::query().count().await?, 1);
    assert_eq!(Hop::query().count().await?, 1);
    assert_eq!(HopListener::query().count().await?, 1);
    assert_eq!(ComputeNode::query().count().await?, 1);

    assert_eq!(Subdomain::query().count().await?, 2);
    assert_eq!(DnsRecord::query().count().await?, 2);
    assert_eq!(HopRule::query().count().await?, 2);
    assert_eq!(App::query().count().await?, 2);
    assert_eq!(Workload::query().count().await?, 2);

    assert_eq!(ServerConnection::query().count().await?, 1);
    assert_eq!(Monitor::query().count().await?, 1);
    assert_eq!(BackupPlan::query().count().await?, 1);

    let new_sub = Subdomain::query()
        .filter(Subdomain::hostname.eq("baru.contoh.id"))
        .first_or_fail()
        .await?;
    let new_dns = DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(new_sub.id))
        .first_or_fail()
        .await?;
    assert_eq!(new_dns.attributes, json!({}));

    let graph = Graph::load().await?;
    let new_path = graph.path(&new_sub);
    assert_eq!(new_path.status, PathStatus::Complete);
    assert_eq!(new_path.servers, vec![server.id]);
    assert_eq!(new_path.listeners, vec![listener.id]);

    Ok(())
}

#[laravel::test]
async fn limited_editor_is_scoped_and_viewer_is_refused(app: Application) -> laravel::Result<()> {
    let (_admin, client_a, project_a, env, domain_a) = setup_base().await?;

    let client_b = create!(Client {
        name: "Klien Rahasia B"
    })
    .await?;
    let project_b = create!(Project {
        client: &client_b,
        name: "Project Rahasia B"
    })
    .await?;
    let domain_b = create!(Domain { name: "rahasia-b.id" }).await?;
    relate(&domain_b, RelationType::BelongsToProject, &project_b).await?;
    let sub_b = create!(Subdomain {
        hostname: "app.rahasia-b.id",
        domain: &domain_b,
    })
    .await?;
    let ip_b = create!(Ip {
        address: "198.51.100.200",
        exposure: Exposure::Public,
    })
    .await?;
    relate(&ip_b, RelationType::BelongsToProject, &project_b).await?;
    let server_b = create!(ComputeNode {
        name: "server-rahasia-b",
        category: ComputeCategory::Host,
    })
    .await?;
    relate(&server_b, RelationType::BelongsToProject, &project_b).await?;

    let sub_a = create!(Subdomain {
        hostname: "alfa.contoh.id",
        domain: &domain_a,
    })
    .await?;
    relate(&sub_a, RelationType::BelongsToProject, &project_a).await?;
    create!(DnsRecord {
        subdomain: &sub_a,
        record_type: "A",
        target: "198.51.100.200",
    })
    .await?;

    let viewer = create!(User::factory() {
        name: "Penonton",
        role: Role::Viewer
    })
    .await?;
    let mut editor = create!(User::factory() {
        name: "Editor Alfa",
        role: Role::Editor
    })
    .await?;
    update!(editor {
        sees_all_clients: false
    })
    .await?;
    editor.clients().attach(client_a.id).await?;

    app.get("/paths/create").acting_as(&viewer).await.assert_forbidden();
    app.get(format!("/paths/create?from={}", sub_a.id))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post("/paths")
        .acting_as(&viewer)
        .json(json!({}))
        .await
        .assert_forbidden();

    let page = app.get("/paths/create").acting_as(&editor).await;
    page.assert_ok();
    let text = page.text();
    assert!(!text.contains("rahasia-b"));
    assert!(!text.contains("Project Rahasia B"));
    assert!(!text.contains("server-rahasia-b"));

    app.get(format!("/paths/create?from={}", sub_b.id))
        .acting_as(&editor)
        .await
        .assert_not_found();

    let dup_page = app
        .get(format!("/paths/create?from={}", sub_a.id))
        .acting_as(&editor)
        .await;
    dup_page.assert_ok();
    let dup = dup_page
        .assert_inertia()
        .prop("duplicate")
        .expect("duplicate prop")
        .clone();
    assert_eq!(dup["ip"]["mode"], "skip");
    assert!(dup["ip"]["ip_id"].is_null());

    app.post("/paths")
        .acting_as(&editor)
        .json(json!({
            "project_id": project_b.id,
            "subdomain": { "mode": "new", "hostname": "cross.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["project_id"]);
    assert_eq!(
        Subdomain::query()
            .filter(Subdomain::hostname.eq("cross.contoh.id"))
            .count()
            .await?,
        0
    );

    app.post("/paths")
        .acting_as(&editor)
        .json(json!({
            "project_id": project_a.id,
            "subdomain": { "mode": "new", "hostname": "cross-ip.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "existing", "ip_id": ip_b.id },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["ip.ip_id"]);

    app.post("/paths")
        .acting_as(&editor)
        .json(json!({
            "project_id": project_a.id,
            "subdomain": { "mode": "new", "hostname": "cross-srv.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "existing", "compute_node_id": server_b.id },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["server.compute_node_id"]);

    app.post("/paths")
        .acting_as(&editor)
        .json(json!({
            "project_id": null,
            "subdomain": { "mode": "new", "hostname": "no-proj.baru-bebas.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["project_id"]);
    assert_eq!(
        Subdomain::query()
            .filter(Subdomain::hostname.eq("no-proj.baru-bebas.id"))
            .count()
            .await?,
        0
    );

    app.post("/paths")
        .acting_as(&editor)
        .json(json!({
            "project_id": project_a.id,
            "subdomain": { "mode": "new", "hostname": "ok.contoh.id" },
            "dns": { "mode": "new", "record_type": "A", "target": "198.51.100.33" },
            "ip": { "mode": "new", "address": "198.51.100.33", "exposure": "public" },
            "hop": {
                "mode": "new",
                "hops": [{ "mode": "new", "name": "alfa-proxy", "category": "proxy", "tls_mode": "terminate", "port": 443, "protocol": "tcp", "runs_on_server": true }],
            },
            "server": { "mode": "new", "name": "alfa-srv", "category": "host", "host_type": "vps", "environment_id": env.id, "ownership": "self_owned", "site": "Jakarta" },
            "app": { "mode": "new", "service_name": "ok.contoh.id", "environment_id": env.id, "role": "web", "listen_port": 8080 },
        }))
        .await
        .assert_valid(&[]);

    let created = Subdomain::query()
        .filter(Subdomain::hostname.eq("ok.contoh.id"))
        .first_or_fail()
        .await?;
    let change = Change::query()
        .filter(Change::entity_type.eq(EntityType::Subdomain))
        .filter(Change::entity_id.eq(created.id))
        .first_or_fail()
        .await?;
    assert_eq!(change.changed_by, "Editor Alfa");
    let graph = Graph::load().await?;
    assert!(
        graph
            .effective_projects(EntityKey::from(&created))
            .ids
            .contains(&project_a.id)
    );

    Ok(())
}

#[laravel::test]
async fn wizard_chains_multiple_hops_and_maps_per_step_errors(app: Application) -> laravel::Result<()> {
    let (admin, _client, project, env, _domain) = setup_base().await?;

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "project_id": project.id,
            "subdomain": { "mode": "new", "hostname": "nat.contoh.id" },
            "dns": { "mode": "new", "record_type": "A", "target": "198.51.100.70" },
            "ip": { "mode": "new", "address": "198.51.100.70", "exposure": "public" },
            "hop": {
                "mode": "new",
                "hops": [
                    { "mode": "new", "name": "router-nat", "category": "forwarding", "port": 443, "protocol": "tcp" },
                    { "mode": "new", "name": "nginx-belakang", "category": "proxy", "tls_mode": "terminate", "port": 443, "protocol": "tcp", "runs_on_server": true },
                ],
            },
            "server": { "mode": "new", "name": "vm-nat", "category": "host", "host_type": "vps", "environment_id": env.id, "ownership": "self_owned", "site": "Jakarta" },
            "app": { "mode": "new", "service_name": "nat.contoh.id", "environment_id": env.id, "role": "web", "listen_port": 8080 },
        }))
        .await
        .assert_valid(&[]);

    let sub = Subdomain::query()
        .filter(Subdomain::hostname.eq("nat.contoh.id"))
        .first_or_fail()
        .await?;
    let graph = Graph::load().await?;
    let path = graph.path(&sub);
    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(path.listeners.len(), 2);

    let dup_page = app
        .get(format!("/paths/create?from={}", sub.id))
        .acting_as(&admin)
        .await;
    dup_page.assert_ok();
    let dup = dup_page
        .assert_inertia()
        .prop("duplicate")
        .expect("duplicate prop")
        .clone();
    assert_eq!(dup["hop"]["hops"].as_array().map(Vec::len), Some(2));

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "subdomain": { "mode": "new", "hostname": "nat.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["subdomain.hostname"]);

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "subdomain": { "mode": "new", "hostname": "badip.contoh.id" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "new", "address": "bukan-ip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["ip.address"]);

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "subdomain": { "mode": "new", "hostname": "baddns.contoh.id" },
            "dns": { "mode": "new", "record_type": "A", "target": "bukan-ip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "skip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["dns.target"]);

    app.post("/paths")
        .acting_as(&admin)
        .json(json!({
            "subdomain": { "mode": "skip" },
            "dns": { "mode": "skip" },
            "ip": { "mode": "skip" },
            "hop": { "mode": "skip", "hops": [] },
            "server": { "mode": "new", "name": "srv-bad", "category": "host", "recorded_public_ip": "not-an-ip" },
            "app": { "mode": "skip" },
        }))
        .await
        .assert_invalid(&["server.recorded_public_ip"]);

    Ok(())
}
