use app::actions::{check_monitors, relate, send_alerts};
use app::ai::agents::Assistant;
use app::models::{
    AiConnection, AiProvider, ApiToken, App, Change, Client, ComputeCategory, ComputeNode, ConversationMessage,
    DataStore, Deployment, DnsRecord, Domain, EntityKey, Environment, EnvironmentClass, Hop, ImportDraft,
    NotificationChannel, Project, RelationType, Subdomain, User, Workload,
};
use laravel::ai::{Agent, Reply};
use laravel::http::client::{self, Attachment};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

const RUNBOOK: &str = "https://wiki.example.com/runbook/prod#restart";
const INCIDENT: &str = "https://insiden.example.com/tiket/42?priority=1";
const UPDATED_RUNBOOK: &str = "http://wiki.internal/ops/web-1";

fn details() -> Value {
    json!({
        "lifecycle": "active",
        "tags": null,
        "notes": null,
        "not_applicable": [],
        "links": [],
    })
}

#[laravel::test]
async fn all_seven_entity_types_save_and_validate_runbook_and_incident_urls(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let env = create!(Environment {
        name: "Production",
        class: EnvironmentClass::Prod,
    })
    .await?;

    app.post("/domains")
        .acting_as(&admin)
        .json(json!({
            "name": "toko.example",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "renewal": {},
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let domain = Domain::query()
        .filter(Domain::name.eq("toko.example"))
        .first_or_fail()
        .await?;
    assert_eq!(domain.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(domain.incident_url.as_deref(), Some(INCIDENT));

    app.post("/subdomains")
        .acting_as(&admin)
        .json(json!({
            "hostname": "api.toko.example",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let sub = Subdomain::query()
        .filter(Subdomain::hostname.eq("api.toko.example"))
        .first_or_fail()
        .await?;
    assert_eq!(sub.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(sub.incident_url.as_deref(), Some(INCIDENT));

    app.post("/compute-nodes")
        .acting_as(&admin)
        .json(json!({
            "name": "srv-1",
            "category": "host",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let server = ComputeNode::query()
        .filter(ComputeNode::name.eq("srv-1"))
        .first_or_fail()
        .await?;
    assert_eq!(server.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(server.incident_url.as_deref(), Some(INCIDENT));

    app.post("/apps")
        .acting_as(&admin)
        .json(json!({
            "service_name": "Checkout",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let app_row = App::query()
        .filter(App::service_name.eq("Checkout"))
        .first_or_fail()
        .await?;
    assert_eq!(app_row.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(app_row.incident_url.as_deref(), Some(INCIDENT));

    let deployment = create!(Deployment {
        app: &app_row,
        environment: &env,
    })
    .await?;

    app.post("/workloads")
        .acting_as(&admin)
        .json(json!({
            "deployment_id": deployment.id,
            "role": "web",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let workload = Workload::query()
        .filter(Workload::deployment_id.eq(deployment.id))
        .first_or_fail()
        .await?;
    assert_eq!(workload.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(workload.incident_url.as_deref(), Some(INCIDENT));

    app.post("/data-stores")
        .acting_as(&admin)
        .json(json!({
            "name": "pg-main",
            "kind": "postgresql",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let store = DataStore::query()
        .filter(DataStore::name.eq("pg-main"))
        .first_or_fail()
        .await?;
    assert_eq!(store.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(store.incident_url.as_deref(), Some(INCIDENT));

    app.post("/hops")
        .acting_as(&admin)
        .json(json!({
            "name": "edge-nginx",
            "category": "proxy",
            "runbook_url": RUNBOOK,
            "incident_url": INCIDENT,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);
    let hop = Hop::query().filter(Hop::name.eq("edge-nginx")).first_or_fail().await?;
    assert_eq!(hop.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(hop.incident_url.as_deref(), Some(INCIDENT));

    Ok(())
}

#[laravel::test]
async fn rejects_non_http_and_credentialed_urls_with_indonesian_messages(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for bad in [
        "javascript:alert(1)",
        "ftp://files.example.com/runbook",
        "file:///etc/passwd",
        "data:text/html,<h1>x</h1>",
        "wiki.example.com/runbook",
        "https://",
    ] {
        app.post("/compute-nodes")
            .acting_as(&admin)
            .json(json!({
                "name": "bad-scheme",
                "category": "host",
                "runbook_url": bad,
                "incident_url": bad,
                "details": details(),
            }))
            .await
            .assert_invalid_messages(&[
                ("runbook_url", "Isi alamat yang diawali http:// atau https://."),
                ("incident_url", "Isi alamat yang diawali http:// atau https://."),
            ]);
    }

    for secret_url in [
        "https://user:pass@wiki.example.com/runbook",
        "http://admin@wiki.example.com/runbook",
        "https://:onlypass@wiki.example.com/runbook",
        "https://@wiki.example.com/runbook",
    ] {
        app.post("/compute-nodes")
            .acting_as(&admin)
            .json(json!({
                "name": "bad-userinfo",
                "category": "host",
                "runbook_url": secret_url,
                "incident_url": secret_url,
                "details": details(),
            }))
            .await
            .assert_invalid_messages(&[
                ("runbook_url", "Jangan sertakan username atau password di dalam link."),
                ("incident_url", "Jangan sertakan username atau password di dalam link."),
            ]);
    }

    assert_eq!(ComputeNode::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn history_records_before_and_after_and_rollback_restores_links(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let server = create!(ComputeNode {
        name: "app-srv",
        category: ComputeCategory::Host,
        runbook_url: RUNBOOK,
        incident_url: INCIDENT,
    })
    .await?;

    app.put(format!("/compute-nodes/{}", server.id))
        .acting_as(&admin)
        .json(json!({
            "name": "app-srv",
            "category": "host",
            "runbook_url": UPDATED_RUNBOOK,
            "incident_url": null,
            "details": details(),
        }))
        .await
        .assert_valid(&[]);

    let updated = ComputeNode::find_or_fail(server.id).await?;
    assert_eq!(updated.runbook_url.as_deref(), Some(UPDATED_RUNBOOK));
    assert_eq!(updated.incident_url, None);

    let edit = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(edit.changed_by, admin.name);
    let runbook_diff = edit
        .fields()
        .iter()
        .find(|field| field.field == "runbook_url")
        .expect("runbook_url in diff");
    assert_eq!(runbook_diff.before, json!(RUNBOOK));
    assert_eq!(runbook_diff.after, json!(UPDATED_RUNBOOK));
    let incident_diff = edit
        .fields()
        .iter()
        .find(|field| field.field == "incident_url")
        .expect("incident_url in diff");
    assert_eq!(incident_diff.before, json!(INCIDENT));
    assert_eq!(incident_diff.after, Value::Null);

    app.post(format!("/changes/{}/restoration", edit.id))
        .acting_as(&admin)
        .json(json!({}))
        .await
        .assert_valid(&[]);

    let restored = ComputeNode::find_or_fail(server.id).await?;
    assert_eq!(restored.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(restored.incident_url.as_deref(), Some(INCIDENT));

    Ok(())
}

#[laravel::test]
async fn csv_and_json_export_and_csv_import_round_trip_and_reject_bad_links(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let server = create!(ComputeNode {
        name: "export-srv",
        category: ComputeCategory::Host,
        runbook_url: RUNBOOK,
        incident_url: INCIDENT,
    })
    .await?;

    let csv_body = app.get("/exports/compute_node").acting_as(&admin).await.text();
    assert!(csv_body.contains("Link runbook"), "{csv_body}");
    assert!(csv_body.contains("Link insiden"), "{csv_body}");
    assert!(csv_body.contains(RUNBOOK), "{csv_body}");
    assert!(csv_body.contains(INCIDENT), "{csv_body}");

    let json_body = app.get("/exports/all").acting_as(&admin).await.json();
    let exported = json_body
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] == server.id))
        .expect("exported server");
    assert_eq!(exported["fields"]["runbook_url"], RUNBOOK);
    assert_eq!(exported["fields"]["incident_url"], INCIDENT);

    let upload_csv = format!(
        "Nama;Kategori;Link runbook;Link insiden\r\n\
         export-srv;Server;{UPDATED_RUNBOOK};\r\n\
         imported-srv;Server;{RUNBOOK};{INCIDENT}\r\n\
         bad-scheme-srv;Server;javascript:alert(1);\r\n\
         bad-cred-srv;Server;https://user:pass@wiki.example.com/ops;\r\n"
    );
    app.post("/imports")
        .acting_as(&admin)
        .from("/imports/create")
        .attach("file", Attachment::from_data(upload_csv.into_bytes(), "servers.csv"))
        .form([("kind", "compute_node")])
        .await
        .assert_redirect();

    let draft = ImportDraft::query().latest(ImportDraft::id).first_or_fail().await?.id;
    let url = format!("/imports/{draft}");
    app.post(format!("{url}/check"))
        .acting_as(&admin)
        .from(&url)
        .json(json!({}))
        .await
        .assert_redirect();

    let page = app.get(&url).acting_as(&admin).await.assert_ok().assert_inertia();
    let rows = page.prop("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["result"]["status"], "changes");
    assert_eq!(rows[1]["result"]["status"], "new");
    assert_eq!(rows[2]["result"]["status"], "refused");
    assert!(
        rows[2]["result"]["reasons"]
            .to_string()
            .contains("Isi alamat yang diawali http:// atau https://.")
    );
    assert_eq!(rows[3]["result"]["status"], "refused");
    assert!(
        rows[3]["result"]["reasons"]
            .to_string()
            .contains("Jangan sertakan username atau password di dalam link.")
    );

    app.post(format!("{url}/confirmation"))
        .acting_as(&admin)
        .from(&url)
        .json(json!({}))
        .await
        .assert_redirect();

    let after = ComputeNode::find_or_fail(server.id).await?;
    assert_eq!(after.runbook_url.as_deref(), Some(UPDATED_RUNBOOK));
    assert_eq!(after.incident_url, None);

    let imported = ComputeNode::query()
        .filter(ComputeNode::name.eq("imported-srv"))
        .first_or_fail()
        .await?;
    assert_eq!(imported.runbook_url.as_deref(), Some(RUNBOOK));
    assert_eq!(imported.incident_url.as_deref(), Some(INCIDENT));

    assert!(
        ComputeNode::query()
            .filter(ComputeNode::name.is_in(["bad-scheme-srv", "bad-cred-srv"]))
            .get()
            .await?
            .is_empty()
    );

    Ok(())
}

#[laravel::test]
async fn alerts_include_runbook_and_incident_urls_for_telegram_webhook_and_email(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sub = create!(Subdomain {
        hostname: "shop.example.com",
        runbook_url: RUNBOOK,
        incident_url: INCIDENT,
    })
    .await?;
    create!(DnsRecord {
        subdomain_id: sub.id,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    {
        let _up = client::fake().with("shop.example.com*", 200);
        check_monitors().await?;
        app.travel(2.minutes());
    }

    let http = client::fake()
        .with(
            "api.telegram.org/*",
            json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
        )
        .with("hooks.example.com/*", 200)
        .with("shop.example.com*", 500);

    app.post("/notification-channels")
        .acting_as(&admin)
        .json(json!({
            "name": "Grup ops",
            "token": "123456:very-secret",
            "chat_id": "-100200",
            "is_silent": false,
            "timezone": "Asia/Jakarta",
            "down_message": "MATI {nama}",
            "up_message": "NYALA {nama}",
            "certificate_message": "SSL {nama}",
            "problem_message": "MASALAH {nama}",
        }))
        .await
        .assert_valid(&[]);

    app.post("/notification-channels")
        .acting_as(&admin)
        .json(json!({
            "name": "Webhook ops",
            "kind": "webhook",
            "timezone": "Asia/Jakarta",
            "url": "https://hooks.example.com/layer8",
        }))
        .await
        .assert_valid(&[]);

    for _ in 0..3 {
        check_monitors().await?;
        app.travel(2.minutes());
    }
    send_alerts().await?;

    let telegram_text = http
        .sent()
        .iter()
        .find(|req| req.url().ends_with("/sendMessage"))
        .and_then(|req| req.data()["text"].as_str().map(str::to_owned))
        .expect("telegram message sent");
    assert!(telegram_text.contains(RUNBOOK), "{telegram_text}");
    assert!(telegram_text.contains(INCIDENT), "{telegram_text}");

    let webhook = http
        .sent()
        .iter()
        .find(|req| req.url().contains("hooks.example.com/layer8"))
        .map(|req| req.data().clone())
        .expect("webhook received");
    assert_eq!(webhook["items"][0]["runbook_url"], RUNBOOK);
    assert_eq!(webhook["items"][0]["incident_url"], INCIDENT);
    let words = webhook["text"].as_str().unwrap_or_default();
    assert!(words.contains(RUNBOOK), "{words}");
    assert!(words.contains(INCIDENT), "{words}");

    let mut alert = app::models::Alert::example(app::models::AlertKind::Down);
    alert.items[0].runbook_url = Some(RUNBOOK.to_owned());
    alert.items[0].incident_url = Some(INCIDENT.to_owned());
    let rendered = alert.text("MATI {nama}\n{runbook}\n{insiden}", "Asia/Jakarta", true)?;
    assert_eq!(rendered.matches(RUNBOOK).count(), 1, "{rendered}");
    assert_eq!(rendered.matches(INCIDENT).count(), 1, "{rendered}");
    let email_words = app::actions::words(&alert, "Asia/Jakarta");
    assert!(email_words.contains(RUNBOOK), "{email_words}");
    assert!(email_words.contains(INCIDENT), "{email_words}");

    assert_eq!(NotificationChannel::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn problems_monitors_api_and_assistant_show_links_and_respect_client_scope(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let alfa = create!(Client { name: "Klien Alfa" }).await?;
    let alfa_project = create!(Project {
        client: &alfa,
        name: "Alfa Web",
    })
    .await?;
    let beta = create!(Client { name: "Klien Beta" }).await?;
    let beta_project = create!(Project {
        client: &beta,
        name: "Beta Secret",
    })
    .await?;

    let alfa_runbook = "https://wiki.example.com/runbook/alfa";
    let alfa_incident = "https://insiden.example.com/alfa";
    let beta_runbook = "https://wiki.example.com/runbook/beta-rahasia";
    let beta_incident = "https://insiden.example.com/beta-rahasia";

    let alfa_srv = create!(ComputeNode {
        name: "alfa-srv",
        category: ComputeCategory::Host,
        runbook_url: alfa_runbook,
        incident_url: alfa_incident,
    })
    .await?;
    relate(&alfa_srv, RelationType::BelongsToProject, &alfa_project).await?;

    let beta_srv = create!(ComputeNode {
        name: "beta-srv",
        category: ComputeCategory::Host,
        runbook_url: beta_runbook,
        incident_url: beta_incident,
    })
    .await?;
    relate(&beta_srv, RelationType::BelongsToProject, &beta_project).await?;

    let alfa_sub = create!(Subdomain {
        hostname: "alfa.example.com",
        runbook_url: alfa_runbook,
        incident_url: alfa_incident,
    })
    .await?;
    create!(DnsRecord {
        subdomain_id: alfa_sub.id,
        record_type: "A",
        target: "198.51.100.1",
    })
    .await?;
    relate(&alfa_sub, RelationType::BelongsToProject, &alfa_project).await?;

    let beta_sub = create!(Subdomain {
        hostname: "beta.example.com",
        runbook_url: beta_runbook,
        incident_url: beta_incident,
    })
    .await?;
    create!(DnsRecord {
        subdomain_id: beta_sub.id,
        record_type: "A",
        target: "198.51.100.2",
    })
    .await?;
    relate(&beta_sub, RelationType::BelongsToProject, &beta_project).await?;

    let _http = client::fake()
        .with("alfa.example.com*", 200)
        .with("beta.example.com*", 200);
    check_monitors().await?;

    let limited = User::factory().viewer().limited().create().await?;
    limited.clients().attach(alfa.id).await?;
    let (_, limited_token) = ApiToken::issue(&limited, "alfa-token", None, None).await?;

    let problems_page = app
        .get("/problems")
        .acting_as(&limited)
        .await
        .assert_ok()
        .assert_inertia();
    let problems_json = problems_page.prop("problems").cloned().unwrap_or_default().to_string();
    assert!(problems_json.contains(alfa_runbook), "{problems_json}");
    assert!(problems_json.contains(alfa_incident), "{problems_json}");
    assert!(!problems_json.contains(beta_runbook), "{problems_json}");
    assert!(!problems_json.contains(beta_incident), "{problems_json}");

    let monitors_page = app
        .get("/monitors")
        .acting_as(&limited)
        .await
        .assert_ok()
        .assert_inertia();
    let monitors_json = monitors_page.prop("monitors").cloned().unwrap_or_default().to_string();
    assert!(monitors_json.contains(alfa_runbook), "{monitors_json}");
    assert!(monitors_json.contains(alfa_incident), "{monitors_json}");
    assert!(!monitors_json.contains(beta_runbook), "{monitors_json}");
    assert!(!monitors_json.contains(beta_incident), "{monitors_json}");

    let inv = app
        .get("/api/v1/inventory")
        .token(&limited_token)
        .await
        .assert_ok()
        .text();
    assert!(inv.contains(alfa_runbook), "{inv}");
    assert!(inv.contains(alfa_incident), "{inv}");
    assert!(!inv.contains(beta_runbook), "{inv}");
    assert!(!inv.contains(beta_incident), "{inv}");

    let api_problems = app
        .get("/api/v1/problems")
        .token(&limited_token)
        .await
        .assert_ok()
        .text();
    assert!(api_problems.contains(alfa_runbook), "{api_problems}");
    assert!(api_problems.contains(alfa_incident), "{api_problems}");
    assert!(!api_problems.contains(beta_runbook), "{api_problems}");
    assert!(!api_problems.contains(beta_incident), "{api_problems}");

    let limited_editor = User::factory().editor().limited().create().await?;
    limited_editor.clients().attach(alfa.id).await?;

    let ai_conn = create!(AiConnection {
        name: "AI ops",
        provider: AiProvider::Anthropic,
        model: "claude-opus-5-6",
        api_key: laravel::crypt::encrypt_string("right-key")?,
    })
    .await?;
    let _fake = Assistant::fake().script([
        Reply::calls(vec![
            (
                "look_at_items".to_owned(),
                json!({ "keys": [EntityKey::from(&alfa_srv).to_string(), EntityKey::from(&beta_srv).to_string()] }),
            ),
            ("list_problems".to_owned(), json!({})),
            ("list_monitors".to_owned(), json!({})),
            (
                "propose_changes".to_owned(),
                json!({
                    "changes": [
                        { "item": EntityKey::from(&alfa_srv).to_string(), "field": "runbook_url", "action": "set", "value": UPDATED_RUNBOOK },
                        { "item": EntityKey::from(&alfa_srv).to_string(), "field": "incident_url", "action": "set", "value": "ftp://wiki.example.com/ops" },
                        { "item": EntityKey::from(&alfa_srv).to_string(), "field": "incident_url", "action": "set", "value": "https://user:pass@wiki.example.com/ops" }
                    ]
                }),
            ),
        ]),
        Reply::text("Siap."),
    ]);

    let conv_id = app
        .post("/conversations")
        .acting_as(&limited_editor)
        .json(json!({ "text": "cek runbook" }))
        .await
        .assert_ok()
        .json()["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let streamed = app
        .post(format!("/conversations/{conv_id}/messages"))
        .acting_as(&limited_editor)
        .json(json!({
            "text": "cek runbook",
            "ai_connection_id": ai_conn.id,
            "page": "Masalah",
            "item": null,
            "timezone": "Asia/Jakarta",
        }))
        .await
        .assert_ok()
        .text();
    assert!(streamed.contains("Siap."), "{streamed}");

    let tool_messages = ConversationMessage::query()
        .filter(ConversationMessage::role.eq("tool"))
        .order_by(ConversationMessage::id)
        .get()
        .await?;
    let mut outputs = Vec::new();
    for message in tool_messages {
        let payload: Value = serde_json::from_str(&message.payload)?;
        if let Some(items) = payload["content"].as_array() {
            outputs.extend(items.iter().map(|entry| entry["output"]["value"].clone()));
        }
    }
    assert_eq!(outputs.len(), 4);

    let looked_text = outputs[0].to_string();
    assert!(looked_text.contains(alfa_runbook), "{looked_text}");
    assert!(looked_text.contains(alfa_incident), "{looked_text}");
    assert!(!looked_text.contains(beta_runbook), "{looked_text}");
    assert!(!looked_text.contains(beta_incident), "{looked_text}");

    let ai_problems = outputs[1].to_string();
    assert!(ai_problems.contains(alfa_runbook), "{ai_problems}");
    assert!(!ai_problems.contains(beta_runbook), "{ai_problems}");

    let ai_monitors = outputs[2].to_string();
    assert!(ai_monitors.contains(alfa_runbook), "{ai_monitors}");
    assert!(!ai_monitors.contains(beta_runbook), "{ai_monitors}");

    let proposed = &outputs[3];
    assert_eq!(proposed["proposed"].as_array().map(Vec::len), Some(1), "{proposed}");
    assert_eq!(proposed["refused"].as_array().map(Vec::len), Some(2), "{proposed}");

    app.put(format!("/compute-nodes/{}", alfa_srv.id))
        .acting_as(&limited)
        .json(json!({
            "name": "alfa-srv",
            "category": "host",
            "runbook_url": UPDATED_RUNBOOK,
            "details": details(),
        }))
        .await
        .assert_status(403);

    app.put(format!("/compute-nodes/{}", beta_srv.id))
        .acting_as(&limited_editor)
        .json(json!({
            "name": "beta-srv",
            "category": "host",
            "runbook_url": UPDATED_RUNBOOK,
            "details": details(),
        }))
        .await
        .assert_not_found();

    let _ = admin;
    Ok(())
}
