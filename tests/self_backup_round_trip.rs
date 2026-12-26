//! Backs Layer8's own database up and restores it for real, with the programs of its engine. Only the
//! storage is a folder that stands in for `rclone`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use app::models::{BackupDestination, BackupStatus, ComputeCategory, ComputeNode, DestinationKind, SelfBackup, User};
use app::support::own_database::{Database, Engine};
use laravel::model::create;
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::{crypt, db};
use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = "[lokal]\ntype = local\n";

/// What the programs of PostgreSQL read their login from.
const POSTGRES_ENV: [&str; 9] = [
    "PGUSER",
    "PGPASSWORD",
    "PGHOST",
    "PGPORT",
    "PGDATABASE",
    "PGSSLMODE",
    "PGSSLROOTCERT",
    "PGSSLCERT",
    "PGSSLKEY",
];

/// A database next to the one of the other tests, because what this one writes is committed.
fn own_database() -> Application {
    app::testing::without_rollback()
        .with_env("DATABASE_URL", round_trip_url())
        .create()
}

fn round_trip_url() -> String {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();

    match url.split_once("://") {
        Some((scheme, rest)) if !scheme.starts_with("sqlite") => {
            let server = rest.split_once('/').map_or(rest, |(server, _)| server);

            format!("{scheme}://{server}/layer8_round_trip")
        }
        _ => {
            let file = std::env::temp_dir().join(format!("layer8-round-trip-{}.sqlite", std::process::id()));
            let _ = fs::remove_file(&file);

            format!("sqlite://{}?mode=rwc", file.display().to_string().replace('\\', "/"))
        }
    }
}

/// Lets the programs of the database run, and keeps what `rclone` would keep in a folder.
fn programs(folder: &Path) -> ProcessFake {
    let folder = folder.to_owned();
    let mut fake = process::fake().with("rclone *", move |process: &Invocation| rclone(&folder, process));

    for program in ["pg_dump", "psql", "mysqldump", "mysql", "mariadb-dump", "mariadb"] {
        fake = fake.with(&format!("{program} *"), run);
    }

    fake.prevent_stray_processes()
}

/// Runs a program for real, because a fake doesn't let anything through.
fn run(process: &Invocation) -> FakeResult {
    let mut command = Command::new(process.program());
    command.args(process.arguments());

    for name in POSTGRES_ENV {
        if let Some(value) = process.env(name) {
            command.env(name, value);
        }
    }

    let output = command.output().expect("the program of the database is installed");

    process::result()
        .output(output.stdout)
        .error_output(output.stderr)
        .exit_code(output.status.code().unwrap_or(1))
}

fn rclone(folder: &Path, process: &Invocation) -> FakeResult {
    let arguments: Vec<String> = process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let at = |path: &str| path.strip_prefix("lokal:").map(|path| folder.join(path));
    let local = |path: &str| at(path).unwrap_or_else(|| PathBuf::from(path));
    let missing = || {
        process::result()
            .exit_code(1)
            .error_output("ERROR : directory not found")
    };

    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["copyto", from, to] | ["moveto", from, to] => {
            let to = local(to);
            fs::create_dir_all(to.parent().expect("a file is in a folder")).expect("the folder can be made");
            fs::copy(local(from), &to).expect("the file can be copied");

            if arguments[0] == "moveto" {
                fs::remove_file(local(from)).expect("the file can be moved");
            }

            process::result()
        }
        ["lsjson", "--stat", target] => {
            let size = fs::metadata(local(target)).expect("the file is there").len();

            process::result().output(json!({ "Size": size }).to_string())
        }
        ["lsjson", "--files-only", target] => match fs::read_dir(local(target)) {
            Ok(entries) => {
                let files: Vec<Value> = entries
                    .map(|entry| entry.expect("the folder can be read"))
                    .map(|entry| json!({ "Name": entry.file_name().to_string_lossy(), "Size": entry.metadata().unwrap().len() }))
                    .collect();

                process::result().output(json!(files).to_string())
            }
            Err(_) => missing(),
        },
        ["deletefile", target] => fs::remove_file(local(target)).map_or_else(|_| missing(), |()| process::result()),
        ["delete", _, "--include", "*.partial", "--min-age", "1d"] => process::result(),
        _ => panic!("unexpected: {}", process.command()),
    }
}

/// A backup that looks complete, but fails halfway through restoring it.
fn broken_backup(engine: Engine) -> Vec<u8> {
    let (start, end) = match engine {
        Engine::Sqlite => return [b"SQLite format 3\0".as_slice(), &[0; 4080]].concat(),
        Engine::Postgres => (
            "--\n-- PostgreSQL database dump\n--\n",
            "--\n-- PostgreSQL database dump complete\n--\n",
        ),
        Engine::Mysql => (
            "-- MySQL dump 10.13  Distrib 8.4.0, for Linux (x86_64)\n",
            "-- Dump completed on 2026-12-26 10:00:00\n",
        ),
        Engine::Mariadb => (
            "-- MariaDB dump 10.19-11.8.2-MariaDB, for Linux (x86_64)\n",
            "-- Dump completed on 2026-12-26 10:00:00\n",
        ),
    };

    format!("{start}CREATE TABLE halfway (id integer);\nSELECT * FROM nowhere;\n{end}").into_bytes()
}

/// The copies that restores keep of the database as it was before.
fn previous_copies() -> BTreeSet<PathBuf> {
    let folder = laravel::config().app.storage_path("app/restore");

    fs::read_dir(folder)
        .map(|entries| entries.filter_map(|entry| Some(entry.ok()?.path())).collect())
        .unwrap_or_default()
}

/// The rows that a backup must bring back.
async fn rows() -> laravel::Result<Value> {
    Ok(json!({
        "users": User::query().order_by(User::id).get().await?,
        "servers": ComputeNode::query().order_by(ComputeNode::id).get().await?,
        "storages": BackupDestination::query().order_by(BackupDestination::id).get().await?,
    }))
}

#[laravel::test(app = own_database)]
async fn layer8_comes_back_from_its_own_backup(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let folder = TempDir::new()?;
    let _programs = programs(folder.path());

    User::factory().create().await?;
    for name in ["vps-1", "vps-2", "nas"] {
        create!(ComputeNode {
            name,
            category: ComputeCategory::Host
        })
        .await?;
    }
    let storage = create!(BackupDestination {
        name: "Lokal",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(CONFIG)?,
    })
    .await?;
    let kept = rows().await?;
    let earlier_copies = previous_copies();

    app.command("db:backup --storage=Lokal").await.assert_successful();
    let names: Vec<String> = fs::read_dir(folder.path().join("layer8"))?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<_>>()?;
    let [name] = &names[..] else {
        panic!("one backup is kept, not {names:?}");
    };
    app.command("db:backups --storage=Lokal")
        .await
        .assert_successful()
        .assert_output_contains(name)
        .assert_output_contains("(APP_KEY)");

    ComputeNode::query().delete().await?;
    User::factory().create().await?;
    db::query!("CREATE TABLE leftovers (id integer)").statement().await?;

    app.command(&format!("db:restore {name} --storage=Lokal"))
        .await
        .assert_exit_code(1);
    assert_eq!(ComputeNode::query().count().await?, 0);

    app.command(&format!("db:restore {name} --storage=Lokal --force"))
        .await
        .assert_successful();

    assert_eq!(rows().await?, kept);
    assert!(!db::default_connection()?.schema().has_table("leftovers").await?);
    let storage = BackupDestination::find_or_fail(storage.id).await?;
    assert_eq!(storage.decrypted()?, CONFIG);
    let backup = SelfBackup::latest().await?.expect("the backup is in its own copy");
    assert_eq!(backup.status, BackupStatus::Succeeded);
    assert_eq!(backup.path.as_deref(), Some(format!("layer8/{name}").as_str()));

    let restored = rows().await?;
    let broken = folder.path().join("broken.sql");
    fs::write(
        &broken,
        broken_backup(Database::current().expect("the database is known").engine),
    )?;
    app.command_args(["db:restore", &broken.display().to_string(), "--force"])
        .await
        .assert_exit_code(1);
    assert_eq!(rows().await?, restored);
    assert!(!db::default_connection()?.schema().has_table("halfway").await?);

    let copies: Vec<PathBuf> = previous_copies().difference(&earlier_copies).cloned().collect();
    assert!(!copies.is_empty(), "the database is copied before it's replaced");
    for copy in copies {
        fs::remove_file(copy)?;
    }

    Ok(())
}
