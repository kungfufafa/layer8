use app::actions::{delete_entity, record_edit, relate};
use app::http::handlers::changes::{ChangeFilters, history};
use std::collections::{HashMap, HashSet};

use app::graph::{Excerpt, Graph, RENEWAL_FIELDS, diff};
use app::models::{
    BackupDestination, Change, ChangeAction, Client, ComputeCategory, ComputeNode, Deployment, DestinationKind, Domain,
    EntityKey, EntityType, Environment, FieldChange, Hop, HopCategory, HopListener, HopRule, Ip, Network, Policy,
    Project, Provider, Relation, RelationType, Role, StackTemplate, Subdomain, Subscription, User,
};
use app::seeders;
use app::support::secrets;
use laravel::db::{self, AssertSqlSafe, Driver};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use regex::Regex;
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
async fn a_deletion_recorded_by_the_earlier_version_is_still_restored(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let registrar = create!(Provider::factory() { name: "Niagahoster" }).await?;
    app.post("/domains")
        .acting_as(&user)
        .json(json!({
            "name": "lama.example",
            "renewal": { "expires_on": "2028-05-01", "auto_renew": true },
            "details": { "lifecycle": "active", "links": [
                { "rel_type": "registered_at", "targets": [{ "entity_type": "provider", "id": registrar.id }] },
            ] },
        }))
        .await
        .assert_valid(&[]);
    let domain = Domain::query().first_or_fail().await?;
    let mut deletion = delete_entity(&domain, true).await?;

    // The earlier version wrote down neither when an item or a link was made nor who made a link.
    let mut snapshot = deletion.snapshot.take().expect("what was deleted");
    for item in snapshot["entities"].as_array_mut().expect("the items") {
        item[1].as_object_mut().expect("an item").remove("created_at");
    }
    for link in snapshot["relations"].as_array_mut().expect("the links") {
        let link = link.as_object_mut().expect("a link");
        for kept in ["created_at", "account_id", "connection_id"] {
            link.remove(kept);
        }
    }
    update!(deletion { snapshot: snapshot }).await?;

    restore(&app, &user, &deletion)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert_eq!(Domain::find_or_fail(domain.id).await?.created_at, None);
    assert_eq!(Subscription::query().count().await?, 1);
    let link = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::RegisteredAt))
        .first_or_fail()
        .await?;
    assert_eq!((link.to_id, link.created_at), (registrar.id, None));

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
            { "field": "renewal.provider_id",
              "before": { "entity_type": "provider", "id": old.id, "label": "Niagahoster" },
              "after": { "entity_type": "provider", "id": new.id, "label": "Cloudflare" } },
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
async fn what_may_hold_a_secret_is_kept_encrypted_and_put_back(app: Application) -> laravel::Result<()> {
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
                attributes: json!({ "api_key": "k-123", "address": "192.0.2.10" }),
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
            { "field": "attributes.address", "before": null, "after": "192.0.2.10" },
            { "field": "attributes.api_key", "hidden": true, "before": null, "after": null },
            { "field": "name", "before": "vm-1", "after": "vm-2" },
            { "field": "notes", "hidden": true, "before": null, "after": null },
        ])
    );
    let stored = |column: &'static str| {
        db::table("change_history")
            .filter(db::col("id").eq(edit.id))
            .value::<String>(column)
    };
    let (diff, secrets) = (stored("diff").await?.unwrap_or_default(), stored("secret_diff").await?);
    assert!(!diff.contains("hunter2") && !diff.contains("k-123"), "{diff}");
    let secrets = secrets.expect("the hidden values are kept");
    assert!(!secrets.contains("hunter2") && !secrets.contains("k-123"));

    restore(&app, &user, &edit).await.assert_valid(&[]);

    let node = ComputeNode::find_or_fail(node.id).await?;
    assert_eq!(node.name, "vm-1");
    assert_eq!(node.notes, "");
    assert_eq!(node.attributes, json!({}));

    Ok(())
}

#[laravel::test]
async fn editors_read_free_text_unless_it_looks_like_a_secret(app: Application) -> laravel::Result<()> {
    let editor = create!(User::factory() { role: Role::Editor }).await?;
    let viewer = create!(User::factory() { role: Role::Viewer }).await?;
    let node = server("vm-1").await?;
    let note = edit_notes(&node, "Server utama tim marketing").await?;
    let secret = edit_notes(&node, "user: admin pass: hunter2").await?;
    let notes_of = |change: &Change, rows: &[Value]| {
        let row = rows
            .iter()
            .find(|row| row["id"] == change.id)
            .expect("the change is listed");
        row["diff"][0].clone()
    };

    let page = app.get("/changes").acting_as(&editor).await;
    page.assert_inertia()
        .satisfies("changes.data", |rows: Vec<Value>| {
            notes_of(&note, &rows) == json!({ "field": "notes", "before": "", "after": "Server utama tim marketing" })
                && notes_of(&secret, &rows)
                    == json!({ "field": "notes", "hidden": true, "before": null, "after": null })
        })
        .satisfies("restorable", |ids: Vec<u64>| ids.contains(&secret.id));
    page.assert_dont_see("hunter2");

    let page = app.get("/changes").acting_as(&viewer).await;
    page.assert_inertia().satisfies("changes.data", |rows: Vec<Value>| {
        notes_of(&note, &rows) == json!({ "field": "notes", "hidden": true, "before": null, "after": null })
    });
    page.assert_dont_see("Server utama tim marketing");

    Ok(())
}

#[laravel::test]
async fn hidden_values_that_the_key_cannot_open_leave_the_history_readable(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let node = server("vm-1").await?;
    let edit = edit_notes(&node, "Server utama tim marketing").await?;
    db::table("change_history")
        .filter(db::col("id").eq(edit.id))
        .update(db::values! { secret_diff: "sealed with a key that is gone" })
        .await?;

    app.get("/changes").acting_as(&user).await.assert_ok();
    restore(&app, &user, &edit).await.assert_invalid_messages(&[(
        "restoration",
        "Isian yang disembunyikan tidak bisa dibuka dengan kunci aplikasi ini, jadi perubahan ini tidak bisa dikembalikan.",
    )]);

    Ok(())
}

#[test]
fn what_looks_like_a_credential_is_not_shown() {
    let api_key = concat!("glpat", "-", "x7Kq2Lm9Pz4Rt8Wv1Nb3");
    let slack = concat!("xox", "b-", "301234567890-401234567890-", "Zq8Lm2Kx7Pv4Rt9Wn3Bc6Hd1");
    let github = concat!("github", "_pat_", "11ABCDEFG0123456789_aBcDeFgHiJkLmNoPqRsTuV");
    let anthropic = concat!("sk-", "ant-", "api03-", "Zq8Lm2Kx7Pv4Rt9Wn3Bc6Hd1Jf5Gs0Ty");

    for text in [
        "postgres://admin:hunter2@db.internal:5432/app",
        "https://user:hunter2@panel.example.com/login",
        "root:hunter2@192.0.2.10",
        "mysql -u root -phunter2 -h db",
        "mysql -u root -p hunter2 -h db",
        "mysqldump --password=hunter2 app",
        "sshpass -p 'hunter2' ssh root@192.0.2.10",
        "docker login -u admin -p hunter2 registry.example.com",
        "redis-cli -a hunter2 ping",
        "curl -u admin:hunter2 https://panel.example.com/api",
        "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.abc.def",
        "curl -H \"Authorization: Basic dXNlcjpodW50ZXIy\"",
        "AKIAIOSFODNN7EXAMPLE / wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "pwd=hunter2",
        "PGPASSWORD=hunter2 psql",
        "DB_PASS hunter2",
        "APP_KEY=base64:Zm9yLXRlc3RzLW9ubHktbm90LWEta2V5LWF0LWFsbA==",
        "pass: hunter2",
        "user admin, pw hunter2",
        "login root / hunter2",
        "kata sandi server: hunter2x9",
        "kata sandi server hunter2x9",
        "passphrase: kuda merah lari kencang",
        "secret_access_key wJalrXUtnFEMI",
        "kunci enkripsi backup: Zx81-Kq72-Lm03",
        "wifi kantor: Kantor8Jaya2026",
        "PIN router 482915",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "https://hooks.example.com/services/T000/B000/XXXXXXXXXXXXXXXXXXXXXXXX",
        "https://api.telegram.org/bot123456789:Zq8Lm2Kx7Pv4Rt9Wn3Bc6Hd1Jf5Gs0Ty/sendMessage",
        "https://api.example.com/v1/zones?token=abc123",
        "ghp_aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3z",
        api_key,
        slack,
        github,
        anthropic,
    ] {
        assert!(secrets::may_hold(&json!(text)), "{text}");
    }

    for value in [
        json!({ "password": "hunter2", "user": "root" }),
        json!({ "deep": [{ "auth": { "client_secret": "abc" } }] }),
        json!(["DB_PASSWORD", "hunter2"]),
    ] {
        assert!(secrets::may_hold(&value), "{value}");
    }

    for name in [
        "attributes.db_password",
        "attributes.auth_token",
        "attributes.credentials",
        "attributes.ssh_pass",
        "attributes.snmp_community",
        "attributes.kata_kunci",
        "attributes.privateKey",
    ] {
        assert!(secrets::is_secret_name(name), "{name}");
    }

    for text in [
        "vm-1",
        "192.0.2.10",
        "https://example.com/docs/getting-started",
        "Perpanjang di https://panel.example.co.id/domains/renewal_confirmation_page",
        "https://www.example.com/products/registrar/domain_management_overview",
        "Server utama tim marketing, kontak Andi 0813-2222-1111",
        "Password-nya ada di Bitwarden",
        "Password tersimpan di 1Password, vault Ops",
        "Token API disimpan di Vault",
        "SSH key: tersimpan di vault tim",
        "auth: lewat SSO Google",
        "ssh -p 22 deploy@192.0.2.10",
        "docker run -p8080:80 nginx",
        "Pakai flag -prod saat deploy",
        "mailto:ops@example.com",
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB3wXq9sV2vRk3fJm7LpT0aN8cY5uE6dH4gK1oQ2zW9x deploy@ci",
        "/etc/nginx/sites-enabled/ShopFront-production-2026",
        "ShopFront-Production-Kubernetes-Cluster-02",
        "arn:aws:ec2:ap-southeast-1:123456789012:instance/i-0AbCd5678EfGh1234",
        "registry.example.com/team/app@sha256:2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae",
        "PT Sandi Teknologi Indonesia",
        "prod,token-service",
        "3f2b9c1e-8d4a-4b7e-9f1a-2c3d4e5f6a7b",
        "023e105f4ecef8ad9ca31a8372d0c353",
    ] {
        assert!(!secrets::may_hold(&json!(text)), "{text}");
    }
    assert!(!secrets::may_hold(&json!({ "region": "ap-southeast-1", "size": 2 })));

    for name in [
        "attributes.token_ttl",
        "attributes.public_key",
        "renewal.renewal_url",
        "manage_url",
        "provider_ref",
    ] {
        assert!(!secrets::is_secret_name(name), "{name}");
    }
}

#[test]
fn free_text_is_always_kept_encrypted_and_what_anyone_can_look_up_never_is() {
    let is_hidden = |field: &str, after: &str| FieldChange::new(field.to_owned(), Value::Null, json!(after)).hidden;

    assert!(is_hidden("notes", "Server utama tim marketing"));
    assert!(is_hidden("attributes.image", "ghcr.io/example/shop:2026.12"));
    assert!(is_hidden("provider_ref", "postgres://admin:hunter2@db.internal/app"));
    assert!(!is_hidden("name", "vm-2"));
    assert!(!is_hidden(
        "renewal.renewal_url",
        "https://www.example.com/products/registrar/domain_management_overview"
    ));

    for (field, value) in [
        (
            "target",
            "v=DKIM1; k=rsa; p=MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC7vbqajDw4o6gJy8UXmk0dlXyEo9Mh",
        ),
        (
            "target",
            "google-site-verification=rXOxyZounnZasA8Z7oaD3c14JdjS9aKSWvsR1EbUSIQ",
        ),
        ("hostname", "shop.example.com"),
        ("address", "203.0.113.10"),
        ("attributes.address", "203.0.113.10"),
        ("nameservers", "amy.ns.cloudflare.com, bob.ns.cloudflare.com"),
    ] {
        assert!(!is_hidden(field, value), "{field}: {value}");
    }
}

#[test]
fn a_place_is_shown_only_when_it_is_nothing_but_a_place() {
    let is_hidden = |field: &str, after: &str| FieldChange::new(field.to_owned(), Value::Null, json!(after)).hidden;

    for (field, value) in [
        (
            "attributes.db_address",
            "postgres://app:Hunter2x9@db.example.com:5432/app",
        ),
        ("match_host", "admin:Hunter2x9@shop.example.com"),
        ("match_host", "login admin / Hunter2x9"),
        ("attributes.public_ip", "203.0.113.10 root / Hunter2x9"),
        ("hostname", concat!("aB3dE5fG7hJ9", "kL1mN3pQ5rS7tU9")),
        ("attributes.region", "ap-southeast-1"),
    ] {
        assert!(is_hidden(field, value), "{field}: {value}");
    }

    for (field, value) in [
        ("match_host", "*.example.org"),
        ("attributes.listen_address", "0.0.0.0:8080"),
        ("attributes.address", "2001:db8::10"),
        ("address", "10.1.0.0/24"),
        (
            "hostname",
            "k8s-default-shop-1a2b3c4d5e.elb.ap-southeast-1.amazonaws.com",
        ),
    ] {
        assert!(!is_hidden(field, value), "{field}: {value}");
    }
}

#[laravel::test]
async fn odd_filters_do_not_break_the_history(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    Change::record(&domain, ChangeAction::Update, "Diubah").await?;

    for query in [
        "to=9999-12-31",
        "from=9999-12-31&to=9999-12-31&tz=Asia/Jakarta",
        "from=-009999-01-01&tz=Asia/Jakarta",
        "from=0001-01-01&tz=Pacific/Kiritimati",
        "to=-009999-01-01&tz=Pacific/Kiritimati",
        "from=2026-13-45",
        "from=bogus",
        "tz=Mars/Phobos&from=2026-12-01",
        "from=2026-12-31&to=2026-12-01",
        "page=0",
        "page=-1",
        "page=abc",
        "page=99999999999999999999999",
        "item=domain:99999999999999999999999",
        "item=domain:9223372036854775808",
        "item=relation:18446744073709551615",
        "item=storage:9223372036854775808",
        "item=domain:-1",
        "item=:",
        "kind=bogus",
        "by=%00",
        "system=maybe",
    ] {
        let response = app.get(format!("/changes?{query}")).acting_as(&user).await;

        assert!(!response.status().is_server_error(), "{query}: {}", response.status());
    }

    // An item that no row can be has no history, rather than all of it...
    for item in [
        "domain:9223372036854775808",
        "domain:99999999999999999999999",
        "domain:-1",
    ] {
        app.get(format!("/changes?item={item}"))
            .acting_as(&user)
            .await
            .assert_inertia()
            .has_count("changes.data", 0);
    }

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

/// More items than any of the databases binds in one statement: 32,766 on SQLite, 65,535 on the others.
#[laravel::test]
async fn someone_who_sees_more_items_than_a_query_binds_reads_and_undoes_their_history(
    app: Application,
) -> laravel::Result<()> {
    struct Row {
        slug: String,
        hostname: String,
        domain_id: u64,
    }
    let client = create!(Client { name: "Klien Besar" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Proyek Besar"
    })
    .await?;
    let domain = create!(Domain { name: "besar.example" }).await?;
    relate(&domain, RelationType::BelongsToProject, &project).await?;
    for chunk in 0..14 {
        let rows: Vec<Row> = (0..5000)
            .map(|number| Row {
                slug: format!("besar-{chunk}-{number}"),
                hostname: format!("h{chunk}-{number}.besar.example"),
                domain_id: domain.id,
            })
            .collect();
        db::query!("INSERT INTO subdomains (slug, hostname, domain_id) VALUES {...rows(slug, hostname, domain_id)}")
            .insert()
            .await?;
    }
    let subdomain = Subdomain::query().latest(Subdomain::id).first_or_fail().await?;
    let id = subdomain.id;
    let edit = record_edit(
        EntityKey::from(&subdomain),
        ChangeAction::Update,
        async move {
            let mut subdomain = Subdomain::find_or_fail(id).await?;
            update!(subdomain { notes: "dipindah" }).await
        },
        |_, name| format!("{name} diubah."),
    )
    .await?
    .expect("the notes changed");
    let mut editor = User::factory().create().await?;
    update!(editor {
        role: Role::Editor,
        sees_all_clients: false
    })
    .await?;
    db::table("client_user")
        .insert(db::values! { user_id: editor.id, client_id: client.id })
        .await?;

    app.get("/changes")
        .acting_as(&editor)
        .await
        .assert_inertia()
        .equals("changes.data.0.id", edit.id);
    restore(&app, &editor, &edit).await.assert_redirect();
    assert_eq!(Subdomain::find_or_fail(id).await?.notes, "");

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
        let sql = history(&query, None)?.limit(50).to_sql()?;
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

#[test]
fn every_field_that_an_edit_records_has_the_words_of_its_form() {
    let words = form_words();
    let mut missing = Vec::new();

    for entity_type in EntityType::all() {
        let columns = entity_type
            .columns()
            .into_iter()
            .filter(|column| !matches!(*column, "id" | "attributes"))
            .map(str::to_owned);
        let links = RelationType::VARIANTS
            .iter()
            .filter(|rel_type| EntityType::all().any(|to| rel_type.allows(entity_type, to)))
            .map(|rel_type| format!("links.{}", rel_type.name()));
        let extra: Vec<String> = match entity_type {
            EntityType::Domain => RENEWAL_FIELDS.iter().map(|name| format!("renewal.{name}")).collect(),
            EntityType::Policy => vec!["protects".to_owned()],
            EntityType::ComputeNode => vec!["attributes.recorded_public_ip".to_owned()],
            _ => Vec::new(),
        };
        let shown = &words[entity_type.name()];

        for field in columns.chain(links).chain(extra).chain(["not_applicable".to_owned()]) {
            let qualified = format!("{}.{field}", entity_type.name());
            if !shown.contains(&field) && !NO_WORDS.contains(&field.as_str()) && !NO_WORDS.contains(&qualified.as_str())
            {
                missing.push(qualified);
            }
        }
    }

    assert!(missing.is_empty(), "fields without words: {missing:?}");
}

/// What no form shows, so that the history leaves it out: names for addresses, what a form or a sync
/// sets by itself, and what follows from a field that is shown, such as the domain of a hostname.
const NO_WORDS: [&str; 11] = [
    "slug",
    "renewal.provider_id",
    "subdomain.domain_id",
    "ip.network_scope",
    "ip.client_scope",
    "deployment.deployment_environment_name",
    "workload.runtime_category",
    "data_store.category",
    "policy.kind",
    "provider.category",
    "provider.kind",
];

/// The fields that the forms in `entities.ts` and the history page have words for, by kind of entity.
fn form_words() -> HashMap<String, HashSet<String>> {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let entities = read("resources/js/lib/entities.ts");
    let page = read("resources/js/pages/Changes/Index.tsx");
    let entities = &entities[entities.find("export const entities").expect("the forms")..];
    let entities = &entities[..entities.find("\n};").expect("the end of the forms")];
    let details = &page[page.find("const details").expect("the details")..];
    let details = &details[..details.find("};").expect("the end of the details")];

    let block = Regex::new(r"(?m)^    (\w+): \{$").unwrap();
    let field = Regex::new(r"\b(?:name|from): '([\w.]+)'").unwrap();
    let link = Regex::new(r"\brel: '(\w+)'").unwrap();
    let detail = Regex::new(r"(?m)^    '?([\w.]+)'?: '").unwrap();
    let common: Vec<String> = detail.captures_iter(details).map(|found| found[1].to_owned()).collect();

    let starts: Vec<(usize, String)> = block
        .captures_iter(entities)
        .map(|found| (found.get(0).unwrap().start(), found[1].to_owned()))
        .collect();

    starts
        .iter()
        .enumerate()
        .map(|(index, (start, name))| {
            let end = starts.get(index + 1).map_or(entities.len(), |(next, _)| *next);
            let form = &entities[*start..end];
            let mut words: HashSet<String> = common.iter().cloned().collect();
            words.extend(field.captures_iter(form).map(|found| found[1].to_owned()));
            words.extend(link.captures_iter(form).map(|found| format!("links.{}", &found[1])));
            if form.contains("name(") {
                words.insert("name".to_owned());
            }
            if form.contains("project,") || form.contains("project]") || form.contains("optionalProject") {
                words.insert("links.belongs_to_project".to_owned());
            }
            if form.contains("type: 'targets'") {
                words.insert("protects".to_owned());
            }
            (name.clone(), words)
        })
        .collect()
}

async fn latest() -> laravel::Result<Change> {
    Change::query().latest(Change::id).first_or_fail().await
}

async fn restore(app: &Application, user: &User, change: &Change) -> TestResponse {
    app.post(format!("/changes/{}/restoration", change.id))
        .acting_as(user)
        .await
}

async fn edit_notes(node: &ComputeNode, notes: &'static str) -> laravel::Result<Change> {
    let id = node.id;
    let edit = record_edit(
        EntityKey::from(node),
        ChangeAction::Update,
        async move {
            let mut node = ComputeNode::find_or_fail(id).await?;
            update!(node { notes }).await
        },
        |_, name| format!("{name} diubah."),
    )
    .await?;

    Ok(edit.expect("the notes changed"))
}

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

/// A save reads only what the history keeps of its items, which has to say the same as the whole inventory.
#[laravel::test]
async fn an_excerpt_tells_about_every_item_what_the_whole_inventory_does(app: Application) -> laravel::Result<()> {
    let empty = Graph::load().await?;
    app.seed(seeders::inventory).await;

    // What the name of an address or a port also depends on is around it...
    let balancer = create!(Hop {
        name: "balancer",
        category: HopCategory::Proxy,
        kind: "load_balancer"
    })
    .await?;
    for name in ["A", "B"] {
        let client = create!(Client { name }).await?;
        let project = create!(Project::factory() { client: &client }).await?;
        let network = create!(Network {
            name: format!("LAN {name}"),
            cidr: "10.0.0.0/24"
        })
        .await?;
        relate(&network, RelationType::BelongsToProject, &project).await?;
        create!(Ip {
            address: "10.0.0.5",
            network: &network
        })
        .await?;
        let ip = create!(Ip { address: "10.0.0.9" }).await?;
        relate(&ip, RelationType::BelongsToProject, &project).await?;
        create!(HopListener {
            hop: &balancer,
            ip: &create!(Ip {
                address: format!("10.0.1.{}", client.id)
            })
            .await?,
            port: 443u16
        })
        .await?;
    }

    let whole = Graph::load().await?;
    let mut labels = Vec::new();
    for key in whole.keys() {
        let excerpt = Excerpt::of(&[key]).await?;

        assert_eq!(excerpt.label(key), whole.label(key), "{key}");
        assert_eq!(
            Excerpt::default().diff(&excerpt, key),
            diff(&empty, &whole, key),
            "{key}"
        );
        labels.push(excerpt.label(key));
    }
    for label in ["10.0.0.5 (LAN A)", "10.0.0.9 (B)"] {
        assert!(labels.iter().any(|known| known == label), "{label}: {labels:?}");
    }
    assert_eq!(
        labels
            .iter()
            .filter(|label| label.starts_with("balancer 10.0.1."))
            .count(),
        2,
        "{labels:?}"
    );

    Ok(())
}
