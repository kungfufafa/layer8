use app::actions::{check_monitors, send_alerts};
use app::graph::{Graph, ProblemCode, Severity};
use app::models::{
    BackupDestination, BackupPlan, BackupSource, ComputeCategory, ComputeNode, DataStore, DestinationKind, DnsRecord,
    Engine, Frequency, Monitor, MonitorHour, MonitorStatus, NotificationChannel, Outage, ServerConnection, Subdomain,
    User,
};
use app::sources::Place;
use laravel::http::client::{self, HttpFake, Request, failed_connection};
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;
use tokio::net::TcpListener;

const TOKEN: &str = "123456:very-secret";
const TELEGRAM: &str = "api.telegram.org/*";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

async fn site(hostname: &str, address: &str) -> laravel::Result<Subdomain> {
    let subdomain = create!(Subdomain { hostname }).await?;
    create!(DnsRecord {
        subdomain_id: subdomain.id,
        record_type: "A",
        target: address,
    })
    .await?;

    Ok(subdomain)
}

fn channel() -> Value {
    json!({ "name": "Grup infra", "token": TOKEN, "chat_id": "-100200", "is_silent": false, "timezone": "Asia/Jakarta",
        "down_message": "MATI <b>{nama}</b> {alasan} {jam}\n{daftar}", "up_message": "NYALA {nama} setelah {lama}",
        "certificate_message": "SSL {nama} {alasan}", "problem_message": "MASALAH {nama} {alasan}" })
}

/// Adds a channel, of which Telegram knows the chat.
async fn add_channel(app: &Application, user: &User) -> laravel::Result<NotificationChannel> {
    let _http = client::fake().with(TELEGRAM, chat());
    app.post("/notification-channels")
        .json(channel())
        .acting_as(user)
        .await
        .assert_valid(&[]);

    NotificationChannel::query().first_or_fail().await
}

fn chat() -> Value {
    json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } })
}

fn refusal(status: u16, description: &str) -> client::FakeResponse {
    client::response()
        .status(status)
        .json(json!({ "ok": false, "error_code": status, "description": description }))
}

/// Every site works, and Telegram delivers everything, unless a test says otherwise.
fn internet() -> HttpFake {
    client::fake().with(TELEGRAM, json!({ "ok": true, "result": {} }))
}

/// The messages that were sent to Telegram.
fn messages(http: &HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Checks everything once a minute, like the schedule does.
async fn watch(app: &Application, minutes: usize) -> laravel::Result<()> {
    for _ in 0..minutes {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(1.minutes());
    }

    Ok(())
}

async fn monitor(subdomain: &Subdomain) -> laravel::Result<Monitor> {
    Monitor::query()
        .filter(Monitor::subdomain_id.eq(subdomain.id))
        .first_or_fail()
        .await
}

#[laravel::test]
async fn sites_are_down_after_three_failures_in_a_row(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let shop = site("shop.example.com", "192.0.2.10").await?;
    add_channel(&app, &user).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));

    {
        let http = internet().with("shop.example.com", 200);
        watch(&app, 1).await?;
        assert_eq!(monitor(&shop).await?.status, MonitorStatus::Up);
        assert!(messages(&http).is_empty());
    }

    {
        let http = internet().with("shop.example.com", 502);
        watch(&app, 2).await?;
        assert_eq!(monitor(&shop).await?.status, MonitorStatus::Up);
        assert!(messages(&http).is_empty());

        watch(&app, 3).await?;
        let monitor = monitor(&shop).await?;
        assert_eq!(monitor.status, MonitorStatus::Down);
        assert_eq!(monitor.changed_at, Some(at("2026-12-24T03:01:00Z")));
        assert_eq!(
            messages(&http),
            ["MATI <b>shop.example.com</b> Aplikasi di belakangnya tidak menjawab (502). 24/12/2026 10.01"]
        );

        let graph = Graph::load().await?;
        let problems = graph.problems(&graph.paths());
        assert!(problems.iter().any(|problem| problem.code == ProblemCode::NotAnswering));
    }

    let http = internet().with("shop.example.com", 200);
    watch(&app, 2).await?;
    assert_eq!(messages(&http), ["NYALA shop.example.com setelah 5 menit"]);

    let outage = Outage::query().first_or_fail().await?;
    assert_eq!(outage.ended_at, Some(at("2026-12-24T03:06:00Z")));
    let hour = MonitorHour::query().first_or_fail().await?;
    assert_eq!((hour.checks, hour.failures), (8, 5));

    Ok(())
}

#[laravel::test]
async fn a_server_that_goes_down_is_one_message(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    site("shop.example.com", "192.0.2.10").await?;
    site("blog.example.com", "192.0.2.10").await?;
    site("other.example.com", "192.0.2.20").await?;
    add_channel(&app, &user).await?;

    {
        let _http = internet();
        watch(&app, 1).await?;
    }

    // The second one fails a minute later...
    {
        let _http = internet().with("shop.example.com", failed_connection());
        watch(&app, 1).await?;
    }

    {
        let http = internet()
            .with("shop.example.com", failed_connection())
            .with("blog.example.com", failed_connection());
        watch(&app, 3).await?;
        let sent = messages(&http);
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].starts_with("MATI <b>192.0.2.10 dan semua isinya (2)</b> Tidak bisa dihubungi."),
            "{}",
            sent[0]
        );
        assert!(sent[0].contains("• shop.example.com"));
        assert!(sent[0].contains("• blog.example.com"));
    }

    {
        let http = internet();
        watch(&app, 1).await?;
        assert_eq!(
            messages(&http),
            ["NYALA 192.0.2.10 dan semua isinya (2) setelah 4 menit"]
        );
    }

    // Something else on the server keeps working this time...
    site("docs.example.com", "192.0.2.10").await?;

    {
        let _http = internet();
        watch(&app, 1).await?;
    }

    {
        let http = internet()
            .with("shop.example.com", failed_connection())
            .with("blog.example.com", failed_connection());
        watch(&app, 3).await?;
        let sent = messages(&http);
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].starts_with("MATI <b>2 layanan di 192.0.2.10</b>"),
            "{}",
            sent[0]
        );
    }

    let http = internet();
    watch(&app, 1).await?;
    assert_eq!(messages(&http), ["NYALA 2 layanan di 192.0.2.10 setelah 3 menit"]);

    Ok(())
}

#[laravel::test]
async fn what_never_worked_is_not_down(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mail = site("mail.example.com", "192.0.2.10").await?;
    let plain = site("plain.example.com", "192.0.2.10").await?;
    let api = site("api.example.com", "192.0.2.10").await?;
    site("*.example.com", "192.0.2.10").await?;
    create!(Subdomain {
        hostname: "without-dns.example.com"
    })
    .await?;
    add_channel(&app, &user).await?;

    let http = internet()
        .with("mail.example.com", failed_connection())
        .with("https://plain.example.com", failed_connection())
        .with("api.example.com", 404);
    watch(&app, 5).await?;

    assert_eq!(Monitor::query().count().await?, 3);
    assert_eq!(monitor(&mail).await?.status, MonitorStatus::Pending);
    assert_eq!(monitor(&plain).await?.status, MonitorStatus::Up);
    assert_eq!(monitor(&api).await?.status, MonitorStatus::Up);
    assert!(messages(&http).is_empty());

    Ok(())
}

#[laravel::test]
async fn a_page_that_is_suddenly_gone_is_down(app: Application) -> laravel::Result<()> {
    let shop = site("shop.example.com", "192.0.2.10").await?;

    for (status, minutes, expected) in [
        (404, 1, MonitorStatus::Up),
        (200, 1, MonitorStatus::Up),
        (401, 3, MonitorStatus::Up),
        (404, 3, MonitorStatus::Down),
    ] {
        let _http = client::fake().with("shop.example.com", status);
        watch(&app, minutes).await?;
        assert_eq!(monitor(&shop).await?.status, expected, "after {status}");
    }

    Ok(())
}

#[laravel::test]
async fn nothing_is_down_while_this_computer_is_offline_or_was_asleep(app: Application) -> laravel::Result<()> {
    let shop = site("shop.example.com", "192.0.2.10").await?;

    {
        let _http = client::fake();
        watch(&app, 1).await?;
    }

    {
        let _http = client::fake().with("*", failed_connection());
        watch(&app, 5).await?;
        let monitor = monitor(&shop).await?;
        assert_eq!((monitor.status, monitor.failing_since), (MonitorStatus::Up, None));
    }

    let _http = client::fake().with("shop.example.com", failed_connection());
    watch(&app, 1).await?;
    app.travel(8.hours());
    watch(&app, 2).await?;
    assert_eq!(monitor(&shop).await?.status, MonitorStatus::Up);
    watch(&app, 1).await?;
    assert_eq!(monitor(&shop).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn servers_and_databases_are_checked_without_a_domain(app: Application) -> laravel::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "127.0.0.1",
        port: listener.local_addr()?.port(),
        username: "root",
        host_key: "",
    })
    .await?;
    let store = create!(DataStore {
        name: "postgresql",
        kind: "postgresql"
    })
    .await?;
    let destination = create!(BackupDestination {
        name: "R2",
        kind: DestinationKind::S3,
        config: "",
    })
    .await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: Some("db".to_owned()),
    });
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: destination.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let _http = client::fake();
    let statuses = async || Monitor::query().order_by(Monitor::id).pluck(Monitor::status).await;

    {
        let _ssh = process::fake().with("ssh *", "up\n").prevent_stray_processes();
        watch(&app, 1).await?;
        assert_eq!(statuses().await?, [MonitorStatus::Up, MonitorStatus::Up]);
    }

    {
        let _ssh = process::fake().with("ssh *", "down\n").prevent_stray_processes();
        watch(&app, 3).await?;
        assert_eq!(statuses().await?, [MonitorStatus::Up, MonitorStatus::Down]);
    }

    drop(listener);
    let _ssh = process::fake().with("ssh *", "up\n").prevent_stray_processes();
    watch(&app, 3).await?;
    assert_eq!(statuses().await?, [MonitorStatus::Down, MonitorStatus::Up]);

    Ok(())
}

#[laravel::test]
async fn people_are_warned_once_about_a_certificate(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let shop = site("shop.example.com", "192.0.2.10").await?;
    add_channel(&app, &user).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let http = internet();
    watch(&app, 1).await?;
    assert!(messages(&http).is_empty());

    let mut monitor = monitor(&shop).await?;
    update!(monitor {
        certificate_expires_at: at("2027-01-05T03:30:00Z")
    })
    .await?;
    watch(&app, 3).await?;
    assert_eq!(
        messages(&http),
        ["SSL shop.example.com Habis 05/01/2027 10.30, 12 hari lagi."]
    );

    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    let problem = problems
        .iter()
        .find(|problem| problem.code == ProblemCode::CertificateExpiring);
    assert_eq!(problem.map(|problem| problem.severity), Some(Severity::Warning));

    Ok(())
}

#[laravel::test]
async fn a_channel_is_tried_before_it_is_kept(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (answer, field) in [
        (refusal(401, "Unauthorized"), "token"),
        (refusal(400, "Bad Request: chat not found"), "chat_id"),
        (refusal(403, "Forbidden: bot was kicked from the group chat"), "chat_id"),
    ] {
        let _http = client::fake().with(TELEGRAM, answer);
        app.post("/notification-channels")
            .json(channel())
            .acting_as(&user)
            .await
            .assert_invalid(&[field]);
    }

    assert_eq!(NotificationChannel::query().count().await?, 0);
    let channel = add_channel(&app, &user).await?;
    assert_eq!(channel.chat_name, "Infra");
    assert_ne!(channel.token, TOKEN);

    let page = app.get("/monitors").acting_as(&user).await;
    page.assert_ok().assert_dont_see("very-secret");

    Ok(())
}

#[laravel::test]
async fn a_token_and_messages_can_be_changed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let known = add_channel(&app, &user).await?;
    let path = format!("/notification-channels/{}", known.id);
    let mut input = channel();

    {
        let http = client::fake();
        input["token"] = json!(null);
        input["down_message"] = json!("Waduh, {nama}!");
        app.put(path.clone())
            .json(input.clone())
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        http.assert_nothing_sent();
    }

    {
        let http = client::fake().with(TELEGRAM, chat());
        input["token"] = json!("654321:other-secret");
        app.put(path).json(input).acting_as(&user).await.assert_valid(&[]);
        http.assert_sent(|request: &Request| request.url().contains("/bot654321:other-secret/getChat"));
    }

    let changed = NotificationChannel::find_or_fail(known.id).await?;
    assert_eq!(changed.down_message, "Waduh, {nama}!");
    assert_eq!(changed.chat()?.token, "654321:other-secret");

    Ok(())
}

#[laravel::test]
async fn messages_can_be_tried_out_and_chats_found(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let known = add_channel(&app, &user).await?;
    let message = json!({ "kind": "down", "message": "<b>{nama}</b> {server} {lain}", "notification_channel_id": known.id,
        "chat_id": "-100200", "topic_id": 7, "is_silent": true, "timezone": "Asia/Jakarta" });

    {
        let http = client::fake().with(TELEGRAM, json!({ "ok": true, "result": {} }));
        app.post("/telegram-messages")
            .json(message.clone())
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        http.assert_sent(|request: &Request| {
            let data = request.data();

            request.url().contains(TOKEN)
                && data["text"] == "Ini cuma tes.\n\n<b>server-1 dan semua isinya (2)</b> server-1 {lain}"
                && data["message_thread_id"] == 7
                && data["disable_notification"] == true
        });
    }

    {
        let _http = client::fake().with(
            TELEGRAM,
            refusal(400, "Bad Request: can't parse entities: unclosed tag"),
        );
        app.post("/telegram-messages")
            .json(message)
            .acting_as(&user)
            .await
            .assert_invalid(&["message"]);
    }

    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": [
            { "update_id": 1, "message": { "chat": { "id": 55, "first_name": "Sam" } } },
            { "update_id": 2, "message": { "chat": { "id": -100200, "title": "Infra" }, "message_thread_id": 7, "is_topic_message": true } },
            { "update_id": 3, "message": { "chat": { "id": 55, "first_name": "Sam" } } },
        ] }),
    );
    app.post("/telegram-chats")
        .json(json!({ "token": TOKEN }))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json(json!([
            { "id": 55, "name": "Sam", "topic_id": null },
            { "id": -100200, "name": "Infra", "topic_id": 7 },
        ]));

    Ok(())
}

#[laravel::test]
async fn a_message_that_did_not_arrive_is_sent_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    site("a-b.example.com", "192.0.2.10").await?;
    add_channel(&app, &user).await?;

    {
        let _http = client::fake();
        watch(&app, 1).await?;
    }

    {
        let _http = client::fake()
            .with("a-b.example.com", 500)
            .with(TELEGRAM, refusal(401, "Unauthorized"));
        watch(&app, 3).await?;
        let channel = NotificationChannel::query().first_or_fail().await?;
        assert!(channel.failure.is_some());
    }

    // A message with broken markup is still sent, only without it...
    let http = client::fake()
        .with("a-b.example.com", 500)
        .with(TELEGRAM, |request: &Request| {
            if request.data()["parse_mode"] == "HTML" {
                refusal(400, "Bad Request: can't parse entities: unclosed tag")
            } else {
                client::response().json(json!({ "ok": true, "result": {} }))
            }
        });
    watch(&app, 2).await?;
    assert_eq!(messages(&http).len(), 2);
    let channel = NotificationChannel::query().first_or_fail().await?;
    assert_eq!(channel.failure, None);

    Ok(())
}

#[laravel::test]
async fn addresses_can_be_watched_and_paused(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));

    for (address, message) in [
        ("", "Alamat wajib diisi."),
        ("ftp://files.example.com", "Isi alamat seperti"),
        ("no spaces here", "Isi alamat seperti"),
        ("localhost", "Isi alamat seperti"),
    ] {
        app.post("/monitors")
            .json(json!({ "name": "Apa saja", "address": address }))
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[("address", message)]);
    }

    app.post("/monitors")
        .json(json!({ "name": "API", "address": "https://api.example.com/health" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let monitor = Monitor::query().first_or_fail().await?;
    let path = format!("/monitors/{}", monitor.id);

    {
        let http = client::fake();
        watch(&app, 1).await?;
        http.assert_sent(|request: &Request| request.url() == "https://api.example.com/health");
    }

    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("Monitors/Index")
        .has_count("monitors", 1)
        .has_count("monitors.0.hours", 24)
        .has_count("monitors.0.days", 30)
        .equals("monitors.0.hours.23.checks", 1)
        .equals("monitors.0.hours.22", Value::Null)
        .equals("monitors.0.status", "up");

    app.post(format!("{path}/pause"))
        .acting_as(&user)
        .await
        .assert_redirect();

    {
        let http = client::fake();
        watch(&app, 1).await?;
        http.assert_nothing_sent();
    }

    app.delete(format!("{path}/pause"))
        .acting_as(&user)
        .await
        .assert_redirect();
    app.put(path.clone())
        .json(json!({ "name": "Database", "address": "192.0.2.10:5432" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.status, MonitorStatus::Pending);
    assert_eq!(MonitorHour::query().count().await?, 0);

    app.delete(path).acting_as(&user).await.assert_redirect();
    assert_eq!(Monitor::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn what_is_in_the_inventory_can_be_checked_elsewhere_but_not_removed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let shop = site("shop.example.com", "192.0.2.10").await?;

    {
        let _http = client::fake();
        watch(&app, 1).await?;
    }

    let path = format!("/monitors/{}", monitor(&shop).await?.id);
    app.delete(path.clone()).acting_as(&user).await.assert_not_found();
    app.put(path.clone())
        .json(json!({ "address": "https://shop.example.com/up" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    {
        let http = client::fake();
        watch(&app, 1).await?;
        http.assert_sent(|request: &Request| request.url() == "https://shop.example.com/up");
    }

    app.put(path)
        .json(json!({ "address": null }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(monitor(&shop).await?.address, None);

    Ok(())
}
