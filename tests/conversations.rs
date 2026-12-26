use app::actions::relate;
use app::ai::agents::Assistant;
use app::models::{
    AiConnection, AiProvider, BackupDestination, BackupStatus, BillingCycle, ComputeCategory, ComputeNode,
    Conversation, ConversationMessage, DestinationKind, Domain, EntityKey, EntityType, Frequency, HostType, Ip,
    LinkedAccount, Network, Project, Provider, RelationType, SelfBackup, SelfBackupPlan, ServiceKind, Source,
    Subscription, User, ZoneCheck, ZoneRecords,
};
use app::sources::{Observation, ZoneRecord};
use laravel::ai::{Agent, Reply};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use serde_json::Value;

async fn linked() -> laravel::Result<AiConnection> {
    create!(AiConnection {
        name: "AI kantor",
        provider: AiProvider::Anthropic,
        model: "claude-opus-5-6",
        api_key: laravel::crypt::encrypt_string("right-key")?,
    })
    .await
}

/// Someone who chats from the page of the servers.
struct Chatter<'a> {
    app: &'a Application,
    user: User,
    connection: AiConnection,
}

impl Chatter<'_> {
    async fn start(&self, text: &str) -> String {
        let started = self
            .app
            .post("/conversations")
            .json(json!({ "text": text }))
            .acting_as(&self.user)
            .await;

        started.assert_ok().json()["id"].as_str().unwrap_or_default().to_owned()
    }

    /// Everything that was streamed back.
    async fn say(&self, id: &str, text: &str, item: Option<EntityKey>) -> String {
        self.app
            .post(format!("/conversations/{id}/messages"))
            .json(json!({
                "text": text,
                "ai_connection_id": self.connection.id,
                "page": "Server",
                "item": item,
                "timezone": "Asia/Jakarta",
            }))
            .acting_as(&self.user)
            .await
            .assert_ok()
            .text()
    }

    async fn read(&self, id: &str) -> Value {
        let shown = self.app.get(format!("/conversations/{id}")).acting_as(&self.user).await;

        shown.assert_ok().json()
    }
}

async fn chatter(app: &Application) -> laravel::Result<Chatter<'_>> {
    Ok(Chatter {
        app,
        user: User::factory().create().await?,
        connection: linked().await?,
    })
}

fn call(tool: &str, arguments: Value) -> (String, Value) {
    (tool.to_owned(), arguments)
}

/// What each tool returned, in the order that they were called.
async fn results() -> laravel::Result<Vec<Value>> {
    let messages = ConversationMessage::query()
        .filter(ConversationMessage::role.eq("tool"))
        .order_by(ConversationMessage::id)
        .get()
        .await?;
    let mut results = Vec::new();

    for message in messages {
        let payload: Value = serde_json::from_str(&message.payload)?;
        let content = payload["content"].as_array().cloned().unwrap_or_default();
        results.extend(content.into_iter().map(|result| result["output"]["value"].clone()));
    }

    Ok(results)
}

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
    })
    .await
}

#[laravel::test]
async fn the_dns_of_a_domain_is_explained(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let domain = create!(Domain { name: "example.com" }).await?;
    let records = [
        ("example.com", "MX", "1 smtp.google.com"),
        ("webmail.example.com", "A", "192.0.2.10"),
    ];
    create!(ZoneCheck {
        domain_id: domain.id,
        records: ZoneRecords(
            records
                .map(|(name, kind, content)| ZoneRecord::new(name, kind, content))
                .into()
        ),
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let _fake = Assistant::fake().script([
        Reply::calls(vec![call(
            "review_dns",
            json!({ "domains": ["Example.com.", "example.org"] }),
        )]),
        Reply::text("Webmail-nya sisa hosting lama."),
    ]);

    let id = chatter.start("dns example.com ada yang bentrok?").await;
    chatter.say(&id, "dns example.com ada yang bentrok?", None).await;

    let results = results().await?;
    let review = &results[0][0];
    assert_eq!(review["mailboxes_at"], "Google");
    assert_eq!(review["findings"][0]["code"], "old_webmail");
    assert_eq!(
        review["findings"][0]["remove"],
        json!(["webmail.example.com A 192.0.2.10"])
    );
    assert_eq!(results[0][1]["failure"], "This domain isn't in the inventory.");

    Ok(())
}

#[laravel::test]
async fn an_answer_is_found_in_the_inventory(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let server = EntityKey::from(&server("vm-app-1").await?);
    self::server("vm-db-1").await?;
    let fake = Assistant::fake()
        .script([
            Reply::calls(vec![
                call("get_current_page", json!({})),
                call("find_items", json!({ "item_type": "compute_node", "text": "APP-1" })),
            ]),
            Reply::text("Itu **vm-app-1**."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("server ini apa?").await;
    let streamed = chatter.say(&id, "server ini apa?", Some(server)).await;
    assert!(streamed.contains("find_items"));
    assert!(streamed.contains("Itu **vm-app-1**."));
    fake.assert_tool_called("get_current_page");

    let tools = ConversationMessage::query()
        .filter(ConversationMessage::role.eq("tool"))
        .first_or_fail()
        .await?;
    assert!(tools.payload.contains("vm-app-1"));
    assert!(!tools.payload.contains("vm-db-1"));

    let chat = chatter.read(&id).await;
    assert_eq!(chat["turns"][0]["question"], "server ini apa?");
    assert_eq!(chat["turns"][0]["parts"][1]["name"], "find_items");
    assert_eq!(chat["turns"][0]["parts"][2]["text"], "Itu **vm-app-1**.");
    assert_eq!(chat["turns"][0]["is_answered"], true);

    app.get("/conversations")
        .acting_as(&chatter.user)
        .await
        .assert_ok()
        .assert_json_path("conversations.0.title", "server ini apa?")
        .assert_json_path("conversations.0.ai_connection_id", chatter.connection.id)
        .assert_json_path("connections.0.name", "AI kantor");

    Ok(())
}

#[laravel::test]
async fn a_chat_knows_enough_of_its_connection_to_change_it(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;

    let overview = app.get("/conversations").acting_as(&chatter.user).await;
    let overview = overview.assert_ok().json();
    let connection = &overview["connections"][0];
    assert_eq!(connection["provider"], "anthropic");
    assert_eq!(connection["model"], "claude-opus-5-6");
    assert_eq!(connection["has_key"], true);
    assert_eq!(connection["runs_weekly"], false);
    assert!(overview["default_models"]["anthropic"].is_string());
    // The key itself is never sent...
    assert_eq!(connection.get("api_key"), None);

    Ok(())
}

#[laravel::test]
async fn everything_that_the_ai_looks_up_can_be_looked_back_at(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let server = EntityKey::from(&server("vm-app-1").await?).to_string();
    let _fake = Assistant::fake().script([
        Reply::calls(vec![
            call("get_overview", json!({})),
            call("look_at_items", json!({ "keys": [server] })),
            call("list_hosts", json!({ "text": null })),
            call("list_problems", json!({})),
            call("list_costs", json!({})),
            call("list_monitors", json!({})),
            call("list_backups", json!({})),
            call("list_changes", json!({ "item": server })),
            call("list_fields", json!({ "item_types": ["compute_node", "provider"] })),
        ]),
        Reply::text("Aman."),
    ]);

    let id = chatter.start("cek semuanya").await;
    chatter.say(&id, "cek semuanya", None).await;

    let chat = chatter.read(&id).await;
    let parts = chat["turns"][0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 10);
    assert!(parts[..9].iter().all(|step| step["is_failed"] == false), "{parts:?}");
    assert_eq!(chat["turns"][0]["is_answered"], true);

    Ok(())
}

#[laravel::test]
async fn only_admins_hear_from_the_ai_about_the_backups_of_layer8(app: Application) -> laravel::Result<()> {
    let storage = create!(BackupDestination {
        name: "Lokal",
        kind: DestinationKind::Other,
        config: ""
    })
    .await?;
    create!(SelfBackupPlan {
        backup_destination_id: storage.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    create!(SelfBackup {
        backup_destination_id: storage.id,
        status: BackupStatus::Failed,
        key_fingerprint: "0123456789ab",
        failure: "The disk is full.",
        started_at: laravel::now().timestamp(),
        finished_at: laravel::now().timestamp(),
    })
    .await?;
    let connection = linked().await?;

    for (user, count) in [
        (User::factory().create().await?, 1),
        (User::factory().viewer().create().await?, 0),
    ] {
        let chatter = Chatter {
            app: &app,
            user,
            connection: AiConnection::find_or_fail(connection.id).await?,
        };
        let _fake = Assistant::fake().script([
            Reply::calls(vec![call("list_problems", json!({}))]),
            Reply::text("Aman."),
        ]);
        let id = chatter.start("ada masalah?").await;
        chatter.say(&id, "ada masalah?", None).await;

        let results = results().await?;
        let problems = results.last().expect("the problems were listed")["admin_problems"].clone();
        assert_eq!(problems.as_array().map(Vec::len), Some(count), "{problems}");
    }

    Ok(())
}

#[laravel::test]
async fn the_ai_can_look_at_what_has_no_price_yet(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    create!(Subscription {
        plan_name: "Domain",
        service_kind: ServiceKind::Domain,
        price: "100".parse::<Decimal>()?,
        currency: "USD",
        billing_cycle: BillingCycle::Yearly
    })
    .await?;
    let cloud = create!(Subscription {
        plan_name: "Cloud",
        service_kind: ServiceKind::Other,
        billing_cycle: BillingCycle::UsageBased
    })
    .await?;
    let project = Project::factory().create().await?;
    relate(&cloud, RelationType::BelongsToProject, &project).await?;
    let _fake = Assistant::fake().script([
        Reply::calls(vec![
            call("get_overview", json!({})),
            call("list_costs", json!({})),
            call(
                "look_at_items",
                json!({ "keys": [EntityKey::from(&project).to_string()] }),
            ),
        ]),
        Reply::text("US$8,33 per bulan."),
    ]);

    let id = chatter.start("berapa biayanya?").await;
    chatter.say(&id, "berapa biayanya?", None).await;

    let results = results().await?;
    let cost = json!({
        "monthly": { "USD": "8.33" },
        "unpriced": [EntityKey::from(&cloud).to_string()],
        "nearest_expiry": null,
    });
    assert_eq!(results[0]["cost"], cost);
    assert_eq!(results[1]["total"], cost);
    assert_eq!(
        results[2][0]["cost"],
        json!({ "monthly": {}, "unpriced": cost["unpriced"], "nearest_expiry": null })
    );

    Ok(())
}

#[laravel::test]
async fn changes_and_new_items_are_only_proposed(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let server = server("vm-app-1").await?;
    let provider = create!(Provider::factory() { name: "Contoh Cloud" }).await?;
    let domain = create!(Domain { name: "example.com" }).await?;
    let change = |item: String, field: &str, value: String| json!({ "item": item, "field": field, "action": "set", "value": value });
    let value = |field: &str, value: &str| json!({ "field": field, "value": value });

    let _fake = Assistant::fake()
        .script([
            Reply::calls(vec![
                call(
                    "propose_changes",
                    json!({
                        "new_items": [{ "name": "new:record", "item_type": "dns_record", "values": [
                            value("record_type", "A"),
                            value("target", "192.0.2.10"),
                            value("proxied", "true"),
                            value("password", "rahasia"),
                        ] }],
                        "changes": [
                            change(EntityKey::from(&server).to_string(), "provider_id", EntityKey::from(&provider).to_string()),
                            change(EntityKey::from(&domain).to_string(), "renewal.price", "150000.00".to_owned()),
                            change(EntityKey::from(&domain).to_string(), "renewal.price", "160000".to_owned()),
                            change(EntityKey::from(&domain).to_string(), "renewal.expires_on", "besok".to_owned()),
                            change("compute_node:999".to_owned(), "name", "vm-lain".to_owned()),
                        ],
                    }),
                ),
            ]),
            Reply::text("Tinggal klik Terapkan."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("betulkan ya").await;
    chatter.say(&id, "betulkan ya", None).await;

    let chat = chatter.read(&id).await;
    let turn = &chat["turns"][0];
    assert_eq!(turn["suggestions"].as_array().map(Vec::len), Some(2));
    assert_eq!(turn["suggestions"][0]["value"], json!(EntityKey::from(&provider)));
    assert_eq!(turn["suggestions"][0]["is_done"], false);
    assert_eq!(turn["suggestions"][1]["value"], "150000");
    assert_eq!(chat["items"].as_object().map(serde_json::Map::len), Some(2));
    assert_eq!(turn["drafts"][0]["entity_type"], json!(EntityType::DnsRecord));
    assert_eq!(
        turn["drafts"][0]["values"],
        json!([
            { "field": "record_type", "value": "A" },
            { "field": "target", "value": "192.0.2.10" },
            { "field": "proxied", "value": true },
        ])
    );
    assert_eq!(ComputeNode::find_or_fail(server.id).await?.provider_id, None);

    let refused = results().await?[0]["refused"].clone();
    let about: Vec<&str> = refused
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|refusal| refusal["field"].as_str().or(refusal["change"]["value"].as_str()))
        .collect();
    assert_eq!(about, ["password", "subdomain_id", "160000", "besok", "vm-lain"]);

    // Someone applies it, in whichever way...
    let mut server = server;
    laravel::model::update!(server {
        provider_id: provider.id
    })
    .await?;
    let chat = chatter.read(&id).await;
    assert_eq!(chat["turns"][0]["suggestions"][0]["is_done"], true);
    assert_eq!(chat["items"].as_object().map(serde_json::Map::len), Some(1));

    Ok(())
}

#[laravel::test]
async fn an_address_is_recognized_without_its_network_while_it_is_the_only_one(
    app: Application,
) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let office = create!(Network {
        name: "Kantor",
        cidr: "10.0.0.0/24"
    })
    .await?;
    let branch = create!(Network {
        name: "Cabang",
        cidr: "10.0.0.0/24"
    })
    .await?;
    let known = create!(Ip {
        address: "203.0.113.7",
        network: &office
    })
    .await?;
    for network in [&office, &branch] {
        create!(Ip {
            address: "10.0.0.5",
            network
        })
        .await?;
    }
    let address = |name: &str, address: &str| json!({ "name": name, "item_type": "ip", "values": [{ "field": "address", "value": address }] });

    let _fake = Assistant::fake()
        .script([
            Reply::call(
                "propose_changes",
                json!({ "new_items": [address("new:dc", "203.0.113.7"), address("new:lan", "10.0.0.5")] }),
            ),
            Reply::text("Sudah."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("catat alamatnya").await;
    chatter.say(&id, "catat alamatnya", None).await;

    let refused = results().await?[0]["refused"].clone();
    let about: Vec<(&str, Option<&str>)> = refused
        .as_array()
        .into_iter()
        .flatten()
        .map(|refusal| (refusal["item"].as_str().unwrap_or_default(), refusal["field"].as_str()))
        .collect();
    assert_eq!(about, [("new:dc", None), ("new:lan", Some("network_id"))]);
    assert!(
        refused[0]["reason"]
            .to_string()
            .contains(&EntityKey::from(&known).to_string())
    );

    Ok(())
}

#[laravel::test]
async fn new_items_can_point_at_each_other(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let known = create!(Provider::factory() { name: "Contoh Cloud" }).await?;
    let domain = EntityKey::from(&create!(Domain { name: "example.com" }).await?);
    let value = |field: &str, value: &str| json!({ "field": field, "value": value });
    let link = |field: &str, value: &str| json!({ "item": domain.to_string(), "field": field, "action": "set", "value": value });

    let _fake = Assistant::fake()
        .script([
            Reply::call(
                "propose_changes",
                json!({
                    "new_items": [
                        { "name": "new:renewal", "item_type": "subscription", "values": [
                            value("plan_name", "Domain example.com"),
                            value("provider_id", "new:registrar"),
                            value("covers", &domain.to_string()),
                        ] },
                        { "name": "new:registrar", "item_type": "provider", "values": [
                            value("name", "Contoh Registrar"),
                            value("kinds", "registrar, dns_host"),
                        ] },
                        { "name": "new:cloud", "item_type": "provider", "values": [value("name", "contoh cloud")] },
                    ],
                    "changes": [link("registered_at", "new:registrar"), link("hosted_at", "new:cloud")],
                }),
            ),
            Reply::call(
                "propose_changes",
                json!({ "changes": [link("dns_hosted_at", "new:registrar"), link("mail_at", "new:unknown")] }),
            ),
            Reply::text("Tinggal klik Terapkan semua."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("lengkapi ya").await;
    chatter.say(&id, "lengkapi ya", None).await;

    let chat = chatter.read(&id).await;
    let turn = &chat["turns"][0];
    let new = json!({ "new": "registrar", "entity_type": "provider", "label": "Contoh Registrar" });
    assert_eq!(turn["drafts"].as_array().map(Vec::len), Some(2));
    assert_eq!(turn["drafts"][0]["values"][1]["value"], new);
    assert_eq!(turn["drafts"][0]["saved"], Value::Null);
    assert_eq!(turn["drafts"][1]["values"][1]["value"], "registrar,dns_host");
    assert_eq!(turn["suggestions"].as_array().map(Vec::len), Some(3));
    assert_eq!(turn["suggestions"][0]["value"], new);
    assert_eq!(turn["suggestions"][1]["value"], json!(EntityKey::from(&known)));
    assert_eq!(turn["suggestions"][2]["field"], "dns_hosted_at");

    // Once it's saved, the others point at it...
    let registrar = create!(Provider::factory() { name: "Contoh Registrar" }).await?;
    let registrar = json!(EntityKey::from(&registrar));
    let chat = chatter.read(&id).await;
    let turn = &chat["turns"][0];
    assert_eq!(turn["drafts"][0]["saved"], Value::Null);
    assert_eq!(turn["drafts"][0]["values"][1]["value"], registrar);
    assert_eq!(turn["drafts"][1]["saved"], registrar);
    assert_eq!(turn["suggestions"][0]["value"], registrar);

    Ok(())
}

#[laravel::test]
async fn what_a_provider_reports_is_not_changed_here(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let reported = json!({ "domains": [{
        "name": "example.com",
        "is_registered": true,
        "expires_on": "2030-01-31",
        "nameservers": ["ns1.example.net", "ns2.example.net"],
        "records": null,
    }] });
    create!(LinkedAccount::factory() {
        source: Source::Hostinger,
        name: "Hostinger",
        observation: serde_json::from_value::<Observation>(reported)?,
        synced_at: laravel::now().timestamp(),
    })
    .await?;
    let domain = EntityKey::from(&create!(Domain { name: "example.com" }).await?);
    let change = |field: &str, value: &str| json!({ "item": domain.to_string(), "field": field, "action": "set", "value": value });

    let _fake = Assistant::fake()
        .script([
            Reply::call(
                "propose_changes",
                json!({ "changes": [
                    change("nameservers", "ns8.example.net, ns9.example.net"),
                    change("nameservers", "ns1.example.net, ns2.example.net, ns3.example.net"),
                    change("renewal.expires_on", "2031-01-31"),
                    change("renewal.starts_on", "2020-01-31"),
                    { "item": domain.to_string(), "field": "covers", "action": "not_applicable", "value": "" },
                ] }),
            ),
            Reply::text("Sebagian mengikuti Hostinger."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("betulkan ya").await;
    chatter.say(&id, "betulkan ya", None).await;

    let result = &results().await?[0];
    let fields = |list: &Value| -> Vec<Value> {
        let list = list.as_array().into_iter().flatten();

        list.map(|entry| entry.get("change").unwrap_or(entry)["field"].clone())
            .collect()
    };
    assert_eq!(
        fields(&result["proposed"]),
        ["nameservers", "renewal.starts_on", "covers"]
    );
    assert_eq!(fields(&result["refused"]), ["nameservers", "renewal.expires_on"]);
    assert!(result["refused"][1]["reason"].to_string().contains("Hostinger reports"));

    Ok(())
}

#[laravel::test]
async fn a_chat_is_only_for_the_person_who_started_it(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let _fake = Assistant::fake().reply("Halo!").prevent_stray_prompts();
    let id = chatter.start("halo").await;
    chatter.say(&id, "halo", None).await;

    let other = User::factory().create().await?;
    let url = format!("/conversations/{id}");
    app.get(&url).acting_as(&other).await.assert_not_found();
    app.delete(&url).acting_as(&other).await.assert_not_found();
    app.get("/conversations")
        .acting_as(&other)
        .await
        .assert_json_count_at("conversations", 0);

    app.delete(&url).acting_as(&chatter.user).await.assert_no_content();
    assert_eq!(Conversation::query().count().await?, 0);
    assert_eq!(ConversationMessage::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_secret_is_not_passed_on(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let fake = Assistant::fake().reply("Baik.").prevent_stray_prompts();
    let id = chatter.start("halo").await;

    for text in [
        "login pakai password: hunter2-rahasia",
        "password server saya: S3cret-pass",
    ] {
        app.post(format!("/conversations/{id}/messages"))
            .json(json!({
                "text": text,
                "ai_connection_id": chatter.connection.id,
                "page": "Server",
                "timezone": "Asia/Jakarta",
            }))
            .acting_as(&chatter.user)
            .await
            .assert_invalid(&["text"]);
    }
    fake.assert_not_prompted();

    chatter
        .say(&id, "password servernya disimpan di: 1Password", None)
        .await;
    fake.assert_prompted_times(1);

    Ok(())
}

/// What Claude streams when it thinks first and then says something.
fn thinking_aloud(text: &str) -> String {
    let events = [
        json!({ "type": "message_start", "message": { "id": "msg_1", "usage": { "input_tokens": 9, "output_tokens": 1 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Cek dulu." } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "c2lnbmVk" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "text_delta", "text": text } }),
        json!({ "type": "content_block_stop", "index": 1 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 12 } }),
        json!({ "type": "message_stop" }),
    ];

    events
        .iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

#[laravel::test]
async fn thoughts_are_shown_but_not_sent_back(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let http = client::fake().with("api.anthropic.com/v1/messages", |_: &Request| {
        client::response()
            .header("content-type", "text/event-stream")
            .body(thinking_aloud("Halo juga!"))
    });

    let id = chatter.start("halo").await;
    let streamed = chatter.say(&id, "halo", None).await;
    assert!(streamed.contains("Cek dulu."));
    chatter.say(&id, "apa kabar?", None).await;

    let chat = chatter.read(&id).await;
    assert_eq!(
        chat["turns"][0]["parts"][0],
        json!({ "type": "thought", "text": "Cek dulu." })
    );
    assert_eq!(
        chat["turns"][1]["parts"][1],
        json!({ "type": "text", "text": "Halo juga!" })
    );

    let sent = http.sent();
    let question: Value = sent[1].json()?;
    assert_eq!(question["thinking"]["display"], "summarized");
    assert_eq!(question["cache_control"]["type"], "ephemeral");
    assert_eq!(
        question["messages"][1],
        json!({ "role": "assistant", "content": [{ "type": "text", "text": "Halo juga!" }] })
    );

    Ok(())
}

#[laravel::test]
async fn a_question_that_failed_can_be_asked_again(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let id = chatter.start("halo").await;

    {
        let _http = client::fake().with(
            "api.anthropic.com/v1/messages",
            client::response().status(400).json(json!({
                "type": "error",
                "error": { "type": "invalid_request_error", "message": "prompt is too long: 1200000 tokens > 1000000 maximum" },
            })),
        );
        let streamed = chatter.say(&id, "halo", None).await;
        assert!(streamed.contains("failure") && streamed.contains("terlalu panjang"));
    }

    assert_eq!(chatter.read(&id).await["turns"][0]["is_answered"], false);

    let _fake = Assistant::fake().reply("Halo!").reply("Baik.").prevent_stray_prompts();
    chatter.say(&id, "halo", None).await;
    chatter.say(&id, "apa kabar?", None).await;

    let chat = chatter.read(&id).await;
    let questions: Vec<&Value> = chat["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|turn| &turn["question"])
        .collect();
    assert_eq!(questions, ["halo", "apa kabar?"]);
    assert_eq!(chat["turns"][0]["is_answered"], true);

    Ok(())
}

#[laravel::test]
async fn a_chat_goes_on_after_an_answer_was_cut_off(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let id = chatter.start("cek server").await;

    {
        let _fake = Assistant::fake()
            .script([Reply::call("get_overview", json!({})), Reply::text("Aman.")])
            .prevent_stray_prompts();
        chatter.say(&id, "cek server", None).await;
    }

    // Only the question and the call of the tool are left when someone leaves right then...
    ConversationMessage::query()
        .filter(
            ConversationMessage::id.gt(ConversationMessage::query()
                .filter(ConversationMessage::role.eq("assistant"))
                .order_by(ConversationMessage::id)
                .first_or_fail()
                .await?
                .id),
        )
        .delete()
        .await?;

    let _fake = Assistant::fake().reply("Halo!").prevent_stray_prompts();
    chatter.say(&id, "halo", None).await;

    let roles: Vec<String> = ConversationMessage::query()
        .order_by(ConversationMessage::id)
        .get()
        .await?
        .into_iter()
        .map(|message| message.role)
        .collect();
    assert_eq!(roles, ["user", "user", "assistant"]);

    Ok(())
}

#[laravel::test]
async fn dates_come_from_the_registry_instead_of_what_was_recorded(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    app.post("/domains")
        .json(json!({
            "name": "example.com",
            "renewal": { "expires_on": "2027-01-01" },
            "details": { "lifecycle": "active" },
        }))
        .acting_as(&chatter.user)
        .await
        .assert_valid(&[]);
    let domain = EntityKey::from(&Domain::query().first_or_fail().await?).to_string();
    let _internet = client::fake()
        .with(
            "data.iana.org/rdap/dns.json",
            json!({ "services": [[["net", "com"], ["https://registry.example/v1/"]]] }),
        )
        .with(
            "registry.example/v1/domain/example.com",
            json!({
                "objectClassName": "domain",
                "status": ["active"],
                "events": [
                    { "eventAction": "registration", "eventDate": "1995-08-14T04:00:00Z" },
                    { "eventAction": "expiration", "eventDate": "2027-08-13T04:00:00Z" },
                ],
                "entities": [{
                    "roles": ["registrar"],
                    "vcardArray": ["vcard", [["version", {}, "text", "4.0"], ["fn", {}, "text", "Contoh Registrar"]]],
                }],
                "nameservers": [{ "ldhName": "NS1.EXAMPLE.NET." }],
            }),
        )
        .with("registry.example/v1/domain/example.net", client::response().status(404))
        .with(
            "rdap.arin.net/registry/ip/8.8.8.8",
            json!({
                "objectClassName": "ip network",
                "name": "CONTOH",
                "startAddress": "8.8.8.0",
                "endAddress": "8.8.8.255",
            }),
        )
        .prevent_stray_requests();
    let change = |field: &str, value: &str| json!({ "item": domain, "field": field, "action": "set", "value": value });
    let _fake = Assistant::fake()
        .script([
            Reply::calls(vec![
                call("look_up_registrations", json!({ "names": [] })),
                call(
                    "look_up_registrations",
                    json!({ "names": ["App.Example.net.", "8.8.8.8", "10.0.0.4", "localhost"] }),
                ),
            ]),
            Reply::call(
                "propose_changes",
                json!({ "changes": [
                    change("renewal.starts_on", "1995-08-14"),
                    change("renewal.expires_on", "2027-08-13"),
                ] }),
            ),
            Reply::text("Terdaftar sejak 1995."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("cocokkan domain dengan registry").await;
    chatter.say(&id, "cocokkan domain dengan registry", None).await;

    let results = results().await?;
    let known = &results[0]["checked"][0];
    assert_eq!(known["item"], domain);
    assert_eq!(known["registry"]["registered_on"], "1995-08-14");
    assert_eq!(known["registry"]["registrar"], "Contoh Registrar");
    assert_eq!(known["registry"]["nameservers"], json!(["ns1.example.net"]));
    assert_eq!(known["recorded"]["registered_on"], Value::Null);
    assert_eq!(known["recorded"]["expires_on"], "2027-01-01");

    let others = &results[1]["checked"];
    assert!(others[0]["failure"].is_string());
    assert_eq!(others[1]["registry"]["holder"], "CONTOH");
    assert_eq!(others[2]["name"], "example.net");
    assert_eq!(others[2]["registry"], "not registered");
    assert!(others[3]["failure"].is_string());

    let chat = chatter.read(&id).await;
    let suggestions = &chat["turns"][0]["suggestions"];
    assert_eq!(suggestions[0]["field"], "renewal.starts_on");
    assert_eq!(suggestions[0]["current"], Value::Null);
    assert_eq!(suggestions[1]["current"], "2027-01-01");
    assert_eq!(suggestions[1]["value"], "2027-08-13");

    Ok(())
}

#[laravel::test]
async fn dns_and_websites_are_looked_at_right_now(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let _internet = client::fake()
        .with("cloudflare-dns.com/dns-query*", |request: &Request| {
            let answers = match request.url() {
                url if url.contains("name=example.org") && url.ends_with("type=15") => {
                    json!([{ "type": 15, "data": "10 mail.example.org." }])
                }
                url if url.contains("name=mail.example.org") && url.ends_with("type=1") => {
                    json!([{ "type": 1, "data": "10.0.0.25" }, { "type": 1, "data": "198.51.100.25" }])
                }
                url if !url.contains("name=www.example.com") => json!([]),
                url if url.ends_with("type=5") => json!([{ "type": 5, "data": "web.example.net." }]),
                url if url.ends_with("type=1") => json!([
                    { "type": 5, "data": "web.example.net." },
                    { "type": 1, "data": "192.0.2.10" },
                ]),
                _ => json!([]),
            };

            json!({ "Status": 0, "Answer": answers })
        })
        .with(
            "https://www.example.com",
            client::response()
                .status(503)
                .header("server", "nginx")
                .header("x-powered-by", "PHP/8.4")
                .header("date", "Thu, 24 Dec 2026 03:00:00 GMT")
                .header("set-cookie", "laravel_session=some-secret; path=/; httponly")
                .body(
                    "<html><head><title>\n Toko Contoh </title><meta name=\"generator\" content=\"Contoh 1.0\">\n\
                    <link href='/build/app.css?v=2'><script src=\"/build/app.js\"></script>\n\
                    <script src=\"/build/app.js\"></script></head></html>",
                ),
        )
        .with(
            "rdap.arin.net/registry/ip/198.51.100.25",
            json!({ "objectClassName": "ip network", "name": "CONTOH-MAIL" }),
        )
        .with("rdap.arin.net/*", client::response().status(404))
        .with("*down.example.com*", client::failed_connection())
        .with("*generate_204", client::response().status(204))
        .prevent_stray_requests();
    let _fake = Assistant::fake()
        .script([
            Reply::calls(vec![
                call(
                    "look_up_dns",
                    json!({ "names": ["www.example.com", "example.com/path", "example.org"] }),
                ),
                call(
                    "visit_websites",
                    json!({ "hosts": ["www.example.com", "down.example.com", "http://example.com"] }),
                ),
                call("visit_websites", json!({ "hosts": ["down.example.com"] })),
            ]),
            Reply::text("Yang satu mati."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("cek www").await;
    chatter.say(&id, "cek www", None).await;

    let results = results().await?;
    assert_eq!(
        results[0]["names"][0]["records"],
        json!({ "A": ["192.0.2.10"], "CNAME": ["web.example.net"] })
    );
    assert!(results[0]["names"][1]["failure"].is_string());
    assert_eq!(
        results[0]["mail_servers_and_nameservers"],
        json!({ "mail.example.org": ["10.0.0.25", "198.51.100.25"] })
    );
    assert_eq!(
        results[0]["addresses_registered_to"],
        json!({ "198.51.100.25": "CONTOH-MAIL" })
    );

    let visits = &results[1]["visits"];
    assert_eq!(visits[0]["status"], 503);
    assert_eq!(visits[0]["address"], "https://www.example.com/");
    assert_eq!(
        visits[0]["headers"],
        json!({ "server": "nginx", "x-powered-by": "PHP/8.4" })
    );
    assert_eq!(visits[0]["cookies"], json!(["laravel_session"]));
    assert_eq!(visits[0]["title"], "Toko Contoh");
    assert_eq!(visits[0]["generator"], "Contoh 1.0");
    assert_eq!(visits[0]["files"], json!(["/build/app.css", "/build/app.js"]));
    assert!(visits[1]["failure"].is_string());
    assert!(visits[2]["failure"].is_string());
    assert_eq!(results[2]["layer8_has_internet"], true);

    Ok(())
}

#[laravel::test]
async fn linked_accounts_are_read_again_before_the_answer(app: Application) -> laravel::Result<()> {
    let chatter = chatter(&app).await?;
    let token = laravel::crypt::encrypt_string("some-token")?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare kantor",
        token
    })
    .await?;
    let page =
        |result: Value| json!({ "success": true, "result": result, "result_info": { "page": 1, "total_pages": 1 } });
    let _internet = client::fake()
        .with(
            "api.cloudflare.com/client/v4/zones?*",
            page(json!([{
                "id": "zone-1",
                "name": "example.com",
                "type": "full",
                "status": "active",
                "name_servers": ["amy.ns.cloudflare.com", "bob.ns.cloudflare.com"],
            }])),
        )
        .with(
            "api.cloudflare.com/client/v4/zones/zone-1/dns_records*",
            page(json!([])),
        );
    let _fake = Assistant::fake()
        .script([
            Reply::call("find_items", json!({ "item_type": "domain", "text": "example.com" })),
            Reply::call("read_accounts_and_servers", json!({})),
            Reply::call("find_items", json!({ "item_type": "domain", "text": "example.com" })),
            Reply::text("Sudah terbaca."),
        ])
        .prevent_stray_prompts();

    let id = chatter.start("cek ulang akun saya").await;
    chatter.say(&id, "cek ulang akun saya", None).await;

    let results = results().await?;
    assert_eq!(results[0]["total"], 0);
    assert_eq!(results[1]["accounts"][0]["name"], "Cloudflare kantor");
    assert_eq!(results[1]["accounts"][0]["failure"], Value::Null);
    assert!(results[1]["accounts"][0]["read_at"].is_string());
    assert!(results[1]["corrected"].to_string().contains("example.com"));
    assert_eq!(results[2]["items"][0]["name"], "example.com");

    Ok(())
}

#[laravel::test]
async fn only_admins_hear_from_the_ai_about_storages(app: Application) -> laravel::Result<()> {
    let at = |time: &str| time.parse::<laravel::time::Timestamp>().expect("a time");
    create!(BackupDestination {
        name: "NAS kantor",
        kind: DestinationKind::Sftp,
        config: "",
        checked_at: at("2026-12-26T05:00:00Z"),
        failure: "connection refused",
        failing_since: at("2026-12-26T02:00:00Z"),
    })
    .await?;
    let connection = linked().await?;

    for (user, count) in [
        (User::factory().create().await?, 1),
        (User::factory().viewer().create().await?, 0),
    ] {
        let chatter = Chatter {
            app: &app,
            user,
            connection: AiConnection::find_or_fail(connection.id).await?,
        };
        let _fake = Assistant::fake().script([
            Reply::calls(vec![call("list_problems", json!({}))]),
            Reply::text("Aman."),
        ]);
        let id = chatter.start("ada masalah?").await;
        chatter.say(&id, "ada masalah?", None).await;

        let results = results().await?;
        let storages = results.last().expect("the problems were listed")["admin_problems"].clone();
        assert_eq!(storages.as_array().map(Vec::len), Some(count), "{storages}");
    }

    Ok(())
}
