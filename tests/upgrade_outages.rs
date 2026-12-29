use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use app::actions::{check_monitors, hand_out_due, relate, send_alerts};
use app::models::{
    AlertSending, Client, ComputeCategory, ComputeNode, DnsRecord, Domain, Monitor, NotificationChannel, Outage,
    Project, RelationType, Subdomain, User,
};
use laravel::db::{self, col};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const MARK_DOWNS: &str = "2026_12_27_130000_mark_downs_from_before_sendings";
const CREATE_SENDINGS: &str = "2026_12_27_130001_create_alert_sendings_table";
const REMEMBER_DOWNS: &str = "2026_12_27_130005_remember_downs_from_before_sendings";
const TELEGRAM: &str = "api.telegram.org/*";
const SHOP: &str = "shop.example.com";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn now() -> Timestamp {
    laravel::now().timestamp()
}

fn app_for_down_before() -> Application {
    app::testing::on_own_database("upgrade_down_before", env!("CARGO_TARGET_TMPDIR"))
}

fn app_for_flap() -> Application {
    app::testing::on_own_database("upgrade_outage_flap", env!("CARGO_TARGET_TMPDIR"))
}

fn app_for_resolved() -> Application {
    app::testing::on_own_database("upgrade_resolved_outage", env!("CARGO_TARGET_TMPDIR"))
}

fn app_for_open() -> Application {
    app::testing::on_own_database("upgrade_open_outage", env!("CARGO_TARGET_TMPDIR"))
}

fn app_for_cleanup() -> Application {
    app::testing::on_own_database("upgrade_outage_cleanup", env!("CARGO_TARGET_TMPDIR"))
}

fn app_for_window() -> Application {
    app::testing::on_own_database("upgrade_outage_window", env!("CARGO_TARGET_TMPDIR"))
}

async fn upgrade_from_main(app: &Application) -> laravel::Result<()> {
    rerun(app, &[MARK_DOWNS, REMEMBER_DOWNS]).await
}

async fn upgrade_from_before_sendings(app: &Application) -> laravel::Result<()> {
    db::default_connection()?.schema().drop("alert_sendings").await?;
    rerun(app, &[MARK_DOWNS, CREATE_SENDINGS, REMEMBER_DOWNS]).await?;
    rerun(app, &[MARK_DOWNS, REMEMBER_DOWNS]).await
}

async fn rerun(app: &Application, migrations: &[&str]) -> laravel::Result<()> {
    db::table("migrations")
        .filter(col("migration").is_in(migrations.to_vec()))
        .delete()
        .await?;
    app.command("migrate").await.assert_successful();

    Ok(())
}

async fn add_telegram(app: &Application, admin: &User) -> laravel::Result<NotificationChannel> {
    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
    );
    app.post("/notification-channels")
        .json(
            json!({ "name": "Grup infra", "token": "123456:very-secret", "chat_id": "-100200", "is_silent": false,
            "timezone": "Asia/Jakarta", "down_message": "MATI {nama}", "up_message": "NYALA {nama}",
            "certificate_message": "SSL {nama}", "problem_message": "MASALAH {nama}" }),
        )
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query().first_or_fail().await
}

async fn shop() -> laravel::Result<Subdomain> {
    let subdomain = create!(Subdomain { hostname: SHOP }).await?;
    create!(DnsRecord {
        subdomain_id: subdomain.id,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    Ok(subdomain)
}

async fn run_shop(app: &Application, steps: usize, site: u16) -> laravel::Result<Vec<String>> {
    let http = client::fake()
        .with(SHOP, site)
        .with(TELEGRAM, json!({ "ok": true, "result": {} }));
    for _ in 0..steps {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(1.minutes());
    }

    Ok(http
        .sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect())
}

type WebhookEvent = (String, Vec<String>);

#[derive(Clone)]
struct Inbox {
    name: &'static str,
    status: Arc<AtomicU16>,
    heard: Arc<Mutex<Vec<WebhookEvent>>>,
}

impl Inbox {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            status: Arc::new(AtomicU16::new(200)),
            heard: Arc::default(),
        }
    }

    fn url(&self) -> String {
        format!("https://{}.example.test/hook", self.name)
    }

    fn heard(&self) -> Vec<WebhookEvent> {
        self.heard.lock().expect("webhook events").clone()
    }

    fn answer(&self, request: &Request) -> u16 {
        let status = self.status.load(Ordering::SeqCst);
        if status == 200 {
            let body: Value = request.json().expect("webhook JSON");
            let event = body["event"].as_str().expect("event").to_owned();
            let items = body["items"]
                .as_array()
                .expect("alert items")
                .iter()
                .map(|item| item["subject"].as_str().expect("item subject").to_owned())
                .collect();
            self.heard.lock().expect("webhook events").push((event, items));
        }
        status
    }
}

struct Side {
    project: Project,
    server: ComputeNode,
}

async fn side() -> laravel::Result<Side> {
    let client = create!(Client { name: "Toko Maju" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Toko Maju Web"
    })
    .await?;
    let server = create!(ComputeNode {
        name: "vps-toko-maju",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "192.0.2.10" }),
    })
    .await?;
    relate(&server, RelationType::BelongsToProject, &project).await?;

    Ok(Side { project, server })
}

async fn site_of(side: &Side, hostname: &str) -> laravel::Result<Subdomain> {
    let domain = match Domain::query().filter(Domain::name.eq("toko.example")).first().await? {
        Some(domain) => domain,
        None => {
            let made = create!(Domain { name: "toko.example" }).await?;
            relate(&made, RelationType::BelongsToProject, &side.project).await?;
            made
        }
    };
    let subdomain = create!(Subdomain {
        hostname,
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    Ok(subdomain)
}

async fn add_webhook(app: &Application, admin: &User, name: &str, url: &str) -> laravel::Result<NotificationChannel> {
    app.post("/notification-channels")
        .json(json!({ "name": name, "kind": "webhook", "timezone": "Asia/Jakarta", "url": url }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query()
        .filter(NotificationChannel::name.eq(name))
        .first_or_fail()
        .await
}

async fn mute_server(app: &Application, admin: &User, server: &ComputeNode) -> laravel::Result<()> {
    app.post("/maintenance-windows")
        .json(json!({
            "reason": "Ganti disk",
            "compute_node_id": server.id,
            "ends_at": now() + 2.hours(),
        }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    Ok(())
}

async fn tick(app: &Application, sites: &[(&str, u16)], inboxes: &[&Inbox], minutes: usize) -> laravel::Result<()> {
    let mut http = client::fake();
    for (host, status) in sites {
        http = http.with(host, *status);
    }
    for inbox in inboxes {
        let inbox = (*inbox).clone();
        http = http.with(&inbox.url(), move |request: &Request| inbox.answer(request));
    }
    let _http = http;
    for _ in 0..minutes {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(1.minutes());
    }

    Ok(())
}

async fn ended_outage(monitor_id: u64, days_ago: i64) -> laravel::Result<()> {
    create!(Outage {
        monitor_id,
        reason: "502 Bad Gateway",
        started_at: now() - (days_ago * 24).hours(),
        ended_at: Some(now() - (days_ago * 24).hours() + 10.minutes()),
        is_announced: true,
        is_end_announced: true,
    })
    .await?;

    Ok(())
}

async fn leave_open_outage_without_sendings(app: &Application) -> laravel::Result<()> {
    shop().await?;
    add_telegram(app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run_shop(app, 1, 200).await?;
    assert_eq!(run_shop(app, 5, 502).await?, ["MATI shop.example.com"]);
    upgrade_from_before_sendings(app).await
}

#[laravel::test(app = app_for_down_before)]
async fn a_site_down_before_the_upgrade_is_told_up_after_it(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    leave_open_outage_without_sendings(&app).await?;

    let heard = run_shop(&app, 3, 200).await?;

    assert_eq!(heard, ["NYALA shop.example.com"]);
    Ok(())
}

#[laravel::test(app = app_for_flap)]
async fn a_pre_upgrade_outage_that_flaps_in_a_window_still_hears_up(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    shop().await?;
    add_telegram(&app, &admin).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run_shop(&app, 1, 200).await?;
    run_shop(&app, 5, 502).await?;
    upgrade_from_before_sendings(&app).await?;
    app.post("/maintenance-windows")
        .json(json!({ "reason": "Ganti disk", "everything": true, "ends_at": now() + 2.hours() }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    run_shop(&app, 3, 200).await?;
    run_shop(&app, 4, 502).await?;
    run_shop(&app, 3, 200).await?;
    app.travel(2.hours());
    let heard = run_shop(&app, 3, 200).await?;

    assert_eq!(heard, ["NYALA shop.example.com"]);
    Ok(())
}

#[laravel::test(app = app_for_resolved)]
async fn after_upgrade_a_resolved_outage_does_not_break_ordinary_alerting(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let toko = side().await?;
    let site1 = site_of(&toko, "satu.toko.example").await?;
    let site2 = site_of(&toko, "dua.toko.example").await?;
    let lama = Inbox::new("lama");
    let baru = Inbox::new("baru");
    let gagal = Inbox::new("gagal");
    let jeda = Inbox::new("jeda");
    add_webhook(&app, &admin, "lama", &lama.url()).await?;
    add_webhook(&app, &admin, "gagal", &gagal.url()).await?;
    let paused = add_webhook(&app, &admin, "jeda", &jeda.url()).await?;
    tick(
        &app,
        &[("satu.toko.example", 200), ("dua.toko.example", 200)],
        &[&lama, &gagal, &jeda],
        1,
    )
    .await?;
    let monitor = Monitor::query()
        .filter(Monitor::subdomain_id.eq(site1.id))
        .first_or_fail()
        .await?;
    ended_outage(monitor.id, 14).await?;
    upgrade_from_main(&app).await?;

    app.post(format!("/notification-channels/{}/pause", paused.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    gagal.status.store(502, Ordering::SeqCst);
    tick(
        &app,
        &[("satu.toko.example", 502), ("dua.toko.example", 200)],
        &[&lama, &gagal, &jeda],
        4,
    )
    .await?;
    add_webhook(&app, &admin, "baru", &baru.url()).await?;
    tick(
        &app,
        &[("satu.toko.example", 502), ("dua.toko.example", 502)],
        &[&lama, &baru, &gagal, &jeda],
        4,
    )
    .await?;
    tick(
        &app,
        &[("satu.toko.example", 200), ("dua.toko.example", 200)],
        &[&lama, &baru, &gagal, &jeda],
        3,
    )
    .await?;
    gagal.status.store(200, Ordering::SeqCst);
    tick(
        &app,
        &[("satu.toko.example", 200), ("dua.toko.example", 200)],
        &[&lama, &baru, &gagal, &jeda],
        3,
    )
    .await?;
    app.delete(format!("/notification-channels/{}/pause", paused.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    tick(
        &app,
        &[("satu.toko.example", 200), ("dua.toko.example", 200)],
        &[&lama, &baru, &gagal, &jeda],
        4,
    )
    .await?;

    let key1 = format!("subdomain:{}", site1.id);
    let key2 = format!("subdomain:{}", site2.id);
    let baru_heard = baru.heard();
    assert_eq!(
        baru_heard,
        [("down".to_owned(), vec![key2.clone()]), ("up".to_owned(), vec![key2])]
    );
    assert!(
        lama.heard()
            .iter()
            .any(|(event, items)| event == "up" && items.contains(&key1))
    );
    assert!(gagal.heard().is_empty(), "{:?}", gagal.heard());
    assert!(jeda.heard().is_empty(), "{:?}", jeda.heard());
    Ok(())
}

#[laravel::test(app = app_for_open)]
async fn after_upgrade_an_open_outage_recovers_only_to_channels_that_heard_down(
    app: Application,
) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let toko = side().await?;
    site_of(&toko, "shop.toko.example").await?;
    let aktif = Inbox::new("aktif");
    let paused_rx = Inbox::new("paused-rx");
    let baru = Inbox::new("baru");
    let gagal = Inbox::new("gagal");
    let lama = Inbox::new("lama");
    let ganti = Inbox::new("ganti");
    add_webhook(&app, &admin, "aktif-main", &aktif.url()).await?;
    let paused = add_webhook(&app, &admin, "paused-main", &paused_rx.url()).await?;
    add_webhook(&app, &admin, "failing-main", &gagal.url()).await?;
    let old = add_webhook(&app, &admin, "akan-diganti", &lama.url()).await?;
    app.post(format!("/notification-channels/{}/pause", paused.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    gagal.status.store(502, Ordering::SeqCst);
    tick(
        &app,
        &[("shop.toko.example", 200)],
        &[&aktif, &paused_rx, &gagal, &lama],
        1,
    )
    .await?;
    tick(
        &app,
        &[("shop.toko.example", 502)],
        &[&aktif, &paused_rx, &gagal, &lama],
        4,
    )
    .await?;
    AlertSending::query()
        .filter(AlertSending::notification_channel_id.eq(paused.id))
        .delete()
        .await?;
    for mut sending in AlertSending::query().get().await? {
        let subjects: Vec<String> = sending
            .subjects
            .iter()
            .filter(|subject| !subject.starts_with("item:"))
            .cloned()
            .collect();
        laravel::model::update!(sending { subjects: subjects }).await?;
    }
    upgrade_from_main(&app).await?;

    add_webhook(&app, &admin, "baru-sesudah-upgrade", &baru.url()).await?;
    app.delete(format!("/notification-channels/{}", old.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    add_webhook(&app, &admin, "pengganti", &ganti.url()).await?;
    app.delete(format!("/notification-channels/{}/pause", paused.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    gagal.status.store(200, Ordering::SeqCst);
    tick(
        &app,
        &[("shop.toko.example", 200)],
        &[&aktif, &paused_rx, &baru, &gagal, &ganti],
        3,
    )
    .await?;

    assert_eq!(
        aktif
            .heard()
            .iter()
            .map(|(event, _)| event.as_str())
            .collect::<Vec<_>>(),
        ["down", "up"],
    );
    assert!(paused_rx.heard().is_empty(), "{:?}", paused_rx.heard());
    assert!(baru.heard().is_empty(), "{:?}", baru.heard());
    assert!(gagal.heard().is_empty(), "{:?}", gagal.heard());
    assert!(ganti.heard().is_empty(), "{:?}", ganti.heard());
    Ok(())
}

fn app_for_forgotten_down() -> Application {
    app::testing::on_own_database("upgrade_forgotten_down", env!("CARGO_TARGET_TMPDIR"))
}

#[laravel::test(app = app_for_forgotten_down)]
async fn an_open_outage_from_main_with_no_sendings_does_not_alert_a_new_channel(
    app: Application,
) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run_shop(&app, 1, 200).await?;
    assert_eq!(run_shop(&app, 5, 502).await?, ["MATI shop.example.com"]);
    NotificationChannel::query().delete().await?;
    add_telegram(&app, &admin).await?;
    upgrade_from_main(&app).await?;

    assert!(run_shop(&app, 3, 200).await?.is_empty());
    Ok(())
}

#[laravel::test(app = app_for_cleanup)]
async fn after_upgrade_cleanup_does_not_change_what_a_channel_hears(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let toko = side().await?;
    site_of(&toko, "shop.toko.example").await?;
    let inbox = Inbox::new("inbox");
    add_webhook(&app, &admin, "saluran", &inbox.url()).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 1).await?;
    let monitor = Monitor::query().first_or_fail().await?;
    ended_outage(monitor.id, 10).await?;
    upgrade_from_main(&app).await?;

    tick(&app, &[("shop.toko.example", 502)], &[&inbox], 4).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;
    assert_eq!(inbox.heard().len(), 2, "{:?}", inbox.heard());

    mute_server(&app, &admin, &toko.server).await?;
    tick(&app, &[("shop.toko.example", 502)], &[&inbox], 4).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;
    app.travel(2.hours());
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;
    assert_eq!(inbox.heard().len(), 2, "{:?}", inbox.heard());

    app.travel((32 * 24).hours());
    hand_out_due().await?;
    assert_eq!(AlertSending::query().count().await?, 0);
    mute_server(&app, &admin, &toko.server).await?;
    tick(&app, &[("shop.toko.example", 502)], &[&inbox], 4).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;
    app.travel(2.hours());
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;

    assert_eq!(inbox.heard().len(), 2, "{:?}", inbox.heard());
    Ok(())
}

#[laravel::test(app = app_for_window)]
async fn after_upgrade_a_resolved_outage_does_not_cause_up_after_a_window(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let toko = side().await?;
    let shop = site_of(&toko, "shop.toko.example").await?;
    let inbox = Inbox::new("inbox");
    add_webhook(&app, &admin, "saluran", &inbox.url()).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 1).await?;
    let monitor = Monitor::query()
        .filter(Monitor::subdomain_id.eq(shop.id))
        .first_or_fail()
        .await?;
    ended_outage(monitor.id, 40).await?;
    upgrade_from_main(&app).await?;

    mute_server(&app, &admin, &toko.server).await?;
    tick(&app, &[("shop.toko.example", 502)], &[&inbox], 4).await?;
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;
    app.travel(2.hours());
    tick(&app, &[("shop.toko.example", 200)], &[&inbox], 3).await?;

    assert!(inbox.heard().is_empty(), "{:?}", inbox.heard());
    Ok(())
}
