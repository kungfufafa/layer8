//! How Layer8 itself is doing, in the text that Prometheus reads. It names no client and no item: every
//! label is written here, so the token opens nothing of the inventory.

use std::collections::HashSet;
use std::fmt::{Display, Write};

use laravel::config::queue::FailedJobs;
use laravel::http::header::{CONTENT_TYPE, WWW_AUTHENTICATE};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{cache, db, queue};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;

use crate::config::services::Metrics;
use crate::graph::{Graph, Severity, admin_problems};
use crate::http::middleware::answers_by_class;
use crate::models::{
    Backup, BackupDestination, BackupPlan, BackupStatus, Heartbeat, Process, SelfBackup, SelfBackupPlan,
};

const PROCESSES: [(Process, &str); 4] = [
    (Process::Scheduler, "scheduler"),
    (Process::Worker, "worker"),
    (Process::Copier, "copier"),
    (Process::Web, "web"),
];

const SEVERITIES: [(Severity, &str); 3] = [
    (Severity::Error, "error"),
    (Severity::Warning, "warning"),
    (Severity::Info, "info"),
];

pub async fn index(request: Request) -> laravel::Result<Response> {
    let Some(token) = laravel::config().section::<Metrics>().token.clone() else {
        laravel::abort!(404);
    };
    if !request.bearer_token().is_some_and(|given| is_same(given, &token)) {
        return Ok((StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response());
    }

    let mut text = Text::default();
    let problems = problems_by_severity().await?;
    text.family("layer8_problems", "gauge", "Problems on the Masalah page, by severity.");
    for ((_, severity), count) in SEVERITIES.iter().zip(problems) {
        text.sample("layer8_problems", &[("severity", *severity)], count);
    }
    backups(&mut text).await?;
    storages(&mut text).await?;
    jobs(&mut text).await?;
    beats(&mut text).await?;
    text.family(
        "layer8_http_requests_total",
        "counter",
        "Answers of the web process since it started, by status class, besides /up.",
    );
    for (class, count) in ["1xx", "2xx", "3xx", "4xx", "5xx"].into_iter().zip(answers_by_class()) {
        text.sample("layer8_http_requests_total", &[("class", class)], count);
    }

    Ok(([(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], text.0).into_response())
}

/// Hashed first, so that neither the time nor the length of the comparison tells anything about the token.
fn is_same(given: &str, token: &str) -> bool {
    Sha256::digest(given).ct_eq(&Sha256::digest(token)).into()
}

static COUNTING: Mutex<()> = Mutex::const_new(());

/// Kept for a minute, because it reads the whole inventory. Concurrent scrapes wait in-process, and a stale
/// distributed lock left by a killed process falls back to counting directly instead of returning 423 HTML.
async fn problems_by_severity() -> laravel::Result<[u64; 3]> {
    if let Some(counts) = cache::get("metrics:problems").await? {
        return Ok(counts);
    }

    let _guard = COUNTING.lock().await;
    if let Some(counts) = cache::get("metrics:problems").await? {
        return Ok(counts);
    }

    let counted = cache::lock("metrics:counting-problems", 15.seconds())?
        .block(2.seconds())
        .get(async || cache::remember("metrics:problems", 1.minutes(), count_problems).await)
        .await;

    match counted {
        Ok(counts) => Ok(counts),
        Err(error) if error.is::<cache::LockTimeout>() => {
            if let Some(counts) = cache::get("metrics:problems").await? {
                return Ok(counts);
            }
            let counts = count_problems().await?;
            cache::put("metrics:problems", counts, 1.minutes()).await?;
            Ok(counts)
        }
        Err(error) => Err(error),
    }
}

async fn count_problems() -> laravel::Result<[u64; 3]> {
    let graph = Graph::load_with_ages().await?;
    let severities: Vec<Severity> = graph
        .problems(&graph.paths())
        .iter()
        .map(|problem| problem.severity)
        .chain(admin_problems(&graph).await?.iter().map(|problem| problem.severity))
        .collect();

    Ok(SEVERITIES.map(|(severity, _)| severities.iter().filter(|each| **each == severity).count() as u64))
}

struct Backups {
    running: u64,
    /// How the latest finished backup of each plan ended.
    latest: Vec<BackupStatus>,
    /// Of the plan that has waited longest since its last good one.
    last_good: Option<Timestamp>,
}

async fn backups(text: &mut Text) -> laravel::Result<()> {
    let kinds = [
        ("inventory", inventory_backups().await?),
        ("layer8", own_backups().await?),
    ];

    text.family(
        "layer8_backups",
        "gauge",
        "Backups that run now, and how the latest finished backup of each plan ended.",
    );
    for (kind, backups) in &kinds {
        let kind = *kind;
        let ended = |status| backups.latest.iter().filter(|each| **each == status).count();
        text.sample(
            "layer8_backups",
            &[("kind", kind), ("state", "running")],
            backups.running,
        );
        text.sample(
            "layer8_backups",
            &[("kind", kind), ("state", "succeeded")],
            ended(BackupStatus::Succeeded),
        );
        text.sample(
            "layer8_backups",
            &[("kind", kind), ("state", "failed")],
            ended(BackupStatus::Failed),
        );
    }

    text.family(
        "layer8_backup_last_success_age_seconds",
        "gauge",
        "Seconds since the last good backup, of the plan that has waited longest for one.",
    );
    for (kind, backups) in &kinds {
        if let Some(at) = backups.last_good {
            text.sample("layer8_backup_last_success_age_seconds", &[("kind", *kind)], age(at));
        }
    }

    Ok(())
}

async fn inventory_backups() -> laravel::Result<Backups> {
    let plans: HashSet<u64> = BackupPlan::query().get().await?.iter().map(|plan| plan.id).collect();
    let good: Vec<Backup> = db::query!(
        "SELECT * FROM (
             SELECT backups.*, row_number() OVER (PARTITION BY backup_plan_id ORDER BY started_at DESC, id DESC) AS nth
             FROM backups WHERE status = 'succeeded'
         ) AS good WHERE nth = 1"
    )
    .select_as()
    .await?;

    Ok(Backups {
        running: Backup::query()
            .filter(Backup::status.eq(BackupStatus::Running))
            .count()
            .await?,
        latest: Backup::latest_finished()
            .await?
            .iter()
            .filter(|backup| plans.contains(&backup.backup_plan_id))
            .map(|backup| backup.status)
            .collect(),
        last_good: good
            .iter()
            .filter(|backup| plans.contains(&backup.backup_plan_id))
            .filter_map(|backup| backup.finished_at)
            .min(),
    })
}

async fn own_backups() -> laravel::Result<Backups> {
    let has_plan = SelfBackupPlan::current().await?.is_some();
    let good = SelfBackup::query()
        .filter(SelfBackup::status.eq(BackupStatus::Succeeded))
        .latest(SelfBackup::started_at)
        .latest(SelfBackup::id)
        .first()
        .await?;

    Ok(Backups {
        running: SelfBackup::query()
            .filter(SelfBackup::status.eq(BackupStatus::Running))
            .count()
            .await?,
        latest: if has_plan {
            SelfBackup::latest_finished()
                .await?
                .map(|backup| backup.status)
                .into_iter()
                .collect()
        } else {
            Vec::new()
        },
        last_good: good.filter(|_| has_plan).and_then(|backup| backup.finished_at),
    })
}

/// In the states that the storage page shows.
async fn storages(text: &mut Text) -> laravel::Result<()> {
    let storages = BackupDestination::query().get().await?;
    let count = |checked: bool, failing: bool| {
        storages
            .iter()
            .filter(|storage| storage.checked_at.is_some() == checked && storage.failure.is_some() == failing)
            .count()
    };

    text.family("layer8_storages", "gauge", "Storages for backups, by state.");
    text.sample("layer8_storages", &[("state", "ready")], count(true, false));
    text.sample("layer8_storages", &[("state", "failing")], count(true, true));
    text.sample("layer8_storages", &[("state", "unusable")], count(false, true));
    text.sample("layer8_storages", &[("state", "unchecked")], count(false, false));

    Ok(())
}

async fn jobs(text: &mut Text) -> laravel::Result<()> {
    let config = &laravel::config().queue;
    let manager = queue::manager();
    let connection = manager.default_connection();
    let waiting = match config.connections.get(connection) {
        Some(queue) => manager.sizes(connection, queue.queue()).await?,
        None => None,
    };
    let failed = match &config.failed {
        FailedJobs::Database(failed) => {
            let table = db::table(failed.table.as_str());
            let table = match &failed.connection {
                Some(connection) => table.connection(connection),
                None => table,
            };
            Some(table.count().await?)
        }
        _ => None,
    };

    text.family(
        "layer8_jobs",
        "gauge",
        "Jobs that wait for a worker, and jobs that failed for good.",
    );
    if let Some(sizes) = waiting {
        text.sample("layer8_jobs", &[("state", "waiting")], sizes.pending);
    }
    if let Some(failed) = failed {
        text.sample("layer8_jobs", &[("state", "failed")], failed);
    }

    Ok(())
}

async fn beats(text: &mut Text) -> laravel::Result<()> {
    let heartbeats = Heartbeat::query().get().await?;
    let stopped = Process::stopped(&heartbeats);

    text.family(
        "layer8_process_stopped",
        "gauge",
        "1 for each process that has stopped or never ran, as the Masalah page tells it.",
    );
    for (process, label) in PROCESSES {
        text.sample(
            "layer8_process_stopped",
            &[("process", label)],
            u8::from(stopped.contains(&process)),
        );
    }

    text.family(
        "layer8_process_last_beat_age_seconds",
        "gauge",
        "Seconds since each process last gave a sign of life, which it does every minute.",
    );
    for (process, label) in PROCESSES {
        if let Some(beat) = heartbeats.iter().find(|beat| beat.process == process) {
            text.sample(
                "layer8_process_last_beat_age_seconds",
                &[("process", label)],
                age(beat.beat_at),
            );
        }
    }

    Ok(())
}

fn age(at: Timestamp) -> i64 {
    laravel::now().timestamp().duration_since(at).as_secs().max(0)
}

#[derive(Default)]
struct Text(String);

impl Text {
    fn family(&mut self, name: &str, kind: &str, help: &str) {
        let _ = writeln!(self.0, "# HELP {name} {help}\n# TYPE {name} {kind}");
    }

    /// The labels are `'static` so that no value from the database can become one.
    fn sample(&mut self, name: &str, labels: &[(&str, &'static str)], value: impl Display) {
        let labels: Vec<String> = labels
            .iter()
            .map(|(label, value)| format!("{label}=\"{value}\""))
            .collect();
        let _ = writeln!(self.0, "{name}{{{}}} {value}", labels.join(","));
    }
}
