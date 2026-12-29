use app::actions::{check_storages, send_alerts};
use app::models::{
    Announcement, Backup, BackupDestination, BackupPlan, BackupSource, BackupStatus, ComputeCategory, ComputeNode,
    DataStore, DestinationKind, DnsRecord, Engine, Frequency, Heartbeat, Hop, HopCategory, Lifecycle, LinkedAccount,
    NotificationChannel, Process, ServerConnection, ServiceKind, Source, Subdomain, Subscription, SyncFailure, User,
};
use app::sources::{Observation, ObservedEdge, ObservedTunnel, Place, TUNNEL_SUFFIX, TunnelStatus};
use laravel::db::{self, values};
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use laravel::{crypt, url};

const TOKEN: &str = "123456:very-secret";
const TELEGRAM: &str = "api.telegram.org/*";
const TUNNEL: &str = "11111111-2222-4333-8444-555555555555";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn on(date: &str) -> Date {
    date.parse().expect("the date is valid")
}

/// Adds a channel with a message of its own for problems, of which Telegram knows the chat.
async fn add_channel(app: &Application) -> laravel::Result<NotificationChannel> {
    let user = User::factory().create().await?;
    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
    );
    app.post("/notification-channels")
        .json(
            json!({ "name": "Grup infra", "token": TOKEN, "chat_id": "-100200", "is_silent": false,
            "timezone": "Asia/Jakarta", "down_message": "MATI {nama}", "up_message": "NYALA {nama}",
            "certificate_message": "SSL {nama}", "problem_message": "MASALAH {nama} | {alasan}\n{daftar}\n{link}" }),
        )
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    NotificationChannel::query().first_or_fail().await
}

fn telegram() -> HttpFake {
    client::fake().with(TELEGRAM, json!({ "ok": true, "result": {} }))
}

fn messages(http: &HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// What `send_alerts` says this time.
async fn told(app: &Application) -> laravel::Result<Vec<String>> {
    let http = telegram();
    send_alerts().await?;
    app.travel(1.minutes());

    Ok(messages(&http))
}

fn link(path: &str) -> String {
    url::to(path).to_string()
}

/// Something is told once while it lasts, again when it comes back after it was solved, and tried
/// again a minute after Telegram didn't take it.
async fn is_told_once_while_it_lasts(
    app: &Application,
    go_wrong: impl AsyncFn() -> laravel::Result<()>,
    solve: impl AsyncFn() -> laravel::Result<()>,
    message: &str,
) -> laravel::Result<()> {
    go_wrong().await?;
    {
        let _http = client::fake().with(
            TELEGRAM,
            client::response()
                .status(401)
                .json(json!({ "ok": false, "error_code": 401, "description": "Unauthorized" })),
        );
        send_alerts().await?;
        assert!(NotificationChannel::query().first_or_fail().await?.failure.is_some());
    }

    assert!(told(app).await?.is_empty());
    assert_eq!(told(app).await?, [message]);
    assert!(told(app).await?.is_empty());

    solve().await?;
    assert!(told(app).await?.is_empty());
    assert_eq!(Announcement::query().count().await?, 0);

    go_wrong().await?;
    assert_eq!(told(app).await?, [message]);

    Ok(())
}

async fn subscription(name: &str, expires_on: &str, auto_renew: Option<bool>) -> laravel::Result<Subscription> {
    create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on(expires_on),
        auto_renew,
    })
    .await
}

async fn backup_plan() -> laravel::Result<BackupPlan> {
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "db-toko",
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
        container: None,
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
    .await
}

async fn back_up(plan: &BackupPlan, failure: Option<&str>) -> laravel::Result<Backup> {
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: plan.backup_destination_id,
        status: if failure.is_some() {
            BackupStatus::Failed
        } else {
            BackupStatus::Succeeded
        },
        failure: failure.map(str::to_owned),
        started_at: laravel::now().timestamp(),
        finished_at: laravel::now().timestamp(),
    })
    .await
}

fn tunnel_reported(status: TunnelStatus) -> Observation {
    Observation {
        edge: Some(ObservedEdge {
            tunnels: vec![ObservedTunnel {
                id: TUNNEL.to_owned(),
                name: "kantor".to_owned(),
                status,
                connectors: Vec::new(),
                ingress: None,
                is_private_network: false,
            }],
            ..ObservedEdge::default()
        }),
        ..Observation::default()
    }
}

/// A site that goes through a tunnel to an office, which Cloudflare reports on.
async fn tunnel() -> laravel::Result<LinkedAccount> {
    let subdomain = create!(Subdomain {
        hostname: "kasir.example.com"
    })
    .await?;
    create!(DnsRecord {
        subdomain_id: subdomain.id,
        record_type: "CNAME",
        target: format!("{TUNNEL}{TUNNEL_SUFFIX}"),
    })
    .await?;
    create!(Hop {
        name: "kantor",
        category: HopCategory::Forwarding,
        kind: "tunnel",
        attributes: json!({ "tunnel_id": TUNNEL }),
    })
    .await?;

    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare kantor",
        token: crypt::encrypt_string("token")?,
        observation: tunnel_reported(TunnelStatus::Healthy),
    })
    .await
}

#[laravel::test]
async fn a_subscription_is_told_about_before_it_expires_and_when_it_has(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut domain = subscription("toko.example", "2027-01-10", None).await?;
    subscription("later.example", "2027-03-01", None).await?;

    let renewals = link("/renewals");
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH toko.example | Langganannya habis 10/01/2027, 17 hari lagi.\n\n{renewals}"
        )]
    );
    assert!(told(&app).await?.is_empty());

    app.travel_to(at("2027-01-03T03:00:00Z"));
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH toko.example | Langganannya habis 10/01/2027, 7 hari lagi.\n\n{renewals}"
        )]
    );
    assert!(told(&app).await?.is_empty());

    app.travel_to(at("2027-01-11T03:00:00Z"));
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH toko.example | Langganannya sudah habis sejak 10/01/2027.\n\n{renewals}"
        )]
    );
    assert!(told(&app).await?.is_empty());

    // A renewal that is still in the warning window starts over...
    update!(domain {
        expires_on: on("2027-02-01")
    })
    .await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH toko.example | Langganannya habis 01/02/2027, 21 hari lagi.\n\n{renewals}"
        )]
    );

    update!(domain {
        expires_on: on("2028-01-11")
    })
    .await?;
    assert!(told(&app).await?.is_empty());
    assert_eq!(Announcement::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_subscription_that_renews_itself_is_only_told_about_when_it_did_not(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("toko.example", "2027-01-10", Some(true)).await?;
    assert!(told(&app).await?.is_empty());

    app.travel_to(at("2027-01-08T03:00:00Z"));
    assert!(told(&app).await?.is_empty());

    app.travel_to(at("2027-01-11T03:00:00Z"));
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH toko.example | Langganannya sudah habis sejak 10/01/2027.\n\n{}",
            link("/renewals")
        )]
    );

    Ok(())
}

#[laravel::test]
async fn an_expiring_subscription_is_told_once_while_it_lasts(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let domain = subscription("toko.example", "2027-03-01", None).await?;
    let expire_on = async |date: &str| {
        let mut domain = Subscription::find_or_fail(domain.id).await?;
        update!(domain { expires_on: on(date) }).await
    };

    is_told_once_while_it_lasts(
        &app,
        async || expire_on("2027-01-01").await,
        async || expire_on("2027-03-01").await,
        &format!(
            "MASALAH toko.example | Langganannya habis 01/01/2027, 8 hari lagi.\n\n{}",
            link("/renewals")
        ),
    )
    .await
}

#[laravel::test]
async fn a_failed_backup_is_told_once_until_one_succeeds(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let plan = backup_plan().await?;
    back_up(&plan, None).await?;
    assert!(told(&app).await?.is_empty());

    is_told_once_while_it_lasts(
        &app,
        async || {
            back_up(&plan, Some("The disk is full.")).await?;
            // Failing again is the same problem...
            app.travel(1.hours());
            back_up(&plan, Some("The disk is full.")).await.map(drop)
        },
        async || back_up(&plan, None).await.map(drop),
        &format!(
            "MASALAH db-toko | Backup terakhir gagal: The disk is full.\n\n{}",
            link("/backups")
        ),
    )
    .await?;

    app.travel(1.hours());
    back_up(&plan, Some("The disk is full.")).await?;
    assert!(told(&app).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_backup_that_could_not_be_restored_is_told(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let plan = backup_plan().await?;
    let backup = back_up(&plan, None).await?;
    let test = async |failure: Option<&str>| {
        let mut backup = Backup::find_or_fail(backup.id).await?;
        update!(backup {
            tested_at: laravel::now().timestamp(),
            test_failure: failure.map(str::to_owned),
        })
        .await
    };

    is_told_once_while_it_lasts(
        &app,
        async || test(Some("The dump is empty.")).await,
        async || test(None).await,
        &format!(
            "MASALAH db-toko | Backup-nya gagal dipulihkan: The dump is empty.\n\n{}",
            link("/backups")
        ),
    )
    .await
}

#[laravel::test]
async fn a_disconnected_tunnel_is_told_once_while_it_lasts(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    let account = tunnel().await?;
    let report = async |status: TunnelStatus| {
        let mut account = LinkedAccount::find_or_fail(account.id).await?;
        update!(account {
            observation: tunnel_reported(status)
        })
        .await
    };

    is_told_once_while_it_lasts(
        &app,
        async || report(TunnelStatus::Down).await,
        async || report(TunnelStatus::Healthy).await,
        &format!("MASALAH kantor | Tunnel-nya terputus.\n\n{}", link("/hops")),
    )
    .await?;

    // Getting only some of its connections back is news too, and so is losing only some...
    is_told_once_while_it_lasts(
        &app,
        async || report(TunnelStatus::Degraded).await,
        async || report(TunnelStatus::Healthy).await,
        &format!(
            "MASALAH kantor | Sebagian sambungan tunnel-nya terputus. Tunnel-nya masih jalan.\n\n{}",
            link("/hops")
        ),
    )
    .await
}

#[laravel::test]
async fn a_refused_token_is_told_once_while_it_lasts(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    let account = create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare utama",
    })
    .await?;
    let fail = async |failure: Option<SyncFailure>| {
        let mut account = LinkedAccount::find_or_fail(account.id).await?;
        update!(account { failure: failure }).await
    };

    // Only a token that is refused needs someone to replace it...
    fail(Some(SyncFailure::Unreachable)).await?;
    assert!(told(&app).await?.is_empty());

    is_told_once_while_it_lasts(
        &app,
        async || fail(Some(SyncFailure::Unauthorized)).await,
        async || fail(None).await,
        &format!(
            "MASALAH Cloudflare utama | Cloudflare menolak tokennya.\n\n{}",
            link("/syncs")
        ),
    )
    .await
}

#[laravel::test]
async fn what_is_wrong_at_once_is_one_message_of_each_kind(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("a.example", "2027-01-10", None).await?;
    subscription("b.example", "2026-12-20", None).await?;
    subscription("c.example", "2026-12-26", Some(false)).await?;
    let plan = backup_plan().await?;
    back_up(&plan, Some("The disk is full.")).await?;
    for name in ["Cloudflare utama", "Cloudflare cadangan"] {
        create!(LinkedAccount::factory() {
            source: Source::Cloudflare,
            name,
            failure: SyncFailure::Unauthorized,
        })
        .await?;
    }

    assert_eq!(
        told(&app).await?,
        [
            format!(
                "MASALAH 3 langganan hampir habis | \n• b.example: Langganannya sudah habis sejak 20/12/2026.\n\
                 • c.example: Langganannya habis 26/12/2026, 2 hari lagi.\n\
                 • a.example: Langganannya habis 10/01/2027, 17 hari lagi.\n{}",
                link("/renewals")
            ),
            format!(
                "MASALAH db-toko | Backup terakhir gagal: The disk is full.\n\n{}",
                link("/backups")
            ),
            format!(
                "MASALAH 2 akun menolak tokennya | \n• Cloudflare utama: Cloudflare menolak tokennya.\n\
                 • Cloudflare cadangan: Cloudflare menolak tokennya.\n{}",
                link("/syncs")
            ),
        ]
    );
    assert!(told(&app).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn nothing_is_told_about_what_was_decommissioned_or_to_a_paused_channel(app: Application) -> laravel::Result<()> {
    let mut channel = add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut domain = subscription("toko.example", "2027-01-10", None).await?;
    update!(domain {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    subscription("baru.example", "2027-01-10", None).await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH baru.example | Langganannya habis 10/01/2027, 17 hari lagi.\n\n{}",
            link("/renewals")
        )]
    );

    subscription("lain.example", "2027-01-10", None).await?;
    update!(channel { is_paused: true }).await?;
    assert!(told(&app).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_problem_message_can_be_tried_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let http = telegram();
    app.post("/telegram-messages")
        .json(
            json!({ "kind": "problem", "message": "<b>{nama}</b>\n{daftar}\n{link}", "token": TOKEN,
            "chat_id": "-100200", "is_silent": false, "timezone": "Asia/Jakarta" }),
        )
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    assert_eq!(
        messages(&http),
        [format!(
            "Ini cuma tes.\n\n<b>2 langganan hampir habis</b>\n• example.com: Langganannya habis 31/12/2026, 7 hari \
             lagi.\n• server-1: Langganannya sudah habis sejak 20/12/2026.\n{}",
            link("/renewals")
        )]
    );

    Ok(())
}

#[laravel::test]
async fn a_channel_from_before_has_a_problem_message(app: Application) -> laravel::Result<()> {
    db::table("notification_channels")
        .insert(values! {
            name: "Lama",
            token: crypt::encrypt_string(TOKEN)?,
            chat_id: "-100200",
            chat_name: "Infra",
            timezone: "Asia/Jakarta",
            down_message: "MATI {nama}",
            up_message: "NYALA {nama}",
            certificate_message: "SSL {nama}",
        })
        .await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare utama",
        failure: SyncFailure::Unauthorized,
    })
    .await?;

    let channel = NotificationChannel::query().first_or_fail().await?;
    assert_eq!(
        channel.problem_message,
        "🟠 <b>{nama}</b>\n{alasan}\n\n{daftar}\n\n{link}"
    );
    assert_eq!(
        told(&app).await?,
        [format!(
            "🟠 <b>Cloudflare utama</b>\nCloudflare menolak tokennya.\n\n{}",
            link("/syncs")
        )]
    );

    Ok(())
}

const ALL: [Process; 3] = [Process::Scheduler, Process::Worker, Process::Web];

/// Lets time pass while only some of the processes run.
async fn pass(app: &Application, minutes: i64, running: &[Process]) -> laravel::Result<()> {
    for _ in 0..minutes / 2 {
        for process in running {
            Heartbeat::record(*process).await?;
        }
        app.travel(2.minutes());
    }

    Ok(())
}

/// What the web pages say this time about a scheduler that can't say it itself.
async fn told_by_web(app: &Application) -> laravel::Result<Vec<String>> {
    let http = telegram();
    app.tick("watch-from-web").await?;

    Ok(messages(&http))
}

#[laravel::test]
async fn a_scheduler_that_stopped_is_told_once_by_the_other_processes(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    pass(&app, 20, &ALL).await?;
    assert!(told_by_web(&app).await?.is_empty());

    pass(&app, 2, &[Process::Web, Process::Worker]).await?;
    assert!(told_by_web(&app).await?.is_empty());

    pass(&app, 4, &[Process::Web, Process::Worker]).await?;
    assert_eq!(
        told_by_web(&app).await?,
        [format!(
            "MASALAH Penjadwal Layer8 tidak jalan | Sinkronisasi, pemantauan, dan backup berhenti sampai schedule:work \
             dijalankan lagi. Terakhir jalan 24/12/2026 10.18.\n\n{}",
            link("/problems")
        )]
    );
    assert!(told_by_web(&app).await?.is_empty());
    let http = telegram();
    app.tick("watch-from-worker").await?;
    assert!(messages(&http).is_empty());

    pass(&app, 20, &ALL).await?;
    assert!(told(&app).await?.is_empty());
    assert_eq!(Announcement::query().count().await?, 0);

    pass(&app, 10, &[Process::Web, Process::Worker]).await?;
    assert_eq!(told_by_web(&app).await?.len(), 1);

    Ok(())
}

#[laravel::test]
async fn nothing_has_stopped_while_the_computer_was_off(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    pass(&app, 20, &ALL).await?;

    app.travel(8.hours());
    assert!(told_by_web(&app).await?.is_empty());
    pass(&app, 4, &[Process::Web]).await?;
    assert!(told_by_web(&app).await?.is_empty());

    pass(&app, 20, &ALL).await?;
    assert!(told(&app).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_worker_that_never_ran_is_told_by_the_scheduler(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    pass(&app, 4, &[Process::Scheduler, Process::Web]).await?;
    assert!(told(&app).await?.is_empty());

    pass(&app, 4, &[Process::Scheduler, Process::Web]).await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH Worker Layer8 tidak jalan | Backup dan evaluasi AI menunggu sampai queue:work dijalankan lagi.\n\n{}",
            link("/problems")
        )]
    );

    // Being off for a while solves nothing...
    app.travel(8.hours());
    for _ in 0..5 {
        pass(&app, 2, &[Process::Scheduler, Process::Web]).await?;
        assert!(told(&app).await?.is_empty());
    }

    Ok(())
}

#[laravel::test]
async fn what_can_not_be_read_for_hours_is_told_until_it_can(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut account = create!(LinkedAccount::factory() {
        source: Source::Coolify,
        name: "Coolify kantor",
        synced_at: laravel::now().timestamp(),
        failure: SyncFailure::Unreachable,
    })
    .await?;
    let retired = create!(ComputeNode {
        name: "server-lama",
        category: ComputeCategory::Host,
        lifecycle: Lifecycle::Decommissioned,
    })
    .await?;
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
    })
    .await?;
    for node in [&retired, &server] {
        create!(ServerConnection {
            compute_node_id: node.id,
            host: "192.0.2.10",
            port: 22,
            username: "root",
            read_at: laravel::now().timestamp(),
        })
        .await?;
    }
    let mut connection = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .first_or_fail()
        .await?;

    pass(&app, 170, &ALL).await?;
    assert!(told(&app).await?.is_empty());

    pass(&app, 20, &ALL).await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH 2 akun dan server tidak bisa dibaca | \n\
             • Coolify kantor: Coolify tidak bisa dihubungi. Terakhir dibaca 24/12/2026 10.00.\n\
             • vps-1: vps-1 tidak dibaca lagi. Terakhir dibaca 24/12/2026 10.00.\n{}",
            link("/syncs")
        )]
    );
    assert!(told(&app).await?.is_empty());

    // Being off for a while solves nothing...
    app.travel(8.hours());
    for _ in 0..4 {
        pass(&app, 60, &ALL).await?;
        assert!(told(&app).await?.is_empty());
    }

    // Nobody has to wait for what doesn't solve itself...
    update!(account {
        failure: SyncFailure::Untrusted
    })
    .await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH Coolify kantor | Sertifikat Coolify bukan yang dulu dicocokkan. \
             Terakhir dibaca 24/12/2026 10.00.\n\n{}",
            link("/syncs")
        )]
    );

    update!(connection {
        read_at: laravel::now().timestamp()
    })
    .await?;
    assert!(told(&app).await?.is_empty());
    pass(&app, 190, &ALL).await?;
    let again = told(&app).await?;
    assert_eq!(again.len(), 1);
    assert!(
        again[0].starts_with("MASALAH vps-1 | vps-1 tidak dibaca lagi."),
        "{again:?}"
    );

    Ok(())
}

#[laravel::test]
async fn a_backup_that_did_not_happen_is_told_once_the_scheduler_had_its_chance(
    app: Application,
) -> laravel::Result<()> {
    add_channel(&app).await?;
    // Backups are made at two in the morning in Jakarta...
    app.travel_to(at("2026-12-23T19:00:00Z"));
    let plan = backup_plan().await?;
    back_up(&plan, None).await?;

    app.travel_to(at("2026-12-25T12:00:00Z"));
    pass(&app, 58, &ALL).await?;
    assert!(told(&app).await?.is_empty());

    pass(&app, 10, &ALL).await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH db-toko | Backup-nya terlambat. Yang terakhir dari 24/12/2026 02.00.\n\n{}",
            link("/backups")
        )]
    );

    let mut backup = back_up(&plan, None).await?;
    assert!(told(&app).await?.is_empty());

    update!(backup {
        status: BackupStatus::Running,
        finished_at: None
    })
    .await?;
    pass(&app, 11 * 60, &ALL).await?;
    assert!(told(&app).await?.is_empty());
    pass(&app, 70, &ALL).await?;
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH db-toko | Backup-nya berjalan sejak 25/12/2026 20.10 dan belum selesai juga.\n\n{}",
            link("/backups")
        )]
    );

    app.travel(8.hours());
    for _ in 0..13 {
        pass(&app, 60, &ALL).await?;
        assert!(told(&app).await?.is_empty());
    }

    Ok(())
}

#[laravel::test]
async fn a_storage_is_told_about_once_it_stays_unreachable(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    let storage = create!(BackupDestination {
        name: "NAS kantor",
        kind: DestinationKind::Sftp,
        config: "",
        checked_at: at("2026-12-24T02:00:00Z"),
        failure: "connection refused",
        failing_since: at("2026-12-24T02:00:00Z"),
    })
    .await?;
    let fail_until = async |time: &str| {
        let mut storage = BackupDestination::find_or_fail(storage.id).await?;
        update!(storage {
            checked_at: at(time),
            failure: "connection refused",
            failing_since: at("2026-12-24T02:00:00Z"),
        })
        .await
    };
    app.travel_to(at("2026-12-24T04:00:00Z"));
    fail_until("2026-12-24T04:00:00Z").await?;
    assert!(told(&app).await?.is_empty());

    is_told_once_while_it_lasts(
        &app,
        async || fail_until("2026-12-24T05:00:00Z").await,
        async || {
            let mut storage = BackupDestination::find_or_fail(storage.id).await?;
            update!(storage {
                failure: None,
                failing_since: None
            })
            .await
        },
        &format!(
            "MASALAH NAS kantor | Tidak bisa dihubungi sejak 24/12/2026 09.00: connection refused\n\n{}",
            link(&format!("/backup-destinations/{}", storage.id))
        ),
    )
    .await
}

/// A NAS that keeps what it is given, and answers like this when it's asked about its space.
fn nas_answering(about: FakeResult) -> ProcessFake {
    process::fake()
        .with("rclone obscure -", process::result().output("hidden\n"))
        .with("rclone rcat *", process::result())
        .with("rclone cat *", process::result().output(".layer8-check"))
        .with("rclone deletefile *", process::result())
        .with("rclone about *", about)
        .prevent_stray_processes()
}

#[laravel::test]
async fn a_full_storage_is_told_about_once_while_it_stays_full(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    let admin = User::factory().create().await?;
    let full = || process::result().output(r#"{"total":1000,"used":950,"free":50}"#);
    app.travel_to(at("2026-12-26T01:00:00Z"));
    let answering = nas_answering(full());
    app.post("/backup-destinations")
        .json(
            json!({ "name": "NAS", "kind": "sftp", "host": "192.0.2.20", "port": 22, "username": "backup",
            "password": "very-secret", "folder": "layer8" }),
        )
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert_eq!(told(&app).await?.len(), 1);
    drop(answering);

    // The space can't be read for a moment, while the storage keeps working...
    let quiet = nas_answering(
        process::result()
            .exit_code(1)
            .error_output("ERROR : Failed to about: read tcp 192.0.2.20:22: i/o timeout"),
    );
    app.travel_to(at("2026-12-26T02:00:00Z"));
    check_storages().await?;
    assert_eq!(told(&app).await?, Vec::<String>::new());
    drop(quiet);

    // Then it's away for hours, and comes back as full as it was...
    let away = process::fake()
        .with(
            "rclone *",
            process::result()
                .exit_code(1)
                .error_output("ERROR : connection refused"),
        )
        .prevent_stray_processes();
    for (time, count) in [("03", 0), ("04", 0), ("05", 0), ("06", 1)] {
        app.travel_to(at(&format!("2026-12-26T{time}:00:00Z")));
        check_storages().await?;
        assert_eq!(told(&app).await?.len(), count, "{time}:00");
    }
    drop(away);

    let _back = nas_answering(full());
    app.travel_to(at("2026-12-26T07:00:00Z"));
    check_storages().await?;
    assert_eq!(told(&app).await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn storages_from_before_their_checks_are_quiet(app: Application) -> laravel::Result<()> {
    add_channel(&app).await?;
    for (name, kind, checked_at, failure) in [
        ("Drive lama", "drive", None, Some("Google refused the login.")),
        ("NAS lama", "sftp", Some(at("2026-12-20T02:00:00Z")), None),
    ] {
        db::table("backup_destinations")
            .insert(values! { name: name, kind: kind, config: "", checked_at: checked_at, failure: failure })
            .await?;
    }
    app.travel_to(at("2026-12-26T02:00:00Z"));

    assert!(told(&app).await?.is_empty());
    assert_eq!(app::graph::storage_problems().await?, []);

    Ok(())
}
