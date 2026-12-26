use std::collections::HashMap;

use app::actions::{delete_entity, mark_checked, refresh_inventory, relate};
use app::graph::{Graph, Problem, ProblemCode, Severity};
use app::models::{
    App, Change, ChangeAction, ComputeCategory, ComputeNode, DataStore, Deployment, DnsRecord, Domain, EntityKey,
    EntityType, GraphSetting, LinkedAccount, Monitor, MonitorStatus, Provider, Relation, RelationType, Role,
    ServerConnection, StackTemplate, Subdomain, SubjectType, Subscription, User, Workload,
};
use app::sources::Observation;
use laravel::db;
use laravel::http::client::{self, HttpFake};
use laravel::lang;
use laravel::model::{create, update};
use laravel::process::{self, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

#[laravel::test]
async fn an_editor_marks_an_item_as_checked(app: Application) -> laravel::Result<()> {
    let sari = create!(User::factory() {
        name: "Sari",
        role: Role::Editor
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    app.travel_to(at("2027-01-10T08:00:00Z"));

    app.post("/verifications")
        .acting_as(&sari)
        .json(json!({ "items": [{ "entity_type": "domain", "id": domain.id }] }))
        .await
        .assert_valid(&[]);

    let check = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(check.action, ChangeAction::Verify);
    assert_eq!(check.summary, "example.com sudah dicek.");
    assert_eq!(check.changed_by, "Sari");

    app.get("/domains")
        .acting_as(&sari)
        .await
        .assert_inertia()
        .equals("items.0.checked", json!({ "by": "Sari", "at": "2027-01-10T08:00:00Z" }));

    Ok(())
}

#[laravel::test]
async fn several_items_and_a_link_are_checked_at_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let registrar = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let link = relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    app.travel_to(at("2027-01-10T08:00:00Z"));

    let response = app
        .post("/verifications")
        .acting_as(&user)
        .json(json!({
            "items": [{ "entity_type": "domain", "id": domain.id }, { "entity_type": "provider", "id": registrar.id }],
            "relations": [link.id],
        }))
        .await;
    response.assert_valid(&[]);

    app.get("/changes")
        .acting_as(&user)
        .with_cookies_from(&response)
        .await
        .assert_inertia()
        .flash("toast.message", "3 item ditandai sudah dicek.");

    let link = Relation::find_or_fail(link.id).await?;
    assert_eq!(
        link.last_verified.map(|date| date.to_string()).as_deref(),
        Some("2027-01-10")
    );

    let check = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(check.subject_type, Some(SubjectType::Relation));
    assert_eq!(check.subject_name, "example.com → Niagahoster");
    assert_eq!(check.summary, "example.com → Niagahoster (Registrar) sudah dicek.");

    let graph = Graph::load().await?;
    assert_eq!(graph.checks.len(), 2);

    Ok(())
}

#[laravel::test]
async fn the_checks_of_a_link_are_found_in_the_history(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    let registrar = Provider::factory().create().await?;
    let link = relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    mark_checked(&[EntityKey::from(&domain)], &[link.id]).await?;

    for query in ["kind=relation".to_owned(), format!("item=relation:{}", link.id)] {
        app.get(format!("/changes?{query}"))
            .acting_as(&user)
            .await
            .assert_inertia()
            .has_count("changes.data", 1)
            .first("changes.data", |change| {
                change
                    .equals("subject_type", "relation")
                    .equals("subject_id", link.id)
                    .etc()
            });
    }

    Ok(())
}

#[laravel::test]
async fn an_item_chosen_twice_is_checked_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    let registrar = Provider::factory().create().await?;
    let link = relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    let item = json!({ "entity_type": "domain", "id": domain.id });

    app.post("/verifications")
        .acting_as(&user)
        .json(json!({ "items": [item, item, item], "relations": [link.id, link.id] }))
        .await
        .assert_valid(&[]);

    assert_eq!(Change::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn only_editors_mark_what_was_checked(app: Application) -> laravel::Result<()> {
    let viewer = create!(User::factory() { role: Role::Viewer }).await?;
    let editor = create!(User::factory() { role: Role::Editor }).await?;
    let domain = Domain::factory().create().await?;
    let input = json!({ "items": [{ "entity_type": "domain", "id": domain.id }] });

    app.post("/verifications")
        .acting_as(&viewer)
        .json(&input)
        .await
        .assert_forbidden();
    app.post("/verifications").json(&input).await.assert_status(401);
    app.assert_database_empty("change_history").await;

    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({}))
        .await
        .assert_invalid_messages(&[("items", "Pilih yang sudah dicek.")]);
    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({ "items": [{ "entity_type": "domain", "id": domain.id + 1 }] }))
        .await
        .assert_invalid_messages(&[("items", "Salah satu item sudah tidak ada.")]);
    app.assert_database_empty("change_history").await;

    Ok(())
}

#[laravel::test]
async fn nothing_is_stale_right_after_the_upgrade(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;
    create!(Change {
        entity_type: EntityKey::from(&domain).entity_type,
        entity_id: domain.id,
        action: ChangeAction::Create,
        summary: "",
        changed_at: at("2024-01-01T08:00:00Z"),
    })
    .await?;

    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-04-01T08:00:00Z"));
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-04-02T08:00:00Z"));
    let problem = stale(&domain).await?.expect("the domain is stale");
    assert_eq!(problem.severity, Severity::Info);
    assert_eq!(problem.values["since"], "2027-01-01");
    assert_eq!(problem.values["days"], 91);
    assert_eq!(problem.values["is_checked"], false);

    Ok(())
}

#[laravel::test]
async fn data_is_stale_from_its_last_check_or_change_whichever_is_later(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;

    app.travel_to(at("2027-03-01T08:00:00Z"));
    Change::record(&domain, ChangeAction::Update, "").await?;

    app.travel_to(at("2027-05-30T08:00:00Z"));
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-05-31T08:00:00Z"));
    let problem = stale(&domain).await?.expect("stale");
    assert_eq!(problem.values["since"], "2027-03-01");
    assert_eq!(problem.values["is_checked"], false);
    assert_eq!(problem.values["is_changed"], true);

    mark_checked(&[EntityKey::from(&domain)], &[]).await?;
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-08-30T08:00:00Z"));
    let problem = stale(&domain).await?.expect("the check is too old");
    assert_eq!(problem.values["since"], "2027-05-31");
    assert_eq!(problem.values["is_checked"], true);

    // Who edits an item by hand looks at it as much as who checks it...
    Change::record(&domain, ChangeAction::Update, "").await?;
    assert!(stale(&domain).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn the_age_limit_is_a_setting(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;
    let save = |days: i64| json!({ "domain_expiry_warn_days": 30, "restore_test_max_days": 90, "verification_max_days": days });

    app.put("/settings")
        .acting_as(&user)
        .json(save(0))
        .await
        .assert_invalid(&["verification_max_days"]);
    app.put("/settings")
        .acting_as(&user)
        .json(save(30))
        .await
        .assert_valid(&[]);

    app.travel_to(at("2027-02-01T08:00:00Z"));
    assert_eq!(stale(&domain).await?.expect("stale").values["days"], 31);

    app.get("/settings/edit")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("verification_max_days", 30);

    Ok(())
}

#[laravel::test]
async fn what_a_monitor_or_a_sync_confirms_does_not_go_stale(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let (website, mut monitor, domain, mut account) = watched().await?;

    app.travel_to(at("2027-12-01T08:00:00Z"));
    update!(monitor {
        checked_at: laravel::now().timestamp()
    })
    .await?;
    update!(account {
        synced_at: laravel::now().timestamp()
    })
    .await?;
    assert!(stale(&website).await?.is_none());
    assert!(stale(&domain).await?.is_none());

    update!(monitor {
        status: MonitorStatus::Down
    })
    .await?;
    assert!(stale(&website).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn what_a_silent_account_or_monitor_confirmed_goes_stale(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let (website, _, domain, _) = watched().await?;

    app.travel_to(at("2027-04-15T08:00:00Z"));
    let problem = stale(&domain).await?.expect("the account stopped reading");
    assert_eq!(problem.values["days"], 104);
    assert_eq!(problem.values["source"], "Cloudflare");
    assert!(stale(&website).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn links_that_people_made_go_stale_where_they_start(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let mut cloudflare = create!(LinkedAccount::factory() { name: "Cloudflare" }).await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let registrar = relate(
        &domain,
        RelationType::RegisteredAt,
        &Provider::factory().create().await?,
    )
    .await?;
    relate(&domain, RelationType::DnsHostedAt, &Provider::factory().create().await?).await?;
    let mut synced = relate(&domain, RelationType::HostedAt, &Provider::factory().create().await?).await?;
    update!(synced {
        source: "Cloudflare",
        account_id: Some(cloudflare.id),
    })
    .await?;

    app.travel_to(at("2027-04-15T08:00:00Z"));
    update!(cloudflare {
        synced_at: laravel::now().timestamp()
    })
    .await?;
    mark_checked(&[EntityKey::from(&domain)], &[]).await?;
    let stale_links = async |count: u64| {
        app.get("/problems")
            .acting_as(&user)
            .await
            .assert_inertia()
            .satisfies("problems", |problems: Vec<Value>| {
                let links: Vec<&Value> = problems
                    .iter()
                    .filter(|problem| problem["code"] == "links_stale")
                    .collect();
                links.len() == 1
                    && links[0]["entity"] == json!({ "entity_type": "domain", "id": domain.id })
                    && links[0]["values"]["count"] == count
            });
    };
    stale_links(2).await;

    mark_checked(&[], &[registrar.id]).await?;
    stale_links(1).await;

    Ok(())
}

#[laravel::test]
async fn what_a_sync_made_and_still_reads_does_not_go_stale(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let _http = panel(client::fake());
    link_panel(&app, &user).await;

    let makers: Vec<(RelationType, String)> = Relation::query()
        .get()
        .await?
        .into_iter()
        .map(|relation| (relation.rel_type, relation.source))
        .collect();
    assert!(makers.len() >= 3, "{makers:?}");
    assert!(makers.iter().all(|(_, source)| source == "Panel"), "{makers:?}");

    app.travel_to(at("2027-04-20T08:00:00Z"));
    refresh_inventory().await?;
    assert_eq!(stale_lines().await?, []);

    // A link that a person adds between what the sync made is still theirs to check...
    let web = deployment_of("web.example.com").await?;
    relate(&web, RelationType::DependsOn, &deployment_of("api").await?).await?;
    app.travel_to(at("2027-07-20T08:00:00Z"));
    refresh_inventory().await?;

    let label = Graph::load().await?.label(EntityKey::from(&web));
    assert_eq!(stale_lines().await?, [(ProblemCode::LinksStale, label)]);

    Ok(())
}

#[laravel::test]
async fn what_a_silent_sync_made_ages_from_its_last_read(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let _http = panel(client::fake());
    link_panel(&app, &user).await;
    app.travel_to(at("2027-02-20T08:00:00Z"));
    refresh_inventory().await?;
    let workload = Workload::query().first_or_fail().await?;

    app.travel_to(at("2027-05-21T08:00:00Z"));
    assert_eq!(stale_lines().await?, []);

    app.travel_to(at("2027-05-22T08:00:00Z"));
    let problem = stale(&workload).await?.expect("the panel stopped reading");
    assert_eq!(problem.values["since"], "2027-02-20");
    assert_eq!(problem.values["source"], "Panel");
    let graph = Graph::load_with_ages().await?;
    let links = graph
        .problems(&graph.paths())
        .into_iter()
        .find(|problem| problem.code == ProblemCode::LinksStale && problem.entity == EntityKey::from(&workload))
        .expect("the link to its server is as old as the read");
    assert_eq!(links.values["count"], 1);

    Ok(())
}

#[laravel::test]
async fn links_that_a_sync_made_before_the_upgrade_stay_its_own(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let mut account = create!(LinkedAccount::factory() { name: "Panel" }).await?;
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
        kind: "vm",
    })
    .await?;
    let mut connection = create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.30",
        port: 22u16,
        username: "root",
    })
    .await?;
    let [store, cache, mirror, copy] = [
        create!(DataStore { name: "web-db" }).await?,
        create!(DataStore { name: "cache" }).await?,
        create!(DataStore { name: "mirror" }).await?,
        create!(DataStore { name: "web-db-copy" }).await?,
    ];
    // The earlier version wrote down where an item came from only in its summary, and nothing on its links...
    for (item, source) in [(&store, "Panel"), (&cache, "vps-1"), (&mirror, "Panel Lama")] {
        create!(Change {
            entity_type: EntityType::DataStore,
            entity_id: item.id,
            action: ChangeAction::Create,
            summary: lang::get!(
                ":name was added from :source.",
                name = item.name.as_str(),
                source = source
            ),
            changed_at: laravel::now().timestamp(),
        })
        .await?;
    }
    let on_server = |item: &DataStore| old_link(RelationType::RunsOn, EntityKey::from(item), EntityKey::from(&server));
    let [by_account, by_server, by_nobody_now] = [
        on_server(&store).await?,
        on_server(&cache).await?,
        on_server(&mirror).await?,
    ];
    let replica = old_link(RelationType::ReplicaOf, EntityKey::from(&store), EntityKey::from(&copy)).await?;

    Relation::name_makers_from_history().await?;
    Relation::find_makers_by_name().await?;

    let maker = async |link: &Relation| -> laravel::Result<_> {
        let link = Relation::find_or_fail(link.id).await?;
        Ok((link.source, link.account_id, link.connection_id))
    };
    assert_eq!(maker(&by_account).await?, ("Panel".to_owned(), Some(account.id), None));
    assert_eq!(
        maker(&by_server).await?,
        ("vps-1".to_owned(), None, Some(connection.id))
    );
    // Nothing goes by that name anymore, so the link keeps only the name...
    assert_eq!(maker(&by_nobody_now).await?, ("Panel Lama".to_owned(), None, None));
    assert_eq!(maker(&replica).await?, (String::new(), None, None));

    app.travel_to(at("2027-04-20T08:00:00Z"));
    update!(account {
        synced_at: laravel::now().timestamp()
    })
    .await?;
    update!(connection {
        read_at: laravel::now().timestamp()
    })
    .await?;
    let graph = Graph::load_with_ages().await?;
    let mut stale_links: Vec<_> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::LinksStale)
        .map(|problem| (graph.label(problem.entity), problem.values["count"].as_u64()))
        .collect();
    stale_links.sort();
    assert_eq!(
        stale_links,
        [("mirror".to_owned(), Some(1)), ("web-db".to_owned(), Some(1))]
    );

    Ok(())
}

#[laravel::test]
async fn links_stay_fresh_when_their_account_gets_a_new_name(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let _http = panel(client::fake());
    link_panel(&app, &user).await;
    let account = LinkedAccount::query().first_or_fail().await?;

    app.put(format!("/linked-accounts/{}", account.id))
        .json(json!({ "name": "Coolify Kantor", "address": "https://coolify.example.com" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(LinkedAccount::find_or_fail(account.id).await?.name, "Coolify Kantor");

    app.travel_to(at("2027-04-20T08:00:00Z"));
    refresh_inventory().await?;
    assert_eq!(stale_lines().await?, []);

    Ok(())
}

#[laravel::test]
async fn links_stay_fresh_when_their_server_gets_a_new_name(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let _ssh = server_over_ssh();
    connect_server(&app, &user).await;
    let server = ComputeNode::query().first_or_fail().await?;
    assert!(Relation::query().count().await? > 0);

    app.put(format!("/compute-nodes/{}", server.id))
        .json(json!({
            "name": "kasir-gudang",
            "category": "host",
            "recorded_public_ip": null,
            "details": { "lifecycle": "active" },
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    app.travel_to(at("2027-04-20T08:00:00Z"));
    refresh_inventory().await?;
    assert_eq!(ComputeNode::find_or_fail(server.id).await?.name, "kasir-gudang");
    assert_eq!(stale_lines().await?, []);

    Ok(())
}

#[laravel::test]
async fn an_account_linked_again_under_its_old_name_reads_what_the_old_one_made(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let _http = panel(client::fake());
    link_panel(&app, &user).await;
    let first = LinkedAccount::query().first_or_fail().await?;
    app.delete(format!("/linked-accounts/{}", first.id))
        .acting_as(&user)
        .await
        .assert_redirect();

    app.travel_to(at("2027-01-10T08:00:00Z"));
    link_panel(&app, &user).await;
    let second = LinkedAccount::query().first_or_fail().await?;
    assert_ne!(second.id, first.id);

    app.travel_to(at("2027-04-20T08:00:00Z"));
    refresh_inventory().await?;
    assert_eq!(stale_lines().await?, []);

    // With no account left to read them, they are up to people again...
    app.delete(format!("/linked-accounts/{}", second.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    let lines = stale_lines().await?;
    assert!(
        lines.iter().any(|(code, _)| *code == ProblemCode::LinksStale),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|(code, _)| *code == ProblemCode::DataStale),
        "{lines:?}"
    );

    Ok(())
}

#[laravel::test]
async fn what_is_made_counts_from_the_day_it_was_made(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    app.travel_to(at("2027-05-01T08:00:00Z"));
    let _http = panel(client::fake());
    let _ssh = server_over_ssh();

    // One of every kind through its form, each pointing at what came before it by the path it was added at...
    let forms: [(&str, &str, Value); 24] = [
        ("clients", "clients", json!({ "name": "Toko Maju" })),
        (
            "projects",
            "projects",
            json!({ "name": "Kasir", "client_id": "clients" }),
        ),
        ("teams", "teams", json!({ "name": "Ops" })),
        ("people", "people", json!({ "name": "Dewi", "active": true })),
        (
            "providers",
            "provider_accounts",
            json!({ "name": "Niagahoster", "kinds": ["registrar"] }),
        ),
        (
            "domains",
            "domains",
            json!({ "name": "tokomaju.example", "renewal": { "expires_on": "2028-05-01", "auto_renew": true } }),
        ),
        (
            "subdomains",
            "subdomains",
            json!({ "hostname": "www.tokomaju.example" }),
        ),
        (
            "dns-records",
            "dns_records",
            json!({ "subdomain_id": "subdomains", "record_type": "a", "target": "192.0.2.40" }),
        ),
        (
            "networks",
            "networks",
            json!({ "name": "Kantor", "cidr": "10.1.0.0/24", "gateway": "10.1.0.1" }),
        ),
        (
            "ips",
            "ips",
            json!({ "address": "10.1.0.9", "network_id": "networks", "exposure": "internal" }),
        ),
        (
            "environments",
            "environments",
            json!({ "name": "Staging", "class": "nonprod" }),
        ),
        (
            "compute-nodes",
            "compute_nodes",
            json!({ "name": "nas-1", "category": "host" }),
        ),
        (
            "apps",
            "apps",
            json!({ "service_name": "stok.tokomaju.example", "tier": 2 }),
        ),
        (
            "deployments",
            "deployments",
            json!({ "app_id": "apps", "environment_id": "environments" }),
        ),
        (
            "workloads",
            "workloads",
            json!({ "deployment_id": "deployments", "role": "web", "listen_port": 8000 }),
        ),
        (
            "hops",
            "hops",
            json!({ "name": "haproxy", "category": "proxy", "tls_mode": "terminate" }),
        ),
        (
            "hop-listeners",
            "hop_listeners",
            json!({ "hop_id": "hops", "ip_id": "ips", "port": 443, "protocol": "tcp" }),
        ),
        (
            "hop-rules",
            "hop_rules",
            json!({ "listener_id": "hop-listeners", "target_workload_id": "workloads", "target_port": 8000 }),
        ),
        (
            "certificates",
            "certificates",
            json!({ "listener_id": "hop-listeners", "hostnames": "tokomaju.example" }),
        ),
        (
            "data-stores",
            "data_stores",
            json!({ "name": "mariadb", "kind": "mariadb" }),
        ),
        (
            "data-resources",
            "data_resources",
            json!({ "store_id": "data-stores", "name": "stok", "kind": "database" }),
        ),
        ("external-services", "external_services", json!({ "name": "Midtrans" })),
        (
            "policies",
            "policies",
            json!({ "name": "Backup harian", "category": "backup" }),
        ),
        (
            "subscriptions",
            "subscriptions",
            json!({ "service_kind": "vps", "plan_name": "VPS 4 GB", "currency": "idr", "billing_cycle": "monthly" }),
        ),
    ];
    let mut made: HashMap<&str, u64> = HashMap::new();
    for (path, table, mut input) in forms {
        for value in input.as_object_mut().expect("a form").values_mut() {
            if let Some(id) = value.as_str().and_then(|path| made.get(path)) {
                *value = json!(id);
            }
        }
        input["details"] = json!({ "lifecycle": "active" });
        app.post(format!("/{path}"))
            .acting_as(&user)
            .json(input)
            .await
            .assert_valid(&[])
            .assert_redirect();
        let id = db::table(table).order_by(db::col("id").desc()).value("id").await?;
        made.insert(path, id.expect("the form added a row"));
    }

    // A renewal added later makes a subscription of its own, and so does a template, a sync and a server...
    let later = create!(Domain::factory() { name: "lama.example" }).await?;
    app.put(format!("/domains/{}", later.id))
        .acting_as(&user)
        .json(json!({
            "name": "lama.example",
            "renewal": { "expires_on": "2028-01-01", "auto_renew": false },
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_valid(&[]);
    let template = StackTemplate::query()
        .filter(StackTemplate::slug.eq("laravel-shared-nginx"))
        .first_or_fail()
        .await?;
    app.post(format!("/templates/{}/applications", template.id))
        .acting_as(&user)
        .json(json!({
            "service_name": "kasir.tokomaju.example",
            "environment_id": made["environments"],
            "listener_id": made["hop-listeners"],
            "listen_port": 9000,
        }))
        .await
        .assert_valid(&[]);
    link_panel(&app, &user).await;
    connect_server(&app, &user).await;

    assert_eq!(stale_lines().await?, []);

    // ...and each of them ages from that day on.
    app.travel_to(at("2027-07-30T08:00:00Z"));
    assert_eq!(stale_lines().await?, []);
    app.travel_to(at("2027-07-31T08:00:00Z"));
    let covering = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::Covers) & Relation::to_id.eq(made["domains"]))
        .first_or_fail()
        .await?;
    let subscription = EntityType::Subscription.key(covering.from_id);
    let problem = stale(subscription)
        .await?
        .expect("the subscription is as old as its domain");
    assert_eq!(problem.values["since"], "2027-05-01");

    Ok(())
}

#[laravel::test]
async fn an_undone_deletion_keeps_when_what_it_brings_back_was_made_and_by_whom(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    app.travel_to(at("2027-05-01T08:00:00Z"));
    let _http = panel(client::fake());
    let _ssh = server_over_ssh();
    link_panel(&app, &user).await;
    connect_server(&app, &user).await;
    let registrar = create!(Provider::factory() { name: "Niagahoster" }).await?;
    app.post("/domains")
        .acting_as(&user)
        .json(json!({
            "name": "tokomaju.example",
            "renewal": { "expires_on": "2028-05-01", "auto_renew": true },
            "details": { "lifecycle": "active", "links": [
                { "rel_type": "registered_at", "targets": [{ "entity_type": "provider", "id": registrar.id }] },
            ] },
        }))
        .await
        .assert_valid(&[]);
    let before = made().await?;
    assert!(before.iter().all(|(_, made_at, ..)| made_at.is_some()));
    assert!(before.iter().any(|(_, _, account_id, _)| account_id.is_some()));
    assert!(before.iter().any(|(.., connection_id)| connection_id.is_some()));

    // The domain goes with its renewal, the panel's server with the links to it, and what the server
    // connection found with its link.
    app.travel_to(at("2027-05-02T08:00:00Z"));
    let domain = Domain::query()
        .filter(Domain::name.eq("tokomaju.example"))
        .first_or_fail()
        .await?;
    let links = Graph::load().await?.relations;
    let by_panel = links
        .iter()
        .find(|link| link.account_id.is_some() && link.to_type == EntityType::ComputeNode)
        .expect("a link that the panel made to its server");
    let by_connection = links
        .iter()
        .find(|link| link.connection_id.is_some())
        .expect("a link that the server connection made");
    for item in [EntityKey::from(&domain), by_panel.to_key(), by_connection.from_key()] {
        let deletion = delete_entity(item, true).await?;
        app.post(format!("/changes/{}/restoration", deletion.id))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }

    assert_eq!(made().await?, before);

    Ok(())
}

#[laravel::test]
async fn items_deleted_and_brought_back_together_stay_as_old_as_they_were(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    app.travel_to(at("2027-05-01T08:00:00Z"));
    for name in ["tokomaju.example", "kasirku.example"] {
        app.post("/domains")
            .acting_as(&user)
            .json(json!({
                "name": name,
                "renewal": { "expires_on": "2028-05-01", "auto_renew": true },
                "details": { "lifecycle": "active" },
            }))
            .await
            .assert_valid(&[]);
    }
    let before = made().await?;

    // Renewals have no history of their own, and a deletion of several leaves none on each of them.
    app.travel_to(at("2027-05-02T08:00:00Z"));
    let renewals: Vec<u64> = Subscription::query()
        .get()
        .await?
        .iter()
        .map(|renewal| renewal.id)
        .collect();
    app.post("/deletions")
        .json(json!({ "force": true, "entity_type": "subscription", "ids": renewals }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    let deletion = Change::query()
        .filter(Change::action.eq(ChangeAction::Delete))
        .latest(Change::id)
        .first_or_fail()
        .await?;
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert_eq!(made().await?, before);
    assert_eq!(stale_lines().await?, []);

    Ok(())
}

/// A link as the earlier version wrote it, whoever made it, and without the time it was made.
async fn old_link(rel_type: RelationType, from: EntityKey, to: EntityKey) -> laravel::Result<Relation> {
    let link = create!(Relation {
        rel_type,
        from_type: from.entity_type,
        from_id: from.id,
        to_type: to.entity_type,
        to_id: to.id,
    })
    .await?;
    db::table("relations")
        .filter(db::col("id").eq(link.id))
        .update(db::values! { created_at: Option::<Timestamp>::None })
        .await?;

    Ok(link)
}

/// A server that shows one app behind nginx when Layer8 reads it over SSH.
fn server_over_ssh() -> ProcessFake {
    const READ: &str = "hostname kasir-vps
cpus 2
memory 4096000
available 2048000
uptime 86400.00 1000.00
system Debian GNU/Linux 12
virtualization kvm
address eth0 192.0.2.50/24
disk /dev/vda1 80000000 20000000 /
---layer8-discovery---
===listeners===
LISTEN 0      511    0.0.0.0:80         0.0.0.0:*         users:((\"nginx\",pid=11,fd=6))
LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:((\"node\",pid=101,fd=18))
proc\t101\tnode\t/usr/bin/node\t/srv/pos
===nginx===
>>>source:/etc/nginx
http {
    server {
        listen 80;
        server_name pos.example.com;
        location / { proxy_pass http://127.0.0.1:3000; }
    }
}
===databases===
";

    process::fake().with("ssh *", process::result().output(READ))
}

async fn connect_server(app: &Application, user: &User) {
    app.post("/server-connections")
        .json(json!({ "host": "192.0.2.50", "port": 22, "username": "root" }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
}

/// A Coolify panel with one server, which has two apps and a database.
fn panel(http: HttpFake) -> HttpFake {
    let server = json!({ "id": 1, "uuid": "srv-web", "name": "Web", "ip": "203.0.113.30", "user": "root", "port": 22 });
    let mut details = server.clone();
    details["proxy"] = json!({ "type": "TRAEFIK", "status": "running" });
    details["settings"] = json!({ "public_ipv4": "203.0.113.30" });
    details["resources"] = json!([
        { "uuid": "app-web", "name": "web" },
        { "uuid": "app-api", "name": "api" },
        { "uuid": "db-web", "name": "web-db" },
    ]);
    let app = |uuid: &str, name: &str, fqdn: Option<&str>| {
        json!({
            "uuid": uuid, "name": name, "fqdn": fqdn, "build_pack": "nixpacks", "ports_exposes": "3000",
            "docker_compose_domains": null,
        })
    };

    http.with("coolify.example.com/api/v1/servers/srv-web*", details)
        .with("coolify.example.com/api/v1/servers", json!([server]))
        .with(
            "coolify.example.com/api/v1/applications",
            json!([
                app("app-web", "web", Some("https://web.example.com")),
                app("app-api", "api", None)
            ]),
        )
        .with("coolify.example.com/api/v1/services", json!([]))
        .with(
            "coolify.example.com/api/v1/databases",
            json!([{
                "uuid": "db-web", "name": "web-db", "database_type": "standalone-postgresql",
                "image": "postgres:17-alpine", "postgres_db": "web", "postgres_user": "web",
            }]),
        )
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

async fn link_panel(app: &Application, user: &User) {
    app.post("/linked-accounts")
        .json(json!({ "source": "coolify", "name": "Panel", "address": "https://coolify.example.com", "token": "panel-token" }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
}

async fn deployment_of(name: &str) -> laravel::Result<Deployment> {
    let app = App::query().filter(App::service_name.eq(name)).first_or_fail().await?;

    Deployment::query()
        .filter(Deployment::app_id.eq(app.id))
        .first_or_fail()
        .await
}

/// Every line about something that nobody made sure of for too long.
async fn stale_lines() -> laravel::Result<Vec<(ProblemCode, String)>> {
    let graph = Graph::load_with_ages().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| matches!(problem.code, ProblemCode::DataStale | ProblemCode::LinksStale))
        .map(|problem| (problem.code, graph.label(problem.entity)))
        .collect())
}

/// When each item and each link was made, and the account or the server connection that made a link.
async fn made() -> laravel::Result<Vec<(String, Option<Timestamp>, Option<u64>, Option<u64>)>> {
    let graph = Graph::load().await?;
    let items = graph
        .keys()
        .map(|item| (graph.label(item), graph.made_at(item), None, None));
    let links = graph.relations.iter().map(|link| {
        let name = format!(
            "{} {} {}",
            graph.label(link.from_key()),
            link.rel_type.name(),
            graph.label(link.to_key())
        );
        (name, link.created_at, link.account_id, link.connection_id)
    });

    Ok(items.chain(links).collect())
}

/// A website that a monitor watches, and a domain that an account reads, both as of now.
async fn watched() -> laravel::Result<(Subdomain, Monitor, Domain, LinkedAccount)> {
    let website = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &website,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let monitor = create!(Monitor {
        subdomain_id: website.id,
        status: MonitorStatus::Up,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let observation: Observation = serde_json::from_value(json!({
        "domains": [{ "name": "example.com", "is_registered": true, "expires_on": null, "nameservers": [], "records": null }],
    }))?;
    let account = create!(LinkedAccount::factory() {
        name: "Cloudflare",
        observation,
        synced_at: laravel::now().timestamp(),
    })
    .await?;

    Ok((website, monitor, domain, account))
}

async fn stale(entity: impl Into<EntityKey>) -> laravel::Result<Option<Problem>> {
    let entity = entity.into();
    let graph = Graph::load_with_ages().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .find(|problem| problem.code == ProblemCode::DataStale && problem.entity == entity))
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
