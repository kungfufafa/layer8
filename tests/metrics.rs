use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use app::models::{
    Backup, BackupDestination, BackupPlan, BackupSource, BackupStatus, ComputeCategory, ComputeNode, DataStore,
    DestinationKind, Engine, Frequency, Heartbeat, Process, SelfBackup, SelfBackupPlan, User,
};
use app::sources::Place;
use laravel::db::{self, values};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use regex::Regex;
use serde_json::Value;

const TOKEN: &str = "7f3c2a9e5b1d4f6a8c0e2b4d6f8a1c3e";
const NOW: &str = "2026-12-27T08:00:00Z";

fn scraped() -> Application {
    app::testing::configure().with_env("METRICS_TOKEN", TOKEN).create()
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

async fn scrape(app: &Application) -> BTreeMap<String, f64> {
    let response = app.get("/metrics").token(TOKEN).await;
    response
        .assert_ok()
        .assert_header("content-type", "text/plain; version=0.0.4; charset=utf-8")
        .assert_header_missing("set-cookie");

    parse(&response.text())
}

/// Reads the text as strictly as `promtool check metrics`: every family has its help and type before its
/// samples, which follow each other; names and labels are valid; no series comes twice; and counters end in
/// `_total`.
fn parse(text: &str) -> BTreeMap<String, f64> {
    let help = Regex::new(r"^# HELP ([a-zA-Z_:][a-zA-Z0-9_:]*) \S.*$").expect("a pattern");
    let kind = Regex::new(r"^# TYPE ([a-zA-Z_:][a-zA-Z0-9_:]*) (counter|gauge)$").expect("a pattern");
    let sample = Regex::new(
        r#"^([a-zA-Z_:][a-zA-Z0-9_:]*)(\{[a-zA-Z_][a-zA-Z0-9_]*="[^"\\\n]*"(,[a-zA-Z_][a-zA-Z0-9_]*="[^"\\\n]*")*\})? (-?[0-9]+(\.[0-9]+)?)$"#,
    )
    .expect("a pattern");
    assert!(text.ends_with('\n'), "the text ends with a line break");

    let mut values = BTreeMap::new();
    let mut finished = BTreeSet::new();
    let mut family: Option<(String, Option<String>)> = None;

    for line in text.lines() {
        if let Some(found) = help.captures(line) {
            let name = found[1].to_owned();
            assert!(finished.insert(name.clone()), "{name} comes once");
            family = Some((name, None));
        } else if let Some(found) = kind.captures(line) {
            let Some((name, kind)) = &mut family else {
                panic!("{line} follows its help");
            };
            assert_eq!(&found[1], name, "{line} follows its help");
            assert!(kind.is_none(), "{name} has one type");
            assert_eq!(
                &found[2] == "counter",
                name.ends_with("_total"),
                "{name} ends in _total if it counts"
            );
            *kind = Some(found[2].to_owned());
        } else if let Some(found) = sample.captures(line) {
            let Some((name, Some(_))) = &family else {
                panic!("{line} follows a help and a type");
            };
            assert_eq!(&found[1], name, "{line} belongs to the family above it");
            let value = found[4].parse().expect("a number");
            assert!(
                values
                    .insert(line.rsplit_once(' ').unwrap_or_default().0.to_owned(), value)
                    .is_none(),
                "{line} comes once"
            );
        } else {
            panic!("{line:?} isn't a line of the Prometheus text format");
        }
    }

    values
}

async fn plan(data_store: &str, storage: &BackupDestination) -> laravel::Result<BackupPlan> {
    let server = create!(ComputeNode {
        name: format!("{data_store}-server"),
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: data_store,
        kind: "postgresql"
    })
    .await?;

    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: storage.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await
}

async fn back_up(plan: &BackupPlan, status: BackupStatus, started_at: &str) -> laravel::Result<Backup> {
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: plan.backup_destination_id,
        status,
        failure: (status == BackupStatus::Failed)
            .then(|| "pg_dump: password authentication failed for db-toko-rahasia".to_owned()),
        started_at: at(started_at),
        finished_at: (status != BackupStatus::Running).then(|| at(started_at)),
    })
    .await
}

async fn storage(name: &str, checked_at: Option<&str>, failure: Option<&str>) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind: DestinationKind::Sftp,
        config: "",
        checked_at: checked_at.map(at),
        failure: failure.map(str::to_owned),
        failing_since: failure.and(checked_at).map(|_| at("2026-12-26T00:00:00Z")),
    })
    .await
}

#[laravel::test]
async fn metrics_stay_closed_without_a_token(app: Application) {
    app.get("/metrics").token(TOKEN).await.assert_not_found();
}

#[laravel::test(app = scraped)]
async fn metrics_ask_for_the_token(app: Application) {
    for request in [
        app.get("/metrics"),
        app.get("/metrics").token("7f3c2a9e5b1d4f6a8c0e2b4d6f8a1c3"),
        app.get("/metrics").token(format!("{TOKEN}0")),
        app.get("/metrics").header("authorization", format!("Basic {TOKEN}")),
    ] {
        request
            .await
            .assert_status(401)
            .assert_header("www-authenticate", "Bearer")
            .assert_header_missing("set-cookie");
    }
}

#[laravel::test(app = scraped)]
async fn metrics_are_read_outside_of_the_login(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;

    app.get("/metrics").acting_as(&user).await.assert_status(401);
    scrape(&app).await;

    Ok(())
}

#[laravel::test(app = scraped)]
async fn metrics_tell_how_layer8_is_doing_and_name_nothing_of_it(app: Application) -> laravel::Result<()> {
    app.travel_to(at(NOW));
    let failing = storage(
        "Gudang Rahasia",
        Some("2026-12-27T07:00:00Z"),
        Some("connection refused by 10.9.8.7"),
    )
    .await?;
    let ready = storage("NAS Rahasia", Some("2026-12-27T07:00:00Z"), None).await?;
    storage("Drive Rahasia", None, None).await?;
    storage("S3 Rahasia", None, Some("bucket rahasia-bucket is missing")).await?;

    let shop = plan("db-toko-rahasia", &failing).await?;
    back_up(&shop, BackupStatus::Succeeded, "2026-12-27T05:00:00Z").await?;
    back_up(&shop, BackupStatus::Failed, "2026-12-27T07:00:00Z").await?;
    let blog = plan("db-blog-rahasia", &ready).await?;
    back_up(&blog, BackupStatus::Succeeded, "2026-12-27T06:00:00Z").await?;
    back_up(&blog, BackupStatus::Running, "2026-12-27T07:59:00Z").await?;
    plan("db-baru-rahasia", &ready).await?;

    create!(SelfBackupPlan {
        backup_destination_id: ready.id,
        frequency: Frequency::Daily,
        hour: 3,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    create!(SelfBackup {
        backup_destination_id: ready.id,
        status: BackupStatus::Succeeded,
        key_fingerprint: "rahasia",
        started_at: at("2026-12-27T03:00:00Z"),
        finished_at: at("2026-12-27T03:00:00Z"),
    })
    .await?;

    db::table("failed_jobs")
        .insert(values! {
            job_id: "0b0c7c1e-6a43-4c1b-9d55-3f2f0f6b7a11",
            connection: "database",
            queue: "default",
            payload: "{\"rahasia\":true}",
            error: "rahasia",
            failed_at: at(NOW),
        })
        .await?;
    Heartbeat::record(Process::Web).await?;
    app.travel(90.seconds());

    let response = app.get("/metrics").token(TOKEN).await;
    assert!(
        !response.text().to_lowercase().contains("rahasia"),
        "{}",
        response.text()
    );
    assert!(!response.text().contains("10.9.8.7"));

    let metrics = parse(&response.text());
    let expected = [
        (r#"layer8_backups{kind="inventory",state="running"}"#, 1.0),
        (r#"layer8_backups{kind="inventory",state="succeeded"}"#, 1.0),
        (r#"layer8_backups{kind="inventory",state="failed"}"#, 1.0),
        (r#"layer8_backups{kind="layer8",state="running"}"#, 0.0),
        (r#"layer8_backups{kind="layer8",state="succeeded"}"#, 1.0),
        (r#"layer8_backups{kind="layer8",state="failed"}"#, 0.0),
        (
            r#"layer8_backup_last_success_age_seconds{kind="inventory"}"#,
            3.0 * 3600.0 + 90.0,
        ),
        (
            r#"layer8_backup_last_success_age_seconds{kind="layer8"}"#,
            5.0 * 3600.0 + 90.0,
        ),
        (r#"layer8_storages{state="ready"}"#, 1.0),
        (r#"layer8_storages{state="failing"}"#, 1.0),
        (r#"layer8_storages{state="unusable"}"#, 1.0),
        (r#"layer8_storages{state="unchecked"}"#, 1.0),
        (r#"layer8_jobs{state="waiting"}"#, 0.0),
        (r#"layer8_jobs{state="failed"}"#, 1.0),
        (r#"layer8_process_last_beat_age_seconds{process="web"}"#, 90.0),
    ];
    for (series, value) in expected {
        assert_eq!(metrics.get(series), Some(&value), "{series}");
    }
    assert!(!metrics.contains_key(r#"layer8_process_last_beat_age_seconds{process="worker"}"#));

    let admin = User::factory().create().await?;
    let page = app.get("/problems").acting_as(&admin).await.assert_inertia();
    let severities: Vec<&str> = ["problems", "admin_problems"]
        .iter()
        .filter_map(|prop| page.prop(prop).and_then(Value::as_array))
        .flatten()
        .filter_map(|problem| problem["severity"].as_str())
        .collect();
    assert!(severities.contains(&"error"));
    for severity in ["error", "warning", "info"] {
        let shown = severities.iter().filter(|each| **each == severity).count() as f64;
        let series = format!(r#"layer8_problems{{severity="{severity}"}}"#);
        assert_eq!(metrics.get(&series), Some(&shown), "{series}");
    }

    Ok(())
}

#[laravel::test(app = scraped)]
async fn problems_are_counted_anew_after_a_minute(app: Application) -> laravel::Result<()> {
    let errors = r#"layer8_problems{severity="error"}"#;
    assert_eq!(scrape(&app).await.get(errors), Some(&0.0));

    storage("NAS", Some("2026-12-27T07:00:00Z"), Some("connection refused")).await?;
    app.travel(59.seconds());
    assert_eq!(scrape(&app).await.get(errors), Some(&0.0));
    assert_eq!(
        scrape(&app).await.get(r#"layer8_storages{state="failing"}"#),
        Some(&1.0)
    );

    app.travel(2.seconds());
    assert_eq!(scrape(&app).await.get(errors), Some(&1.0));

    Ok(())
}

#[laravel::test(app = scraped)]
async fn scrapes_that_come_together_read_the_inventory_once(app: Application) {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    db::listen(move |query| {
        if query.sql.contains("graph_kinds") {
            counted.fetch_add(1, Ordering::Relaxed);
        }
    });

    tokio::join!(
        scrape(&app),
        scrape(&app),
        scrape(&app),
        scrape(&app),
        scrape(&app),
        scrape(&app)
    );

    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[laravel::test(app = scraped)]
async fn a_process_that_never_ran_is_stopped_as_on_the_problems_page(app: Application) -> laravel::Result<()> {
    app.travel_to(at(NOW));
    create!(Heartbeat {
        process: Process::Web,
        running_since: at("2026-12-27T07:50:00Z"),
        beat_at: at("2026-12-27T07:59:30Z"),
    })
    .await?;
    create!(Heartbeat {
        process: Process::Scheduler,
        running_since: at("2026-12-26T07:00:00Z"),
        beat_at: at("2026-12-27T07:00:00Z"),
    })
    .await?;

    let metrics = scrape(&app).await;
    for (process, stopped) in [("scheduler", 1.0), ("worker", 1.0), ("copier", 0.0), ("web", 0.0)] {
        let series = format!(r#"layer8_process_stopped{{process="{process}"}}"#);
        assert_eq!(metrics.get(&series), Some(&stopped), "{series}");
    }

    Ok(())
}

#[laravel::test(app = scraped)]
async fn requests_are_counted_by_the_class_of_their_answer(app: Application) {
    let not_found = r#"layer8_http_requests_total{class="4xx"}"#;
    let before = scrape(&app).await[not_found];

    app.get("/api/nowhere").await.assert_not_found();
    app.get("/metrics").await.assert_status(401);
    app.get("/api/v1/inventory").token("l8_wrong").await.assert_status(401);

    assert!(scrape(&app).await[not_found] >= before + 3.0);
}

#[laravel::test(app = scraped)]
async fn a_stale_lock_from_a_dead_process_does_not_hang_or_return_423(app: Application) -> laravel::Result<()> {
    let stale = laravel::cache::lock("metrics:counting-problems", 1.minutes())?;
    assert!(stale.acquire().await?);

    let started = std::time::Instant::now();
    let metrics = scrape(&app).await;

    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(metrics.get(r#"layer8_problems{severity="error"}"#), Some(&0.0));

    Ok(())
}
