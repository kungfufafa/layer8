use std::io::Write;

use laravel::config::queue::FailedJobs;
use laravel::console::{Console, command};
use laravel::prelude::*;
use laravel::process::Process as Program;
use laravel::time::Timestamp;
use laravel::{db, lang, task};
use serde::Serialize;
use serde_json::json;
use tempfile::NamedTempFile;

use crate::models::{Heartbeat, Process};
use crate::support::rclone;

const PROCESSES: [(Process, &str); 4] = [
    (Process::Web, "web"),
    (Process::Worker, "worker"),
    (Process::Copier, "copier"),
    (Process::Scheduler, "scheduler"),
];

#[derive(Serialize)]
struct Check {
    name: &'static str,
    status: Status,
    detail: String,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    /// Layer8 runs, but something in it needs a look.
    Warning,
    Failed,
    /// It can't be told from here, which says nothing about how it does.
    Unavailable,
}

/// Check what Layer8 needs to run: its database, ssh, rclone, storage folders, processes, and failed jobs.
/// Exits with 1 when something failed.
#[command("doctor")]
async fn doctor(
    /// Print one line of JSON, for scripts.
    #[arg(long)]
    json: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let (database, ssh, rclone, processes, jobs) = task::join!(
        check_database(),
        check_ssh(),
        check_rclone(),
        check_processes(),
        check_jobs()
    );
    let mut checks = vec![database, ssh, rclone, check_folder("app"), check_folder("logs")];
    checks.extend(processes);
    checks.push(jobs);
    let is_ok = checks.iter().all(|check| check.status != Status::Failed);

    if json {
        console.line(json!({ "ok": is_ok, "checks": checks }).to_string());
    } else {
        console.table(
            [lang::get!("Checked"), lang::get!("Status"), lang::get!("Result")],
            checks
                .iter()
                .map(|check| [label(check.name), check.status.label(), check.detail.clone()]),
        );
    }

    Ok(u8::from(!is_ok))
}

impl Check {
    fn new(name: &'static str, status: Status, detail: String) -> Self {
        Self { name, status, detail }
    }
}

impl Status {
    fn label(self) -> String {
        match self {
            Self::Ok => lang::get!("Fine"),
            Self::Warning => lang::get!("Needs attention"),
            Self::Failed => lang::get!("Failed"),
            Self::Unavailable => lang::get!("Unknown"),
        }
    }
}

fn label(name: &str) -> String {
    match name {
        "database" => lang::get!("Database"),
        "storage_app" => "storage/app".to_owned(),
        "storage_logs" => "storage/logs".to_owned(),
        "web" => lang::get!("Web process"),
        "worker" => lang::get!("Worker process"),
        "copier" => lang::get!("Copier process"),
        "scheduler" => lang::get!("Scheduler process"),
        "failed_jobs" => lang::get!("Failed jobs"),
        name => name.to_owned(),
    }
}

async fn check_database() -> Check {
    match db::query!("SELECT 1").statement().await {
        Ok(_) => Check::new("database", Status::Ok, lang::get!("It answers.")),
        Err(error) => Check::new("database", Status::Failed, unreadable(&error)),
    }
}

async fn check_ssh() -> Check {
    let answer = Program::new(["ssh", "-V"]).timeout(5.seconds()).run().await;

    match answer {
        Ok(answer) if answer.successful() => {
            // OpenSSH tells its version where others tell errors...
            let (told, output) = (answer.error_output(), answer.output());
            let version = told.lines().chain(output.lines()).next().unwrap_or_default();

            Check::new("ssh", Status::Ok, version.trim().to_owned())
        }
        _ => Check::new(
            "ssh",
            Status::Failed,
            lang::get!("The ssh program doesn't run, so servers can't be read or backed up. Install OpenSSH."),
        ),
    }
}

async fn check_rclone() -> Check {
    match rclone::version().await {
        Some(version) => Check::new("rclone", Status::Ok, version),
        None => Check::new(
            "rclone",
            Status::Warning,
            lang::get!("It doesn't run, and backups and storages need it. Install it with rclone:install."),
        ),
    }
}

fn check_folder(folder: &str) -> Check {
    let name = match folder {
        "app" => "storage_app",
        _ => "storage_logs",
    };
    let written = NamedTempFile::new_in(laravel::config().app.storage_path(folder)).and_then(|mut file| {
        file.write_all(b"1")?;
        file.close()
    });

    match written {
        Ok(()) => Check::new(name, Status::Ok, lang::get!("Files can be written there.")),
        Err(error) => Check::new(
            name,
            Status::Failed,
            lang::get!("Files can't be written there: :reason", reason = error),
        ),
    }
}

async fn check_processes() -> Vec<Check> {
    let heartbeats = match Heartbeat::query().get().await {
        Ok(heartbeats) => heartbeats,
        Err(error) => {
            return PROCESSES
                .iter()
                .map(|(_, name)| Check::new(name, Status::Failed, unreadable(&error)))
                .collect();
        }
    };
    let stopped = Process::stopped(&heartbeats);

    PROCESSES
        .iter()
        .map(|(process, name)| {
            let heartbeat = heartbeats.iter().find(|heartbeat| heartbeat.process == *process);
            let is_stopped = stopped.contains(process);

            let (status, detail) = match heartbeat {
                Some(heartbeat) if heartbeat.is_recent() => (
                    Status::Ok,
                    lang::get!("It runs since :since.", since = utc(heartbeat.running_since)),
                ),
                Some(heartbeat) if is_stopped => (
                    Status::Failed,
                    lang::get!(
                        "It stopped. Its last sign of life was at :time. Start it with layer8 :command.",
                        time = utc(heartbeat.beat_at),
                        command = process.command()
                    ),
                ),
                None if is_stopped => (
                    Status::Failed,
                    lang::get!(
                        "It never ran. Start it with layer8 :command.",
                        command = process.command()
                    ),
                ),
                None if *process == Process::Copier => (
                    Status::Unavailable,
                    lang::get!("It never ran. Only copies between storages need it."),
                ),
                _ => (
                    Status::Unavailable,
                    lang::get!("This can be told once one of the processes has run for 5 minutes."),
                ),
            };

            Check::new(name, status, detail)
        })
        .collect()
}

async fn check_jobs() -> Check {
    let FailedJobs::Database(failed) = &laravel::config().queue.failed else {
        return Check::new(
            "failed_jobs",
            Status::Unavailable,
            lang::get!("Jobs that fail aren't kept."),
        );
    };
    let table = db::table(failed.table.as_str());
    let table = match &failed.connection {
        Some(connection) => table.connection(connection),
        None => table,
    };

    match table.count().await {
        Ok(0) => Check::new("failed_jobs", Status::Ok, lang::get!("No job failed for good.")),
        Ok(count) => Check::new(
            "failed_jobs",
            Status::Warning,
            lang::get!(
                ":count jobs failed for good. See them with queue:failed.",
                count = count
            ),
        ),
        Err(error) => Check::new("failed_jobs", Status::Failed, unreadable(&error)),
    }
}

fn unreadable(error: &laravel::Error) -> String {
    lang::get!("It can't be read: :reason", reason = error)
}

fn utc(at: Timestamp) -> String {
    at.format("%Y-%m-%d %H:%M UTC").to_string()
}
