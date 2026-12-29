//! Maintenance windows: while one is open nothing that it covers is alerted, and once it ends what is still true
//! is told once. Each history runs the scheduler as the schedule does, with the clock moved.

use app::actions::{check_monitors, relate, send_alerts};
use app::graph::{Graph, Windows};
use app::models::{
    AlertSending, Backup, BackupCopy, BackupDestination, BackupPlan, BackupSource, BackupStatus, Change, Client,
    ComputeCategory, ComputeNode, CopyStatus, DataStore, Deployment, DestinationKind, DnsRecord, Domain, Engine,
    EntityKey, Frequency, Hop, HopCategory, HopListener, HopRule, Ip, LinkedAccount, MaintenanceWindow, Monitor,
    MonitorStatus, NotificationChannel, Outage, Project, Relation, RelationType, Role, SendingState, ServerConnection,
    ServiceKind, Source, Subdomain, SubjectType, Subscription, SyncFailure, User, Workload,
};
use app::sources::Place;
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::Value;
use tokio::net::TcpListener;

const TELEGRAM: &str = "api.telegram.org/*";
const SHOP: &str = "shop.example.com";
const DOWN: &str = "MATI shop.example.com";
const UP: &str = "NYALA shop.example.com";
const MINUTE: i64 = 1;
const HOUR: i64 = 60;

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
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

/// A client with a project, a server, and a shop on that server whose domain is in the project.
struct Side {
    client: Client,
    project: Project,
    server: ComputeNode,
}

async fn side(name: &str, address: &str) -> laravel::Result<Side> {
    let client = create!(Client { name }).await?;
    let project = create!(Project {
        client: &client,
        name: format!("{name} Web")
    })
    .await?;
    let server = create!(ComputeNode {
        name: format!("vps-{}", name.to_lowercase().replace(' ', "-")),
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": address }),
    })
    .await?;
    create!(Ip { address }).await?;
    relate(&server, RelationType::BelongsToProject, &project).await?;

    Ok(Side {
        client,
        project,
        server,
    })
}

/// A site of a side, whose domain is in the side's project and whose DNS points at an address.
async fn site_of(side: &Side, domain: &str, hostname: &str, address: &str) -> laravel::Result<Subdomain> {
    let domain = create!(Domain { name: domain }).await?;
    relate(&domain, RelationType::BelongsToProject, &side.project).await?;
    let subdomain = create!(Subdomain {
        hostname,
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: address,
    })
    .await?;

    Ok(subdomain)
}

/// Toko Maju, whose shop runs on its server, and Toko Lain, which has nothing to do with it.
async fn two_sides() -> laravel::Result<(Side, Side)> {
    let shop_side = side("Toko Maju", "192.0.2.10").await?;
    site_of(&shop_side, "example.com", SHOP, "192.0.2.10").await?;

    Ok((shop_side, side("Toko Lain", "198.51.100.20").await?))
}

/// The shop answering with `site`, and Telegram taking everything, or nothing.
fn world(site: u16, is_telegram_up: bool) -> HttpFake {
    let http = client::fake().with(SHOP, site);
    match is_telegram_up {
        true => http.with(TELEGRAM, json!({ "ok": true, "result": {} })),
        false => http.with(
            TELEGRAM,
            client::response()
                .status(502)
                .json(json!({ "ok": false, "error_code": 502, "description": "Bad Gateway" })),
        ),
    }
}

fn told(http: &HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Checks and tells once a step, as the schedule does, and returns what Telegram took.
async fn run(
    app: &Application,
    steps: usize,
    step: i64,
    site: u16,
    is_telegram_up: bool,
) -> laravel::Result<Vec<String>> {
    run_in(app, steps, step, world(site, is_telegram_up)).await
}

async fn run_in(app: &Application, steps: usize, step: i64, http: HttpFake) -> laravel::Result<Vec<String>> {
    for _ in 0..steps {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(step.minutes());
    }

    Ok(told(&http))
}

/// Opens or plans a window as `by`, from now when `fields` name no start.
async fn mute(app: &Application, by: &User, fields: Value) -> laravel::Result<MaintenanceWindow> {
    let mut body = json!({ "reason": "Ganti disk" });
    body.as_object_mut()
        .expect("the body is an object")
        .extend(fields.as_object().cloned().unwrap_or_default());
    app.post("/maintenance-windows")
        .json(body)
        .acting_as(by)
        .await
        .assert_valid(&[]);

    MaintenanceWindow::query()
        .latest(MaintenanceWindow::id)
        .first_or_fail()
        .await
}

async fn limited_to(client: &Client, role: Role) -> laravel::Result<User> {
    let mut user = User::factory().create().await?;
    update!(user {
        role,
        sees_all_clients: false
    })
    .await?;
    user.clients().attach(client.id).await?;

    Ok(user)
}

#[laravel::test]
async fn a_window_over_a_server_mutes_what_runs_on_it_and_tells_what_is_still_down_once_after(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;

    assert_eq!(run(&app, 59, MINUTE, 502, true).await?, Vec::<String>::new());
    assert!(Outage::query().first_or_fail().await?.is_planned);
    assert_eq!(run(&app, 3, MINUTE, 502, true).await?, [DOWN]);
    assert_eq!(run(&app, 2, HOUR, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 2, MINUTE, 200, true).await?, [UP]);

    Ok(())
}

#[laravel::test]
async fn what_went_down_and_came_back_inside_a_window_is_never_told(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    mute(
        &app,
        &admin,
        json!({ "project_id": toko.project.id, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;

    let mut heard = run(&app, 10, MINUTE, 502, true).await?;
    heard.extend(run(&app, 20, MINUTE, 200, true).await?);
    heard.extend(run(&app, 3, HOUR, 200, true).await?);

    assert_eq!(heard, Vec::<String>::new());
    assert!(Outage::query().first_or_fail().await?.is_planned);

    Ok(())
}

#[laravel::test]
async fn a_site_told_down_before_a_window_is_told_up_after_it_and_not_down_again(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);

    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    assert_eq!(run(&app, 30, MINUTE, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 30, MINUTE, 200, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 50, MINUTE, 200, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 10, MINUTE, 200, true).await?, [UP]);
    assert!(!Outage::query().first_or_fail().await?.is_planned);

    Ok(())
}

/// The last that the channel heard is that the shop is down, although the outage that ended last was never told.
#[laravel::test]
async fn a_site_told_down_before_a_window_that_fell_again_inside_it_is_told_up_after_it(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);

    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    let inside = [
        run(&app, 10, MINUTE, 200, true).await?,
        run(&app, 10, MINUTE, 502, true).await?,
        run(&app, 90, MINUTE, 200, true).await?,
    ]
    .concat();
    assert_eq!(inside, Vec::<String>::new());
    assert_eq!(run(&app, 10, MINUTE, 200, true).await?, [UP]);
    let planned: Vec<bool> = Outage::query()
        .order_by(Outage::id)
        .get()
        .await?
        .iter()
        .map(|outage| outage.is_planned)
        .collect();
    assert_eq!(planned, [false, true]);

    Ok(())
}

#[laravel::test]
async fn a_site_down_before_a_window_and_still_down_after_it_is_not_told_again(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;

    assert_eq!(run(&app, 3, HOUR, 502, true).await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn old_alerts_for_a_thousand_sites_do_not_stop_new_alerts(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let channel = add_telegram(&app, &admin).await?;
    two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    let old = laravel::now().timestamp() - 1080.hours();
    let subjects: Vec<String> = (1001..=2100)
        .flat_map(|id| [format!("down:{id}"), format!("monitor:{id}")])
        .collect();
    let sending = create!(AlertSending {
        notification_channel_id: channel.id,
        payload: "old",
        subjects,
        lasts: true,
        state: SendingState::Sent,
        next_try_at: old,
        sent_at: old,
        created_at: old,
    })
    .await?;
    let stale = create!(AlertSending {
        notification_channel_id: channel.id,
        payload: "stale",
        subjects: vec!["certificate:1:1".to_owned()],
        lasts: false,
        state: SendingState::Sent,
        next_try_at: old,
        sent_at: old,
        created_at: old,
    })
    .await?;

    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    assert_eq!(run(&app, 2, MINUTE, 200, true).await?, [UP]);
    assert!(AlertSending::find(sending.id).await?.is_some());
    assert!(AlertSending::find(stale.id).await?.is_none());
    Ok(())
}

#[laravel::test]
async fn a_replacement_channel_does_not_hear_a_recovery_for_the_previous_channel(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let channel = add_telegram(&app, &admin).await?;
    two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    app.delete(format!("/notification-channels/{}", channel.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    add_telegram(&app, &admin).await?;
    assert!(run(&app, 3, MINUTE, 200, true).await?.is_empty());
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    assert_eq!(run(&app, 3, MINUTE, 200, true).await?, [UP]);
    Ok(())
}

#[laravel::test]
async fn a_channel_that_replaces_another_during_a_window_hears_no_recovery(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let channel = add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    app.delete(format!("/notification-channels/{}", channel.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    add_telegram(&app, &admin).await?;
    assert!(run(&app, 3, MINUTE, 200, true).await?.is_empty());
    app.travel_to(at("2026-12-24T05:00:00Z"));
    assert!(run(&app, 3, MINUTE, 200, true).await?.is_empty());
    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    assert_eq!(run(&app, 3, MINUTE, 200, true).await?, [UP]);
    Ok(())
}

/// A site told down comes back, falls again, and comes back in windows that last longer than sendings are kept.
/// Its channel's last word was that it's down, so it's told up once they're over.
#[laravel::test]
async fn up_is_told_after_windows_that_last_longer_than_sendings_are_kept(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    assert_eq!(run(&app, 4, MINUTE, 502, true).await?, [DOWN]);
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2027-01-23T03:00:00Z" }),
    )
    .await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "starts_at": "2027-01-22T03:00:00Z", "ends_at": "2027-02-10T03:00:00Z" }),
    )
    .await?;

    for site in [200, 502, 200] {
        assert_eq!(run(&app, 60, MINUTE, site, true).await?, Vec::<String>::new());
    }
    assert_eq!(Outage::query().count().await?, 2);
    // Until 2027-02-09T06:05...
    assert_eq!(run(&app, 94, 12 * HOUR, 200, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 3, 12 * HOUR, 200, true).await?, [UP]);

    Ok(())
}

#[laravel::test]
async fn overlapping_and_touching_windows_mute_until_the_last_of_them_ends(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    let server = json!(toko.server.id);
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": server, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": server, "starts_at": "2026-12-24T04:00:00Z", "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "starts_at": "2026-12-24T04:30:00Z", "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;

    // 03:01 to 05:59...
    assert_eq!(run(&app, 179, MINUTE, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 2, MINUTE, 502, true).await?, [DOWN]);

    Ok(())
}

#[laravel::test]
async fn a_window_ended_early_tells_at_once_what_is_still_down(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    let window = mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;
    assert_eq!(run(&app, 29, MINUTE, 502, true).await?, Vec::<String>::new());

    app.delete(format!("/maintenance-windows/{}", window.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    assert_eq!(
        MaintenanceWindow::find_or_fail(window.id).await?.ends_at,
        at("2026-12-24T03:30:00Z")
    );
    assert_eq!(run(&app, 1, MINUTE, 502, true).await?, [DOWN]);

    Ok(())
}

#[laravel::test]
async fn a_longer_window_mutes_longer_and_one_taken_back_never_mutes(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    let window = mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;
    let planned = mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "starts_at": "2026-12-24T05:00:00Z", "ends_at": "2026-12-24T07:00:00Z" }),
    )
    .await?;
    run(&app, 49, MINUTE, 200, true).await?;

    app.put(format!("/maintenance-windows/{}", window.id))
        .json(json!({ "ends_at": "2026-12-24T05:00:00Z", "reason": "Ganti disk, lebih lama" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.delete(format!("/maintenance-windows/{}", planned.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    assert!(MaintenanceWindow::find(planned.id).await?.is_none());
    assert_eq!(run(&app, 70, MINUTE, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 1, MINUTE, 502, true).await?, [DOWN]);

    Ok(())
}

#[laravel::test]
async fn an_alert_that_waits_for_hourly_tries_waits_out_a_window_that_begins_meanwhile(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    run(&app, 30, MINUTE, 502, false).await?;
    run(&app, 2, HOUR, 502, false).await?;
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T08:00:00Z" }),
    )
    .await?;

    assert_eq!(run(&app, 2, HOUR, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 2, HOUR, 502, true).await?, [DOWN]);
    assert_eq!(run(&app, 2, HOUR, 502, true).await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn an_alert_that_waited_and_was_solved_in_a_window_is_never_told(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    run(&app, 30, MINUTE, 502, false).await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;

    let mut heard = run(&app, 30, MINUTE, 502, true).await?;
    heard.extend(run(&app, 6, HOUR, 200, true).await?);

    assert_eq!(heard, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn what_is_still_down_when_the_scheduler_comes_back_after_a_window_is_told_once(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T04:00:00Z" }),
    )
    .await?;
    run(&app, 29, MINUTE, 502, true).await?;

    app.travel_to(at("2026-12-24T09:00:00Z"));

    assert_eq!(run(&app, 3, HOUR, 502, true).await?, [DOWN]);

    Ok(())
}

/// A sending from before the upgrade names no item. What it says tells what it's about, so it waits out a window
/// over its server too.
#[laravel::test]
async fn a_sending_from_before_the_upgrade_waits_out_a_window_over_what_it_says(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    run(&app, 4, MINUTE, 502, false).await?;
    for mut sending in AlertSending::query().get().await? {
        let subjects: Vec<String> = sending
            .subjects
            .iter()
            .filter(|subject| !subject.starts_with("item:"))
            .cloned()
            .collect();
        update!(sending { subjects: subjects }).await?;
    }
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;

    assert_eq!(run(&app, 90, MINUTE, 502, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 2, HOUR, 502, true).await?, [DOWN]);

    Ok(())
}

/// A problem that a window covers waits, also when one beside it that the window doesn't cover is told.
#[laravel::test]
async fn a_problem_that_a_window_covers_waits_while_one_beside_it_is_told(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    for name in ["toko.example", "umum.example"] {
        let subscription = create!(Subscription {
            service_kind: ServiceKind::Domain,
            plan_name: name,
            expires_on: "2027-01-01".parse::<Date>().expect("the date is valid"),
        })
        .await?;
        if name == "toko.example" {
            relate(&subscription, RelationType::BelongsToProject, &toko.project).await?;
        }
    }

    assert_eq!(run(&app, 1, MINUTE, 200, true).await?, ["MASALAH umum.example"]);
    assert_eq!(run(&app, 3, HOUR, 200, true).await?, ["MASALAH toko.example"]);

    Ok(())
}

#[laravel::test]
async fn a_window_of_another_client_mutes_nothing_of_this_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (_, lain) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    for fields in [
        json!({ "client_id": lain.client.id }),
        json!({ "project_id": lain.project.id }),
        json!({ "compute_node_id": lain.server.id }),
    ] {
        let mut fields = fields;
        fields["ends_at"] = json!("2026-12-24T06:00:00Z");
        mute(&app, &admin, fields).await?;
    }

    assert_eq!(run(&app, 5, MINUTE, 502, true).await?, [DOWN]);
    assert!(!Outage::query().first_or_fail().await?.is_planned);

    Ok(())
}

#[laravel::test]
async fn a_server_that_moves_to_another_client_in_a_window_is_told_from_then_on(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, lain) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    // A port on this computer that answers, since checking one that nobody answers waits ten seconds a minute.
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move { while listener.accept().await.is_ok() {} });
    create!(ServerConnection {
        compute_node_id: toko.server.id,
        host: "127.0.0.1",
        port,
        username: "root",
        failure: SyncFailure::Unauthorized,
    })
    .await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;
    assert_eq!(run(&app, 30, MINUTE, 200, true).await?, Vec::<String>::new());

    let mut relation = Relation::query()
        .filter(Relation::from_id.eq(toko.server.id) & Relation::rel_type.eq(RelationType::BelongsToProject))
        .first_or_fail()
        .await?;
    update!(relation { to_id: lain.project.id }).await?;

    assert_eq!(run(&app, 1, MINUTE, 200, true).await?, ["MASALAH vps-toko-maju"]);

    Ok(())
}

/// A window over a server covers what runs on it, the sites whose visitors pass through it, and the databases
/// backed up from it, as long as whoever answers for the window may change them.
#[laravel::test]
async fn a_window_over_a_server_covers_what_goes_down_with_it_that_its_answerer_may_change(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let now = laravel::now().timestamp();
    let (toko, lain) = two_sides().await?;
    let editor = limited_to(&toko.client, Role::Editor).await?;
    let shop = Subdomain::query()
        .filter(Subdomain::hostname.eq(SHOP))
        .first_or_fail()
        .await?;
    let lain_on_toko = site_of(&lain, "lain.example", "lain.example", "192.0.2.10").await?;

    let store = create!(DataStore {
        name: "db-toko",
        kind: "postgresql"
    })
    .await?;
    relate(&store, RelationType::BelongsToProject, &toko.project).await?;
    relate(&store, RelationType::RunsOn, &lain.server).await?;
    let storage = create!(BackupDestination {
        name: "R2",
        kind: DestinationKind::S3,
        config: "",
    })
    .await?;
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: toko.server.id,
        backup_destination_id: storage.id,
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

    let proxy_server = create!(ComputeNode {
        name: "proxy-server",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "203.0.113.5" }),
    })
    .await?;
    let app_server = create!(ComputeNode {
        name: "app-server",
        category: ComputeCategory::Host
    })
    .await?;
    let ip = create!(Ip { address: "203.0.113.5" }).await?;
    let through_proxy = site_of(&toko, "toko.example", "app.toko.example", "203.0.113.5").await?;
    let proxy = create!(Hop {
        name: "nginx",
        category: HopCategory::Proxy
    })
    .await?;
    relate(&proxy, RelationType::RunsOn, &proxy_server).await?;
    let listener = create!(HopListener {
        hop: &proxy,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let deployment = Deployment::factory().create().await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &app_server).await?;
    create!(HopRule {
        listener: &listener,
        match_host: "app.toko.example",
        target_workload: &workload,
        target_port: 8080u16
    })
    .await?;

    let mut names = Vec::new();
    for (name, server, by) in [
        ("toko by admin", &toko.server, &admin),
        ("toko by editor", &toko.server, &editor),
        ("lain by admin", &lain.server, &admin),
        ("proxy by admin", &proxy_server, &admin),
        ("app by admin", &app_server, &admin),
    ] {
        let window = create!(MaintenanceWindow {
            compute_node_id: server.id,
            starts_at: now,
            ends_at: now + 2.hours(),
            reason: "Ganti disk",
            user_id: by.id,
            created_at: now,
        })
        .await?;
        names.push((window.id, name));
    }
    let (graph, windows) = (Graph::load().await?, Windows::open_at(now).await?);
    let covering = |item: EntityKey| -> Vec<&str> {
        names
            .iter()
            .filter(|(id, _)| {
                windows
                    .iter()
                    .any(|window| window.id == *id && graph.covers(&windows, window, Some(item)))
            })
            .map(|(_, name)| *name)
            .collect()
    };

    assert_eq!(covering(EntityKey::from(&shop)), ["toko by admin", "toko by editor"]);
    assert_eq!(covering(EntityKey::from(&lain_on_toko)), ["toko by admin"]);
    assert_eq!(
        covering(EntityKey::from(&store)),
        ["toko by admin", "toko by editor", "lain by admin"]
    );
    assert_eq!(
        covering(EntityKey::from(&through_proxy)),
        ["proxy by admin", "app by admin"]
    );

    Ok(())
}

/// An editor's window over their server leaves the site of another client on it to be told, and the page says
/// that it does. Whoever sees a site sees the window that mutes it, without what they may not see, and a window
/// whose maker is gone mutes nothing.
#[laravel::test]
async fn a_window_mutes_only_what_whoever_answers_for_it_may_change(app: Application) -> laravel::Result<()> {
    const LAIN: &str = "lain.example";
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, lain) = two_sides().await?;
    site_of(&lain, LAIN, LAIN, "192.0.2.10").await?;
    let editor = limited_to(&toko.client, Role::Editor).await?;
    let lain_viewer = limited_to(&lain.client, Role::Viewer).await?;
    let both = |status: u16| world(status, true).with(LAIN, status);
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run_in(&app, 1, MINUTE, both(200)).await?;

    let by_editor = mute(
        &app,
        &editor,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;
    assert_eq!(run_in(&app, 5, MINUTE, both(502)).await?, ["MATI lain.example"]);
    for user in [&admin, &editor] {
        app.get("/maintenance-windows")
            .acting_as(user)
            .await
            .assert_inertia()
            .equals("windows.0.reach", "part")
            .equals("windows.0.author", editor.name.as_str());
    }
    app.get("/maintenance-windows")
        .acting_as(&lain_viewer)
        .await
        .assert_inertia()
        .has_count("windows", 0);

    editor.delete().await?;
    assert_eq!(run_in(&app, 1, MINUTE, both(502)).await?, [DOWN]);
    app.get("/maintenance-windows")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("windows.0.id", by_editor.id)
        .equals("windows.0.reach", "nothing")
        .equals("windows.0.author", Value::Null);

    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T06:00:00Z", "reason": "rahasia rak" }),
    )
    .await?;
    let unseen = json!({ "entity_type": "compute_node", "id": null, "label": null });
    let page = app.get("/maintenance-windows").acting_as(&lain_viewer).await;
    page.assert_dont_see("rahasia");
    page.assert_dont_see("vps-toko-maju");
    page.assert_inertia()
        .has_count("windows", 1)
        .equals("windows.0.target", unseen.clone())
        .equals("windows.0.author", Value::Null)
        .equals("windows.0.reason", Value::Null);
    app.get("/")
        .acting_as(&lain_viewer)
        .await
        .assert_inertia()
        .has_count("open_windows", 1)
        .equals("open_windows.0.target", unseen)
        .equals("open_windows.0.ends_at", "2026-12-24T06:00:00Z");

    Ok(())
}

#[laravel::test]
async fn what_is_apart_from_the_inventory_is_muted_only_by_a_window_for_everything(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let refused = async |name: &str| {
        create!(LinkedAccount::factory() {
            source: Source::Cloudflare,
            name,
            failure: SyncFailure::Unauthorized,
        })
        .await
    };
    refused("Cloudflare satu").await?;
    assert_eq!(run(&app, 1, MINUTE, 200, true).await?, ["MASALAH Cloudflare satu"]);

    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    refused("Cloudflare dua").await?;
    assert_eq!(run(&app, 1, MINUTE, 200, true).await?, ["MASALAH Cloudflare dua"]);

    mute(
        &app,
        &admin,
        json!({ "everything": true, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    refused("Cloudflare tiga").await?;
    // 03:02 to 04:59...
    assert_eq!(run(&app, 118, MINUTE, 200, true).await?, Vec::<String>::new());
    assert_eq!(run(&app, 3, HOUR, 200, true).await?, ["MASALAH Cloudflare tiga"]);

    Ok(())
}

#[laravel::test]
async fn masalah_and_beranda_say_until_when_a_problem_is_muted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let subscription = create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: "toko.example",
        expires_on: "2027-01-01".parse::<Date>().expect("the date is valid"),
    })
    .await?;
    let never_alerted = create!(Domain { name: "toko.example" }).await?;
    mute(
        &app,
        &admin,
        json!({ "everything": true, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    mute(
        &app,
        &admin,
        json!({ "everything": true, "starts_at": "2026-12-24T04:30:00Z", "ends_at": "2026-12-24T06:00:00Z" }),
    )
    .await?;
    let expiry = json!({
        "subject": format!("subscription:{}", subscription.id),
        "code": "subscription_expiry",
        "until": "2026-12-24T06:00:00Z",
    });
    let only_alerted = |marks: Vec<Value>| {
        marks.iter().all(|mark| {
            mark["subject"] != format!("domain:{}", never_alerted.id) && mark["code"] != "subscription_auto_renew"
        })
    };

    let problems = app.get("/problems").acting_as(&admin).await;
    problems.assert_see("subscription_auto_renew");
    problems.assert_see("domain_registrar_unknown");
    problems
        .assert_inertia()
        .contains("muted", expiry.clone())
        .satisfies("muted", only_alerted);
    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .contains("muted", expiry)
        .satisfies("muted", only_alerted)
        .has_count("open_windows", 1)
        .equals("open_windows.0.ends_at", "2026-12-24T05:00:00Z");

    app.travel_to(at("2026-12-24T06:00:00Z"));
    app.get("/problems")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("muted", 0);

    Ok(())
}

/// A store of Toko Maju on its server, whose second copy failed, which Layer8 alerts about.
async fn store_whose_copy_failed(toko: &Side) -> laravel::Result<DataStore> {
    let store = create!(DataStore {
        name: "db-toko",
        kind: "postgresql"
    })
    .await?;
    relate(&store, RelationType::BelongsToProject, &toko.project).await?;
    relate(&store, RelationType::RunsOn, &toko.server).await?;
    let [first, second] = [
        create!(BackupDestination {
            name: "R2",
            kind: DestinationKind::S3,
            config: ""
        })
        .await?,
        create!(BackupDestination {
            name: "B2",
            kind: DestinationKind::S3,
            config: ""
        })
        .await?,
    ];
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: toko.server.id,
        backup_destination_id: first.id,
        copy_destination_id: second.id,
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
    let now = laravel::now().timestamp();
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        started_at: now,
        finished_at: now,
    })
    .await?;
    create!(BackupCopy {
        backup_id: backup.id,
        backup_plan_id: plan.id,
        backup_destination_id: second.id,
        status: CopyStatus::Failed,
        tries: 3,
        failure: Some("the storage refused the key".to_owned()),
        finished_at: now,
        created_at: now,
    })
    .await?;

    Ok(store)
}

#[laravel::test]
async fn masalah_and_beranda_mark_what_a_window_over_a_server_project_client_or_everything_mutes(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (toko, lain) = two_sides().await?;
    let store = store_whose_copy_failed(&toko).await?;
    let toko_viewer = limited_to(&toko.client, Role::Viewer).await?;
    let lain_viewer = limited_to(&lain.client, Role::Viewer).await?;
    let copy_failed = |until: &str| json!({ "subject": format!("data_store:{}", store.id), "code": "backup_copy_failed", "until": until });
    let marked_on_both_pages = async |mark: Value| {
        for page in ["/problems", "/"] {
            app.get(page)
                .acting_as(&admin)
                .await
                .assert_inertia()
                .contains("muted", mark.clone());
            app.get(page)
                .acting_as(&toko_viewer)
                .await
                .assert_inertia()
                .contains("muted", mark.clone());
            let hidden = app.get(page).acting_as(&lain_viewer).await;
            hidden.assert_dont_see("Toko Maju");
            hidden.assert_dont_see("db-toko");
            hidden.assert_dont_see("vps-toko-maju");
            hidden.assert_inertia().has_count("muted", 0);
        }
    };

    for target in [
        json!({ "compute_node_id": toko.server.id }),
        json!({ "project_id": toko.project.id }),
        json!({ "client_id": toko.client.id }),
        json!({ "everything": true }),
    ] {
        MaintenanceWindow::query()
            .filter(MaintenanceWindow::id.gt(0))
            .delete()
            .await?;
        let mut fields = target;
        fields["ends_at"] = json!("2026-12-24T05:00:00Z");
        mute(&app, &admin, fields).await?;
        marked_on_both_pages(copy_failed("2026-12-24T05:00:00Z")).await;
    }

    MaintenanceWindow::query()
        .filter(MaintenanceWindow::id.gt(0))
        .delete()
        .await?;
    mute(
        &app,
        &admin,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;
    mute(
        &app,
        &admin,
        json!({ "client_id": toko.client.id, "ends_at": "2026-12-24T07:00:00Z" }),
    )
    .await?;
    marked_on_both_pages(copy_failed("2026-12-24T07:00:00Z")).await;

    Ok(())
}

#[laravel::test]
async fn every_alert_a_window_mutes_gets_a_mark_and_a_listed_problem_that_is_never_alerted_does_not(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (toko, _) = two_sides().await?;
    let shop = Subdomain::query()
        .filter(Subdomain::hostname.eq(SHOP))
        .first_or_fail()
        .await?;
    create!(Monitor {
        subdomain_id: shop.id,
        status: MonitorStatus::Down,
        changed_at: laravel::now().timestamp(),
        checked_at: laravel::now().timestamp(),
        failure: "502 Bad Gateway",
        certificate_expires_at: laravel::now().timestamp() + (5 * 24).hours(),
    })
    .await?;
    let subscription = create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: "toko.example",
        expires_on: "2027-01-05".parse::<Date>().expect("the date is valid"),
    })
    .await?;
    relate(&subscription, RelationType::BelongsToProject, &toko.project).await?;
    let store = store_whose_copy_failed(&toko).await?;
    create!(ServerConnection {
        compute_node_id: toko.server.id,
        host: "127.0.0.1",
        port: 2222u16,
        username: "root",
        failure: SyncFailure::Unauthorized,
    })
    .await?;
    let storage = create!(BackupDestination {
        name: "R2-mati",
        kind: DestinationKind::S3,
        config: "",
        failure: Some("connection refused".to_owned()),
        failing_since: Some(laravel::now().timestamp() - 5.hours()),
        checked_at: Some(laravel::now().timestamp()),
    })
    .await?;
    mute(
        &app,
        &admin,
        json!({ "everything": true, "ends_at": "2026-12-24T05:00:00Z" }),
    )
    .await?;

    let marks = [
        json!({ "subject": format!("subdomain:{}", shop.id), "code": "not_answering", "until": "2026-12-24T05:00:00Z" }),
        json!({ "subject": format!("subdomain:{}", shop.id), "code": "certificate_expiring", "until": "2026-12-24T05:00:00Z" }),
        json!({ "subject": format!("subscription:{}", subscription.id), "code": "subscription_expiry", "until": "2026-12-24T05:00:00Z" }),
        json!({ "subject": format!("data_store:{}", store.id), "code": "backup_copy_failed", "until": "2026-12-24T05:00:00Z" }),
        json!({ "subject": format!("compute_node:{}", toko.server.id), "code": null, "until": "2026-12-24T05:00:00Z" }),
        json!({ "subject": format!("backup_destination:{}", storage.id), "code": "storage_unreachable", "until": "2026-12-24T05:00:00Z" }),
    ];
    for path in ["/", "/problems"] {
        let page = app.get(path).acting_as(&admin).await;
        page.assert_see("subscription_auto_renew");
        for mark in &marks {
            page.assert_inertia().contains("muted", mark.clone());
        }
        page.assert_inertia().satisfies("muted", |marks: Vec<Value>| {
            marks.iter().all(|mark| mark["code"] != "subscription_auto_renew")
        });
    }

    Ok(())
}

#[laravel::test]
async fn a_window_ends_after_it_starts_in_the_future_and_within_thirty_days(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let refused = async |fields: Value, field: &str| {
        let mut body = json!({ "reason": "Ganti disk", "everything": true });
        body.as_object_mut()
            .expect("the body is an object")
            .extend(fields.as_object().cloned().unwrap_or_default());
        app.post("/maintenance-windows")
            .json(body)
            .acting_as(&admin)
            .await
            .assert_invalid(&[field]);
    };

    refused(json!({}), "ends_at").await;
    refused(json!({ "ends_at": "2026-12-24T02:00:00Z" }), "ends_at").await;
    refused(json!({ "ends_at": "2027-01-23T03:00:01Z" }), "ends_at").await;
    refused(
        json!({ "starts_at": "2026-12-25T03:00:00Z", "ends_at": "2026-12-25T02:00:00Z" }),
        "ends_at",
    )
    .await;
    refused(
        json!({ "client_id": toko.client.id, "project_id": toko.project.id, "ends_at": "2026-12-24T04:00:00Z" }),
        "target",
    )
    .await;
    refused(json!({ "ends_at": "2026-12-24T04:00:00Z", "reason": "" }), "reason").await;
    refused(
        json!({ "starts_at": "9999-12-01T00:00:00Z", "ends_at": "9999-12-02T00:00:00Z" }),
        "starts_at",
    )
    .await;
    refused(
        json!({ "starts_at": "2027-12-25T04:00:00Z", "ends_at": "2027-12-25T05:00:00Z" }),
        "starts_at",
    )
    .await;
    // Thirty days on the calendar of New York, from midnight to midnight, are an hour longer when summer time ends...
    let new_york =
        json!({ "everything": true, "starts_at": "2027-11-01T04:00:00Z", "ends_at": "2027-12-01T05:00:00Z" });
    refused(new_york.clone(), "ends_at").await;
    let mut a_minute_more = new_york.clone();
    a_minute_more["ends_at"] = json!("2027-12-01T05:01:00Z");
    a_minute_more["timezone"] = json!("America/New_York");
    refused(a_minute_more, "ends_at").await;
    assert_eq!(MaintenanceWindow::query().count().await?, 0);
    let mut in_new_york = new_york;
    in_new_york["timezone"] = json!("America/New_York");
    mute(&app, &admin, in_new_york).await?.delete().await?;

    let window = mute(
        &app,
        &admin,
        json!({ "everything": true, "ends_at": "2027-01-23T03:00:00Z" }),
    )
    .await?;
    app.travel_to(at("2027-01-23T03:00:00Z"));
    app.put(format!("/maintenance-windows/{}", window.id))
        .json(json!({ "ends_at": "2027-01-24T03:00:00Z", "reason": "Ganti disk" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["ends_at"]);

    Ok(())
}

#[laravel::test]
async fn an_editor_with_one_client_mutes_ends_and_extends_only_what_they_may_change(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (toko, lain) = two_sides().await?;
    let shared = create!(ComputeNode {
        name: "vps-bersama",
        category: ComputeCategory::Host
    })
    .await?;
    relate(&shared, RelationType::BelongsToProject, &toko.project).await?;
    relate(&shared, RelationType::BelongsToProject, &lain.project).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let ends_at = json!("2026-12-24T06:00:00Z");
    let secret = |name: &str| json!({ "ends_at": ends_at, "reason": format!("rahasia {name}") });
    let mut fields = secret("lain");
    fields["client_id"] = json!(lain.client.id);
    let theirs = mute(&app, &admin, fields).await?;
    let mut fields = secret("bersama");
    fields["compute_node_id"] = json!(shared.id);
    let on_shared = mute(&app, &admin, fields).await?;
    let mut fields = secret("semua");
    fields["everything"] = json!(true);
    let everything = mute(&app, &admin, fields).await?;
    let editor = limited_to(&toko.client, Role::Editor).await?;
    let viewer = limited_to(&toko.client, Role::Viewer).await?;

    let page = app.get("/maintenance-windows").acting_as(&editor).await;
    page.assert_dont_see("rahasia");
    page.assert_dont_see("Toko Lain");
    page.assert_inertia()
        .has_count("windows", 3)
        .equals("windows.0.id", theirs.id)
        .equals(
            "windows.0.target",
            json!({ "entity_type": "client", "id": null, "label": null }),
        )
        .equals("windows.0.author", Value::Null)
        .equals("windows.0.may_change", false)
        .equals("windows.1.id", on_shared.id)
        .equals("windows.1.target.label", "vps-bersama")
        .equals("windows.1.author", admin.name.as_str())
        .equals("windows.1.reach", "whole")
        .equals("windows.1.may_change", false)
        .equals("windows.2.target", Value::Null)
        .equals("windows.2.may_change", false)
        .equals("can_mute_everything", false)
        .has_count("targets.client", 1)
        .has_count("targets.compute_node", 1);

    let own = mute(
        &app,
        &editor,
        json!({ "client_id": toko.client.id, "ends_at": ends_at, "reason": "Pindah server" }),
    )
    .await?;
    app.get("/maintenance-windows")
        .acting_as(&editor)
        .await
        .assert_inertia()
        .equals("windows.3.reason", "Pindah server")
        .equals("windows.3.author", editor.name.as_str())
        .equals("windows.3.may_change", true);
    app.put(format!("/maintenance-windows/{}", own.id))
        .json(json!({ "ends_at": "2026-12-24T08:00:00Z", "reason": "Pindah server" }))
        .acting_as(&editor)
        .await
        .assert_valid(&[]);
    app.delete(format!("/maintenance-windows/{}", own.id))
        .acting_as(&editor)
        .await
        .assert_valid(&[]);
    assert_eq!(
        MaintenanceWindow::find_or_fail(own.id).await?.ends_at,
        at("2026-12-24T03:00:00Z")
    );

    let post = async |fields: Value| {
        let mut body = json!({ "ends_at": ends_at, "reason": "Coba" });
        body.as_object_mut()
            .expect("the body is an object")
            .extend(fields.as_object().cloned().unwrap_or_default());
        app.post("/maintenance-windows").json(body).acting_as(&editor).await
    };
    post(json!({})).await.assert_invalid(&["target"]);
    post(json!({ "everything": true })).await.assert_invalid(&["target"]);
    post(json!({ "compute_node_id": shared.id }))
        .await
        .assert_invalid(&["target"]);
    post(json!({ "project_id": lain.project.id }))
        .await
        .assert_client_error();
    for window in [&theirs, &everything] {
        let path = format!("/maintenance-windows/{}", window.id);
        app.delete(&path).acting_as(&editor).await.assert_not_found();
        app.put(&path)
            .json(json!({ "ends_at": "2026-12-24T09:00:00Z", "reason": "Coba" }))
            .acting_as(&editor)
            .await
            .assert_not_found();
    }
    let path = format!("/maintenance-windows/{}", on_shared.id);
    app.delete(&path).acting_as(&editor).await.assert_invalid(&["item"]);
    assert_eq!(MaintenanceWindow::query().count().await?, 4);
    assert_eq!(
        MaintenanceWindow::find_or_fail(on_shared.id).await?.ends_at,
        at("2026-12-24T06:00:00Z")
    );

    app.post("/maintenance-windows")
        .json(json!({ "client_id": toko.client.id, "ends_at": ends_at, "reason": "Coba" }))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.get("/maintenance-windows")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("windows", 4)
        .equals("windows.3.reason", Value::Null)
        .equals("windows.3.author", editor.name.as_str())
        .has_count("targets.client", 0);

    Ok(())
}

#[laravel::test]
async fn every_window_is_in_the_history_with_its_author_and_times_and_its_reason_only_for_those_who_see_everything(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (toko, _) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let editor = limited_to(&toko.client, Role::Editor).await?;
    let reason = "Pindah datacenter. Sandi root yang baru kudaterbang99, ganti besok";
    let window = mute(
        &app,
        &editor,
        json!({ "compute_node_id": toko.server.id, "ends_at": "2026-12-24T05:00:00Z", "reason": reason,
            "timezone": "Asia/Jakarta" }),
    )
    .await?;
    app.put(format!("/maintenance-windows/{}", window.id))
        .json(json!({ "ends_at": "2026-12-24T06:00:00Z", "reason": format!("{reason}.") }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.travel(30.minutes());
    app.delete(format!("/maintenance-windows/{}?timezone=Asia/Jayapura", window.id))
        .acting_as(&editor)
        .await
        .assert_valid(&[]);
    app.get("/maintenance-windows")
        .acting_as(&editor)
        .await
        .assert_inertia()
        .equals("windows.0.state", "over");
    let planned = mute(
        &app,
        &admin,
        json!({ "everything": true, "starts_at": "2026-12-25T03:00:00Z", "ends_at": "2026-12-25T05:00:00Z",
            "reason": "rahasia semua" }),
    )
    .await?;
    app.delete(format!("/maintenance-windows/{}", planned.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    let rows = Change::query()
        .filter(Change::subject_type.eq(SubjectType::Window))
        .order_by(Change::id)
        .get()
        .await?;
    let told: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.summary.as_str(), row.changed_by.as_str()))
        .collect();
    let (by_editor, by_admin) = (editor.name.as_str(), admin.name.as_str());
    assert_eq!(
        told,
        [
            (
                "Pemeliharaan untuk vps-toko-maju dimulai, sampai 24/12/2026 12.00 WIB.",
                by_editor
            ),
            (
                "Pemeliharaan untuk vps-toko-maju kini selesai 24/12/2026 06.00 UTC.",
                by_admin
            ),
            (
                "Pemeliharaan untuk vps-toko-maju diakhiri lebih awal pada 24/12/2026 12.30 WIT.",
                by_editor
            ),
            (
                "Pemeliharaan untuk semua dijadwalkan 25/12/2026 03.00 UTC sampai 25/12/2026 05.00 UTC.",
                by_admin
            ),
            ("Pemeliharaan untuk semua dibatalkan.", by_admin),
        ]
    );
    for row in &rows {
        let stored = format!("{} {}", row.summary, serde_json::to_string(&row.diff)?);
        assert!(
            !stored.contains("kudaterbang99") && !stored.contains("rahasia"),
            "{stored}"
        );
        assert!(!row.is_restorable(), "{}", row.summary);
    }
    assert!(rows[0].secret_diff.is_some() && rows[1].secret_diff.is_some());

    let history = app.get("/changes").acting_as(&editor).await;
    history.assert_dont_see("kudaterbang99");
    history.assert_dont_see("rahasia");
    history
        .assert_inertia()
        .has_count("changes.data", 3)
        .equals("changes.data.2.summary", told[0].0)
        .equals("changes.data.2.diff.0.hidden", true);
    let history = app.get("/changes").acting_as(&admin).await;
    history.assert_see("rahasia semua");
    history.assert_dont_see("kudaterbang99");

    Ok(())
}

const STEPS: usize = 120;

/// What a generated history may do before a minute of the scheduler.
#[derive(Clone, Copy, Debug)]
enum Move {
    Open,
    Plan,
    EndEarly,
    Extend,
    TakeBack,
    Telegram,
    Pause,
    Site,
    Jump,
    Wait,
}

const MOVES: [Move; 16] = [
    Move::Open,
    Move::Open,
    Move::Plan,
    Move::EndEarly,
    Move::Extend,
    Move::TakeBack,
    Move::Telegram,
    Move::Telegram,
    Move::Pause,
    Move::Site,
    Move::Site,
    Move::Site,
    Move::Jump,
    Move::Wait,
    Move::Wait,
    Move::Wait,
];

/// A small generator of numbers, the same for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        usize::try_from(self.0 % count.max(1) as u64).unwrap_or_default()
    }

    fn minutes(&mut self, from: i64, to: i64) -> i64 {
        from + i64::try_from(self.below(usize::try_from(to - from + 1).unwrap_or(1))).unwrap_or_default()
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.below(items.len())].clone())
    }
}

/// What the generated histories hold Layer8 to, apart from how it does it.
struct Model {
    site: u16,
    is_telegram_up: bool,
    is_paused: bool,
    last_word: Option<&'static str>,
    /// The outage whose "down" the channel heard last.
    told_down: Option<u64>,
    outages: usize,
}

/// Whether a window covers the shop, by what the shop is in: its client, its project, its server, or everything.
fn covers(window: &MaintenanceWindow, toko: &Side) -> bool {
    match (window.client_id, window.project_id, window.compute_node_id) {
        (None, None, None) => true,
        (client, project, server) => {
            client == Some(toko.client.id) || project == Some(toko.project.id) || server == Some(toko.server.id)
        }
    }
}

async fn is_shop_muted(toko: &Side, at: Timestamp) -> laravel::Result<bool> {
    Ok(MaintenanceWindow::query()
        .get()
        .await?
        .iter()
        .any(|window| window.is_open_at(at) && covers(window, toko)))
}

/// The outage that lasts now, if the shop is down.
async fn open_outage() -> laravel::Result<Option<u64>> {
    Ok(Outage::query()
        .filter(Outage::ended_at.is_null())
        .first()
        .await?
        .map(|outage| outage.id))
}

async fn shop_status() -> laravel::Result<MonitorStatus> {
    Ok(Monitor::query()
        .first()
        .await?
        .map_or(MonitorStatus::Pending, |monitor| monitor.status))
}

/// Holds what was sent to Telegram to what was true then: nothing about the shop while a window covers it or the
/// channel is paused, and nothing that isn't true. Of what Telegram took, "down" once for each outage while it lasts,
/// and "up" only after "down".
async fn hear(model: &mut Model, sent: &[String], is_taken: bool, toko: &Side, context: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let status = shop_status().await?;
    let outage = open_outage().await?;
    for message in sent {
        assert!(
            !is_shop_muted(toko, now).await?,
            "{context}: {message} was told in a window"
        );
        assert!(!model.is_paused, "{context}: {message} was told to a paused channel");
        let (word, is_true) = match message.as_str() {
            DOWN => (DOWN, status == MonitorStatus::Down),
            UP => (UP, status == MonitorStatus::Up),
            other => panic!("{context}: {other} was told"),
        };
        assert!(is_true, "{context}: {message} was told while it isn't");
        if !is_taken {
            continue;
        }
        match word {
            DOWN => {
                assert_ne!(model.told_down, outage, "{context}: down was told twice for one outage");
                model.told_down = outage;
            }
            _ => assert_eq!(model.last_word, Some(DOWN), "{context}: up was told after no down"),
        }
        model.last_word = Some(word);
    }

    Ok(())
}

async fn is_anything_waiting() -> laravel::Result<bool> {
    AlertSending::query()
        .filter(AlertSending::state.is_in([SendingState::Queued, SendingState::Sending]))
        .exists()
        .await
}

/// Once nothing holds it back, the channel's last word is what is true: "down" of the outage that lasts while the shop
/// is down, and "up" once it came back after "down".
async fn ensure_caught_up(model: &Model, toko: &Side, context: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    if model.is_paused || is_anything_waiting().await? || is_shop_muted(toko, now).await? {
        return Ok(());
    }

    match shop_status().await? {
        MonitorStatus::Down => {
            assert_eq!(model.last_word, Some(DOWN), "{context}: down wasn't told");
            assert_eq!(
                model.told_down,
                open_outage().await?,
                "{context}: this outage's down wasn't told"
            );
        }
        MonitorStatus::Up => assert_ne!(model.last_word, Some(DOWN), "{context}: up wasn't told"),
        MonitorStatus::Pending => {}
    }

    Ok(())
}

/// An outage is planned when it began in a window over the shop.
async fn ensure_planned_as_begun(model: &mut Model, toko: &Side, context: &str) -> laravel::Result<()> {
    let outages = Outage::query().order_by(Outage::id).get().await?;
    for outage in &outages[model.outages..] {
        assert_eq!(
            outage.is_planned,
            is_shop_muted(toko, outage.started_at).await?,
            "{context}: outage {} began at {}",
            outage.id,
            outage.started_at
        );
    }
    model.outages = outages.len();

    Ok(())
}

async fn take(
    app: &Application,
    admin: &User,
    model: &mut Model,
    dice: &mut Dice,
    toko: &Side,
    lain: &Side,
    step: Move,
) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let windows = MaintenanceWindow::query().get().await?;
    let window_path = |window: &MaintenanceWindow| format!("/maintenance-windows/{}", window.id);
    let channel = NotificationChannel::query().first_or_fail().await?;

    match step {
        Move::Open | Move::Plan => {
            let starts_at = match step {
                Move::Plan => now + dice.minutes(1, 60).minutes(),
                _ => now,
            };
            let ends_at = starts_at + dice.minutes(5, 90).minutes();
            let targets = [
                json!({ "compute_node_id": toko.server.id }),
                json!({ "project_id": toko.project.id }),
                json!({ "client_id": toko.client.id }),
                json!({ "everything": true }),
                json!({ "project_id": lain.project.id }),
            ];
            let mut fields = dice.pick(&targets).unwrap_or_default();
            fields["starts_at"] = json!(starts_at);
            fields["ends_at"] = json!(ends_at);
            mute(app, admin, fields).await?;
        }
        Move::EndEarly | Move::Extend => {
            let open: Vec<&MaintenanceWindow> = windows.iter().filter(|window| window.is_open_at(now)).collect();
            if let Some(window) = dice.pick(&open) {
                match step {
                    Move::EndEarly => app.delete(window_path(window)).acting_as(admin).await.assert_valid(&[]),
                    _ => app
                        .put(window_path(window))
                        .json(json!({ "ends_at": window.ends_at + 30.minutes(), "reason": "Lebih lama" }))
                        .acting_as(admin)
                        .await
                        .assert_valid(&[]),
                };
            }
        }
        Move::TakeBack => {
            let planned: Vec<&MaintenanceWindow> = windows.iter().filter(|window| window.starts_at > now).collect();
            if let Some(window) = dice.pick(&planned) {
                app.delete(window_path(window)).acting_as(admin).await.assert_valid(&[]);
            }
        }
        Move::Telegram => model.is_telegram_up = !model.is_telegram_up,
        Move::Pause => {
            let path = format!("/notification-channels/{}/pause", channel.id);
            match model.is_paused {
                false => app.post(&path).acting_as(admin).await.assert_redirect(),
                true => app.delete(&path).acting_as(admin).await.assert_redirect(),
            };
            model.is_paused = !model.is_paused;
        }
        Move::Site => model.site = if model.site == 200 { 502 } else { 200 },
        Move::Jump => {
            app.travel(dice.minutes(30, 120).minutes());
        }
        Move::Wait => {}
    }

    Ok(())
}

#[laravel::test]
async fn a_first_generated_history_tells_what_is_true_once_and_nothing_in_a_window(
    app: Application,
) -> laravel::Result<()> {
    generated_histories(&app, 1..=1).await
}

#[laravel::test]
async fn a_second_generated_history_tells_what_is_true_once_and_nothing_in_a_window(
    app: Application,
) -> laravel::Result<()> {
    generated_histories(&app, 2..=2).await
}

#[laravel::test]
async fn a_third_generated_history_tells_what_is_true_once_and_nothing_in_a_window(
    app: Application,
) -> laravel::Result<()> {
    generated_histories(&app, 3..=3).await
}

#[laravel::test]
#[ignore = "takes minutes; WINDOW_SEEDS says how many histories, 24 when it isn't set"]
async fn many_more_generated_histories_tell_what_is_true_once_and_nothing_in_a_window(
    app: Application,
) -> laravel::Result<()> {
    let seeds = std::env::var("WINDOW_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(24);

    generated_histories(&app, 4..=seeds).await
}

/// For every history of windows, pauses, a channel that comes and goes, and a shop that goes down and up: nothing
/// about the shop while a window covers it, what is still true once after it, and never what was solved in between
/// or told before.
async fn generated_histories(app: &Application, seeds: std::ops::RangeInclusive<u64>) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(app, &admin).await?;
    let (toko, lain) = two_sides().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut model = Model {
        site: 200,
        is_telegram_up: true,
        is_paused: false,
        last_word: None,
        told_down: None,
        outages: 0,
    };

    for seed in seeds {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for number in 0..=STEPS {
            let step = match number {
                STEPS => Move::Wait,
                _ => dice.pick(&MOVES).expect("there are moves"),
            };
            let context = format!("seed {seed}, step {number}, {step:?}");
            if number == STEPS {
                model.is_telegram_up = true;
            }
            let is_taken = model.is_telegram_up;
            let http = world(model.site, is_taken);
            if number == STEPS {
                let now = laravel::now().timestamp();
                for window in MaintenanceWindow::query().get().await? {
                    if window.ends_at > now {
                        app.delete(format!("/maintenance-windows/{}", window.id))
                            .acting_as(&admin)
                            .await
                            .assert_valid(&[]);
                    }
                }
                if model.is_paused {
                    take(app, &admin, &mut model, &mut dice, &toko, &lain, Move::Pause).await?;
                }
            }
            take(app, &admin, &mut model, &mut dice, &toko, &lain, step).await?;
            let before = told(&http);
            hear(&mut model, &before, is_taken, &toko, &context).await?;

            let mut seen = before.len();
            let rounds = if number == STEPS { 3 } else { 1 };
            for _ in 0..rounds {
                check_monitors().await?;
                ensure_planned_as_begun(&mut model, &toko, &context).await?;
                send_alerts().await?;
                let sent = told(&http);
                hear(&mut model, &sent[seen..], is_taken, &toko, &context).await?;
                seen = sent.len();
                ensure_caught_up(&model, &toko, &context).await?;
                app.travel(if number == STEPS { HOUR } else { MINUTE }.minutes());
            }
        }

        assert!(
            !is_anything_waiting().await?,
            "seed {seed}: something still waits at the end"
        );
    }

    Ok(())
}
