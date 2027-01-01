use std::io::ErrorKind;

use app::models::{Heartbeat, Process};
use laravel::db::{self, values};
use laravel::model::create;
use laravel::process::{self, FakeResult, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const NOW: &str = "2026-12-27T08:00:00Z";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn without_failed_jobs_table() -> Application {
    app::testing::configure()
        .with_env("DB_QUEUE_FAILED_TABLE", "no_such_jobs")
        .create()
}

/// Both programs answer, each where the real one does.
fn programs() -> ProcessFake {
    programs_with(
        process::result().error_output("OpenSSH_9.9p1, OpenSSL 3.4.0\n"),
        process::result().output("rclone v1.76.1\n- os/version: debian 13\n"),
    )
}

fn programs_with(ssh: FakeResult, rclone: FakeResult) -> ProcessFake {
    process::fake()
        .with("ssh -V", ssh)
        .with("rclone version", rclone)
        .prevent_stray_processes()
}

async fn beats(process: Process, since: &str, last: &str) -> laravel::Result<()> {
    create!(Heartbeat {
        process,
        running_since: at(since),
        beat_at: at(last),
    })
    .await?;

    Ok(())
}

/// What was told as one line of JSON, which the exit code agrees with.
async fn examine(app: &Application) -> Value {
    let printed = app.command("doctor --json").await;
    let output = printed.output().trim().to_owned();
    assert_eq!(output.lines().count(), 1, "{output}");
    let told: Value = serde_json::from_str(&output).expect("the output is JSON");
    match told["ok"] == true {
        true => printed.assert_successful(),
        false => printed.assert_exit_code(1),
    };

    told
}

fn status<'a>(told: &'a Value, name: &str) -> &'a str {
    told["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|check| check["name"] == name)
        .and_then(|check| check["status"].as_str())
        .unwrap_or_default()
}

#[laravel::test]
async fn a_healthy_layer8_passes_every_check(app: Application) -> laravel::Result<()> {
    let _programs = programs();
    app.travel_to(at(NOW));
    for process in [Process::Web, Process::Worker, Process::Copier, Process::Scheduler] {
        beats(process, "2026-12-27T07:00:00Z", "2026-12-27T07:59:30Z").await?;
    }

    let told = examine(&app).await;
    let checks = told["checks"].as_array().expect("the checks are a list");
    let names: Vec<&str> = checks.iter().filter_map(|check| check["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "database",
            "ssh",
            "rclone",
            "storage_app",
            "storage_logs",
            "web",
            "worker",
            "copier",
            "scheduler",
            "failed_jobs"
        ]
    );
    assert_eq!(told["ok"], true);
    assert!(checks.iter().all(|check| check["status"] == "ok"), "{told}");
    assert_eq!(checks[1]["detail"], "OpenSSH_9.9p1, OpenSSL 3.4.0");
    assert_eq!(checks[2]["detail"], "rclone v1.76.1");

    app.command("doctor")
        .await
        .assert_successful()
        .assert_output_contains("Yang diperiksa")
        .assert_output_contains("Proses scheduler")
        .assert_output_contains("Berjalan sejak 2026-12-27 07:00 UTC.");

    Ok(())
}

#[laravel::test]
async fn processes_that_nobody_can_vouch_for_are_unknown(app: Application) -> laravel::Result<()> {
    let _programs = programs();
    app.travel_to(at(NOW));

    let told = examine(&app).await;
    assert_eq!(told["ok"], true);
    for name in ["web", "worker", "copier", "scheduler"] {
        assert_eq!(status(&told, name), "unavailable", "{name}");
    }

    // One that only just started can't tell whether the others were off with it...
    beats(Process::Web, "2026-12-27T07:58:00Z", "2026-12-27T07:59:30Z").await?;
    beats(Process::Scheduler, "2026-12-26T07:00:00Z", "2026-12-26T09:00:00Z").await?;
    let told = examine(&app).await;
    assert_eq!(status(&told, "web"), "ok");
    assert_eq!(status(&told, "scheduler"), "unavailable");

    Ok(())
}

#[laravel::test]
async fn a_process_that_stopped_while_another_ran_fails(app: Application) -> laravel::Result<()> {
    let _programs = programs();
    app.travel_to(at(NOW));
    beats(Process::Web, "2026-12-27T07:00:00Z", "2026-12-27T07:59:30Z").await?;
    beats(Process::Scheduler, "2026-12-26T07:00:00Z", "2026-12-27T07:10:00Z").await?;

    let told = examine(&app).await;
    assert_eq!(told["ok"], false);
    for (name, expected) in [
        ("web", "ok"),
        ("worker", "failed"),
        ("copier", "unavailable"),
        ("scheduler", "failed"),
    ] {
        assert_eq!(status(&told, name), expected, "{name}");
    }

    beats(Process::Copier, "2026-12-26T07:00:00Z", "2026-12-27T07:10:00Z").await?;
    assert_eq!(status(&examine(&app).await, "copier"), "failed");

    Ok(())
}

#[laravel::test]
async fn programs_that_are_missing_are_told_apart_and_never_installed(app: Application) -> laravel::Result<()> {
    let missing = || process::result().failed_to_start(ErrorKind::NotFound);

    {
        let processes = programs_with(process::result().error_output("OpenSSH_9.9p1\n"), missing());
        let told = examine(&app).await;
        assert_eq!((status(&told, "ssh"), status(&told, "rclone")), ("ok", "warning"));
        assert_eq!(told["ok"], true);
        processes.assert_ran_in_order(["ssh -V", "rclone version"]);
    }

    for broken in [missing(), process::result().exit_code(1), process::result().timed_out()] {
        let _programs = programs_with(broken, process::result().output("rclone v1.76.1\n"));
        let told = examine(&app).await;
        assert_eq!((status(&told, "ssh"), status(&told, "rclone")), ("failed", "ok"));
        assert_eq!(told["ok"], false);
    }

    Ok(())
}

#[laravel::test]
async fn failed_jobs_are_counted_without_what_they_hold(app: Application) -> laravel::Result<()> {
    let _programs = programs();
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

    let told = examine(&app).await;
    assert_eq!(status(&told, "failed_jobs"), "warning");
    assert_eq!(told["ok"], true);
    assert!(!told.to_string().contains("rahasia"), "{told}");

    Ok(())
}

#[laravel::test(app = without_failed_jobs_table)]
async fn one_check_that_fails_stops_none_of_the_others(app: Application) -> laravel::Result<()> {
    let _programs = programs();

    let told = examine(&app).await;
    assert_eq!(status(&told, "failed_jobs"), "failed");
    assert_eq!(told["ok"], false);
    for name in ["database", "ssh", "rclone", "storage_app", "storage_logs"] {
        assert_eq!(status(&told, name), "ok", "{name}: {told}");
    }

    Ok(())
}
