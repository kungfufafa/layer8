use app::actions::{delete_entity, record_edit};
use app::http::handlers::changes::{ChangeFilters, history};
use app::models::{
    BackupDestination, Change, ChangeAction, ComputeCategory, ComputeNode, Deployment, DestinationKind, Domain,
    EntityKey, Environment, Hop, HopCategory, HopListener, HopRule, Policy, Provider, StackTemplate, Subdomain, User,
};
use laravel::db::{self, AssertSqlSafe, Driver};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

#[laravel::test]
async fn the_history_lists_the_latest_changes_first(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    Change::record(&domain, ChangeAction::Create, "Pertama").await?;
    let deletion = delete_entity(&domain, false).await?;

    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Changes/Index")
        .has_count("changes.data", 2)
        .equals("restorable", json!([deletion.id]))
        .first("changes.data", |change| {
            change
                .equals("entity_type", "domain")
                .equals("action", "delete")
                .missing("snapshot")
                .etc()
        });

    Ok(())
}

#[laravel::test]
async fn restoring_a_domain_brings_back_what_was_detached_from_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    let subdomain = create!(Subdomain::factory() { domain: &domain }).await?;
    let deletion = delete_entity(&domain, true).await?;

    assert_eq!(Subdomain::find_or_fail(subdomain.id).await?.domain_id, None);

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    assert_eq!(Subdomain::find_or_fail(subdomain.id).await?.domain_id, Some(domain.id));

    Ok(())
}

#[laravel::test]
async fn a_deletion_is_not_restored_over_a_newer_item(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let deletion = delete_entity(&domain, false).await?;
    create!(Domain::factory() { name: "example.com" }).await?;

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid(&["restoration"]);

    app.assert_database_count("domains", 1).await;

    Ok(())
}

#[laravel::test]
async fn several_items_are_deleted_and_restored_together(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = async |name: &str| {
        create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await
    };
    let (first, second, kept) = (hop("nginx-1").await?, hop("nginx-2").await?, hop("nginx-3").await?);
    let listener = create!(HopListener { hop: &first }).await?;
    let rule = create!(HopRule {
        listener: &listener,
        target_hop: &second
    })
    .await?;
    let input = json!({ "entity_type": "hop", "ids": [first.id, second.id] });

    app.post("/deletions")
        .json(&input)
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("usage", "Masih dipakai: 1 listener, 1 aturan hop.")]);

    app.assert_database_count("hops", 3).await;

    app.post("/deletions")
        .json(json!({ "force": true, "entity_type": "hop", "ids": [first.id, second.id] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    app.assert_database_count("hops", 1).await;
    app.assert_model_exists(&kept).await;
    app.assert_database_empty("hop_rules").await;

    let deletion = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(deletion.summary, "2 item dihapus: nginx-1, nginx-2.");

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    app.assert_database_count("hops", 3).await;
    assert_eq!(HopRule::find_or_fail(rule.id).await?.target_hop_id, Some(second.id));

    let restoration = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(restoration.summary, "2 item dipulihkan.");

    Ok(())
}

#[laravel::test]
async fn nothing_is_deleted_while_one_of_the_items_can_not_be(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let used = create!(Environment::factory() { name: "Production" }).await?;
    let unused = create!(Environment::factory() { name: "Staging" }).await?;
    create!(Deployment::factory() { environment: &used }).await?;

    app.post("/deletions")
        .json(json!({ "entity_type": "environment", "ids": [used.id, unused.id], "force": true }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[(
            "restricted",
            "Production belum bisa dihapus karena masih dipakai: 1 deployment. Pindahkan atau hapus dulu.",
        )]);

    app.assert_model_exists(&unused).await;

    Ok(())
}

#[laravel::test]
async fn a_deleted_listener_comes_back_with_its_rules(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = create!(Hop {
        name: "nginx",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener { hop: &hop }).await?;
    let rule = create!(HopRule { listener: &listener }).await?;
    let deletion = delete_entity(&listener, true).await?;

    app.assert_model_missing(&rule).await;

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    app.assert_model_exists(&rule).await;

    Ok(())
}

#[laravel::test]
async fn an_environment_with_only_servers_can_be_deleted(app: Application) -> laravel::Result<()> {
    let environment = Environment::factory().create().await?;
    let server = create!(ComputeNode {
        name: "vm-app",
        category: ComputeCategory::Host,
        environment: &environment
    })
    .await?;

    delete_entity(&environment, true).await?;

    app.assert_model_missing(&environment).await;
    assert_eq!(ComputeNode::find_or_fail(server.id).await?.environment_id, None);

    Ok(())
}

#[laravel::test]
async fn an_edit_keeps_what_each_changed_field_was_and_became(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let url = format!("/domains/{}", domain.id);
    let registrar = |provider: &Provider| json!([{ "entity_type": "provider", "id": provider.id }]);
    let first = json!({
        "name": "example.com",
        "renewal": { "expires_on": "2027-06-30", "auto_renew": false },
        "details": { "lifecycle": "active", "links": [{ "rel_type": "registered_at", "targets": registrar(&old) }] },
    });
    let second = json!({
        "name": "example.net",
        "renewal": { "expires_on": "2028-06-30", "auto_renew": true },
        "details": {
            "lifecycle": "deprecated",
            "not_applicable": ["owner"],
            "links": [
                { "rel_type": "registered_at", "targets": registrar(&new) },
                { "rel_type": "dns_hosted_at", "targets": [
                    { "entity_type": "provider", "id": new.id, "dns_url": "https://dns.example.com/zone" },
                ] },
            ],
        },
    });

    app.put(&url).acting_as(&user).json(&first).await.assert_valid(&[]);
    app.put(&url).acting_as(&user).json(&second).await.assert_valid(&[]);

    let edit = latest().await?;
    assert_eq!(edit.summary, "example.com diganti menjadi example.net.");
    assert_eq!(
        json!(edit.fields()),
        json!([
            { "field": "lifecycle", "before": "active", "after": "deprecated" },
            { "field": "links.dns_hosted_at", "before": null, "after": [
                { "entity_type": "provider", "id": new.id, "label": "Cloudflare", "dns_url": "https://dns.example.com/zone" },
            ] },
            { "field": "links.registered_at",
              "before": [{ "entity_type": "provider", "id": old.id, "label": "Niagahoster" }],
              "after": [{ "entity_type": "provider", "id": new.id, "label": "Cloudflare" }] },
            { "field": "name", "before": "example.com", "after": "example.net" },
            { "field": "not_applicable", "before": null, "after": ["owner"] },
            { "field": "renewal.auto_renew", "before": false, "after": true },
            { "field": "renewal.expires_on", "before": "2027-06-30", "after": "2028-06-30" },
        ])
    );

    let unchanged = app.put(&url).acting_as(&user).json(&second).await;
    unchanged.assert_valid(&[]);

    assert_eq!(latest().await?.id, edit.id);
    app.get("/changes")
        .acting_as(&user)
        .with_cookies_from(&unchanged)
        .await
        .assert_inertia()
        .flash("toast.message", "Tidak ada yang berubah.");

    Ok(())
}

#[laravel::test]
async fn a_policy_edit_keeps_what_it_protects(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [web, db] = [server("vm-web").await?, server("vm-db").await?];
    let policy = create!(Policy {
        name: "SSH",
        category: "firewall"
    })
    .await?;
    let protect = |server: &ComputeNode| {
        json!({
            "name": "SSH",
            "category": "firewall",
            "targets": [{ "entity_type": "compute_node", "id": server.id }],
            "details": { "lifecycle": "active" },
        })
    };
    let url = format!("/policies/{}", policy.id);

    app.put(&url)
        .acting_as(&user)
        .json(protect(&web))
        .await
        .assert_valid(&[]);
    app.put(&url)
        .acting_as(&user)
        .json(protect(&db))
        .await
        .assert_valid(&[]);

    assert_eq!(
        json!(latest().await?.fields()),
        json!([{
            "field": "protects",
            "before": [{ "entity_type": "compute_node", "id": web.id, "label": "vm-web" }],
            "after": [{ "entity_type": "compute_node", "id": db.id, "label": "vm-db" }],
        }])
    );

    Ok(())
}

#[laravel::test]
async fn a_template_keeps_what_it_set_on_its_app(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let environment = create!(Environment::factory() { name: "Production" }).await?;
    let template = StackTemplate::query()
        .filter(StackTemplate::slug.eq("laravel-shared-nginx"))
        .first_or_fail()
        .await?;

    app.post(format!("/templates/{}/applications", template.id))
        .acting_as(&user)
        .json(json!({ "service_name": "app.example.com", "environment_id": environment.id }))
        .await
        .assert_valid(&[]);

    let change = latest().await?;
    let set: Vec<_> = change
        .fields()
        .iter()
        .map(|field| (field.field.as_str(), &field.before, &field.after))
        .collect();

    assert_eq!(change.action, ChangeAction::ApplyTemplate);
    assert!(
        set.contains(&("service_name", &Value::Null, &json!("app.example.com"))),
        "{set:?}"
    );
    assert!(
        set.contains(&("framework_kind", &Value::Null, &json!("laravel"))),
        "{set:?}"
    );

    restore(&app, &user, &change)
        .await
        .assert_invalid_messages(&[("restoration", "Ini sudah tidak bisa dikembalikan.")]);

    Ok(())
}

#[laravel::test]
async fn rolling_back_an_edit_puts_back_only_what_it_changed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);
    let save = async |form: Value| {
        app.put(&url).acting_as(&user).json(form).await.assert_valid(&[]);
    };

    save(server_form("vm-1", &old, "192.0.2.10", "Jakarta")).await;
    save(server_form("vm-2", &new, "192.0.2.11", "Jakarta")).await;
    let edit = latest().await?;

    assert_eq!(
        json!(edit.fields()),
        json!([
            { "field": "attributes.recorded_public_ip", "before": "192.0.2.10", "after": "192.0.2.11" },
            { "field": "name", "before": "vm-1", "after": "vm-2" },
            { "field": "provider_id",
              "before": { "entity_type": "provider", "id": old.id, "label": "Niagahoster" },
              "after": { "entity_type": "provider", "id": new.id, "label": "Cloudflare" } },
        ])
    );

    save(server_form("vm-2", &new, "192.0.2.11", "Bandung")).await;
    restore(&app, &user, &edit).await.assert_valid(&[]);

    let rolled_back = ComputeNode::find_or_fail(node.id).await?;
    assert_eq!(rolled_back.name, "vm-1");
    assert_eq!(rolled_back.provider_id, Some(old.id));
    assert_eq!(rolled_back.attributes["recorded_public_ip"], "192.0.2.10");
    assert_eq!(rolled_back.location.as_deref(), Some("Bandung"));

    let revert = latest().await?;
    assert_eq!(revert.action, ChangeAction::Revert);
    assert_eq!(revert.summary, "Perubahan pada vm-1 dibatalkan.");
    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_inertia()
        .satisfies("restorable", |ids: Vec<u64>| {
            ids.contains(&revert.id) && !ids.contains(&edit.id)
        });

    restore(&app, &user, &revert).await.assert_valid(&[]);
    assert_eq!(ComputeNode::find_or_fail(node.id).await?.name, "vm-2");

    restore(&app, &user, &edit)
        .await
        .assert_invalid_messages(&[("restoration", "Ini sudah tidak bisa dikembalikan.")]);

    Ok(())
}

#[laravel::test]
async fn an_edit_is_not_rolled_back_over_a_newer_one(app: Application) -> laravel::Result<()> {
    let budi = create!(User::factory() { name: "Budi" }).await?;
    let sari = create!(User::factory() { name: "Sari" }).await?;
    let provider = Provider::factory().create().await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);

    for (user, name) in [(&budi, "vm-1"), (&budi, "vm-2")] {
        let form = server_form(name, &provider, "192.0.2.10", "Jakarta");
        app.put(&url).acting_as(user).json(form).await.assert_valid(&[]);
    }
    let edit = latest().await?;
    let form = server_form("vm-3", &provider, "192.0.2.10", "Jakarta");
    app.put(&url).acting_as(&sari).json(form).await.assert_valid(&[]);

    restore(&app, &budi, &edit)
        .await
        .assert_invalid_messages(&[("name", "Sudah diubah lagi oleh Sari.")]);

    assert_eq!(ComputeNode::find_or_fail(node.id).await?.name, "vm-3");
    assert_eq!(Change::find_or_fail(edit.id).await?.restored_at, None);

    Ok(())
}

#[laravel::test]
async fn an_edit_is_not_rolled_back_to_what_is_gone(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);

    for provider in [&old, &new] {
        let form = server_form("vm-1", provider, "192.0.2.10", "Jakarta");
        app.put(&url).acting_as(&user).json(form).await.assert_valid(&[]);
    }
    let edit = latest().await?;
    delete_entity(&old, true).await?;

    restore(&app, &user, &edit)
        .await
        .assert_invalid_messages(&[("provider_id", "Niagahoster sudah tidak ada.")]);

    assert_eq!(ComputeNode::find_or_fail(node.id).await?.provider_id, Some(new.id));

    Ok(())
}

#[laravel::test]
async fn what_looks_like_a_secret_is_not_kept_or_put_back(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let node = server("vm-1").await?;
    let edit = record_edit(
        EntityKey::from(&node),
        ChangeAction::Update,
        async {
            let mut node = ComputeNode::find_or_fail(node.id).await?;
            update!(node {
                name: "vm-2",
                notes: "password: hunter2",
                attributes: json!({ "api_key": "k-123" }),
            })
            .await
        },
        |_, name| format!("{name} disinkronkan."),
    )
    .await?
    .expect("the edit changed something");

    assert_eq!(
        json!(edit.fields()),
        json!([
            { "field": "attributes.api_key", "hidden": true, "before": null, "after": null },
            { "field": "name", "before": "vm-1", "after": "vm-2" },
            { "field": "notes", "hidden": true, "before": null, "after": null },
        ])
    );

    restore(&app, &user, &edit).await.assert_valid(&[]);

    let node = ComputeNode::find_or_fail(node.id).await?;
    assert_eq!(node.name, "vm-1");
    assert_eq!(node.notes, "password: hunter2");
    assert_eq!(node.attributes, json!({ "api_key": "k-123" }));

    Ok(())
}

#[laravel::test]
async fn the_history_is_paged(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;

    for number in 1..=55 {
        Change::record(&domain, ChangeAction::Update, number.to_string()).await?;
    }

    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("changes.data", 50)
        .equals("changes.total", 55)
        .equals("changes.last_page", 2)
        .equals("changes.data.0.summary", "55");

    app.get("/changes?page=2")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("changes.data", 5)
        .equals("changes.data.4.summary", "1");

    Ok(())
}

#[laravel::test]
async fn the_history_is_filtered(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    let node = server("vm-1").await?;
    let storage = create!(BackupDestination {
        name: "Arsip",
        kind: DestinationKind::S3,
        config: "",
    })
    .await?;
    let at = |time: &str| time.parse::<Timestamp>().expect("the time is valid");

    create!(Change {
        entity_type: EntityKey::from(&domain).entity_type,
        entity_id: domain.id,
        action: ChangeAction::Create,
        summary: "1",
        changed_by: "Sari",
        changed_at: at("2026-12-01T10:00:00Z"),
    })
    .await?;
    create!(Change {
        entity_type: EntityKey::from(&domain).entity_type,
        entity_id: domain.id,
        action: ChangeAction::Update,
        summary: "2",
        changed_by: "Budi",
        changed_at: at("2026-12-02T20:00:00Z"),
    })
    .await?;
    create!(Change {
        entity_type: EntityKey::from(&node).entity_type,
        entity_id: node.id,
        action: ChangeAction::Update,
        summary: "3",
        changed_at: at("2026-12-03T10:00:00Z"),
    })
    .await?;
    let mut grant = Change::record_about(&storage, ChangeAction::Grant, "4").await?;
    update!(grant {
        changed_at: at("2026-12-04T10:00:00Z")
    })
    .await?;

    let filters = [
        ("", vec!["4", "3", "2", "1"]),
        ("kind=domain", vec!["2", "1"]),
        ("kind=compute_node", vec!["3"]),
        ("kind=storage", vec!["4"]),
        (&format!("item=domain:{}", domain.id), vec!["2", "1"]),
        (&format!("item=storage:{}", storage.id), vec!["4"]),
        ("action=update", vec!["3", "2"]),
        ("action=bogus", vec!["4", "3", "2", "1"]),
        ("by=Sari", vec!["1"]),
        ("system=true", vec!["4", "3"]),
        ("from=2026-12-03&to=2026-12-03&tz=UTC", vec!["3"]),
        ("from=2026-12-03&to=2026-12-03&tz=Asia/Jakarta", vec!["3", "2"]),
        ("from=2026-12-03", vec!["4", "3"]),
        ("to=2026-12-01", vec!["1"]),
        ("kind=domain&by=Budi", vec!["2"]),
    ];

    for (query, expected) in filters {
        let response = app.get(format!("/changes?{query}")).acting_as(&user).await;
        let page = response.assert_inertia();
        let summaries: Vec<&str> = page
            .prop("changes.data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|change| change["summary"].as_str())
            .collect();

        assert_eq!(summaries, expected, "{query}");
    }

    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("people", json!(["Budi", "Sari"]));

    Ok(())
}

#[laravel::test]
async fn a_change_to_something_outside_the_inventory_stays_readable(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let storage = create!(BackupDestination {
        name: "Arsip",
        kind: DestinationKind::S3,
        config: "",
    })
    .await?;
    let grant = Change::record_about(&storage, ChangeAction::Grant, "Sari diberi akses ke Arsip.").await?;
    let item = format!("/changes?item=storage:{}", storage.id);
    storage.delete().await?;

    app.get(item)
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("restorable", json!([]))
        .first("changes.data", |change| {
            change
                .equals("entity_type", json!(null))
                .equals("subject_type", "storage")
                .equals("subject_name", "Arsip")
                .equals("action", "grant")
                .etc()
        });

    restore(&app, &user, &grant)
        .await
        .assert_invalid_messages(&[("restoration", "Ini sudah tidak bisa dikembalikan.")]);

    Ok(())
}

#[laravel::test]
async fn the_history_is_searched_through_an_index(_app: Application) -> laravel::Result<()> {
    let connection = db::default_connection()?;
    if connection.driver() != Driver::Sqlite {
        return Ok(());
    }

    let filters = [
        json!({ "kind": "domain" }),
        json!({ "kind": "storage" }),
        json!({ "item": "domain:1" }),
        json!({ "action": "update" }),
        json!({ "by": "Sari" }),
        json!({ "system": true }),
        json!({ "from": "2026-12-01", "to": "2026-12-31", "tz": "Asia/Jakarta" }),
    ];

    for filters in filters {
        let query: ChangeFilters = serde_json::from_value(filters.clone())?;
        let sql = history(&query)?.limit(50).to_sql()?;
        let explain = sql.bindings().iter().fold(
            connection.query(AssertSqlSafe(format!("EXPLAIN QUERY PLAN {}", sql.text()))),
            |explain, binding| explain.bind(binding.clone()),
        );
        let plan: Vec<String> = explain
            .select()
            .await?
            .iter()
            .map(|step| step.try_get("detail"))
            .collect::<laravel::Result<_>>()?;

        assert!(
            plan.iter().any(|step| step.contains("USING INDEX")),
            "{filters}: {plan:?}"
        );
    }

    Ok(())
}

async fn latest() -> laravel::Result<Change> {
    Change::query().latest(Change::id).first_or_fail().await
}

async fn restore(app: &Application, user: &User, change: &Change) -> TestResponse {
    app.post(format!("/changes/{}/restoration", change.id))
        .acting_as(user)
        .await
}

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

fn server_form(name: &str, provider: &Provider, ip: &str, location: &str) -> Value {
    json!({
        "name": name,
        "category": "host",
        "provider_id": provider.id,
        "recorded_public_ip": ip,
        "location": location,
        "details": { "lifecycle": "active" },
    })
}
