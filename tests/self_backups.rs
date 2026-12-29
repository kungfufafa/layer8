use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use app::actions::{begin_self_backup, send_alerts, start_due_self_backup};
use app::graph::{Graph, ProblemCode, SelfBackupState};
use app::models::{
    Access, BackupDestination, BackupPlace, BackupStatus, DestinationKind, Frequency, Heartbeat, Process, SelfBackup,
    SelfBackupPlan, User,
};
use app::support::credentials;
use app::support::own_database::{Database, Dump, Engine};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use laravel::cache;
use laravel::config::database::ConnectionConfig;
use laravel::console::Signal;
use laravel::crypt::{self, Cipher, Encrypter};
use laravel::db::{self, AssertSqlSafe};
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;
use tempfile::TempDir;

const TELEGRAM: &str = "api.telegram.org/*";

const OTHER_KEY: &str = "base64:AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM=";

/// Migrations of Layer8: one that every application of Laravel for Rust has, and one of Layer8's own.
const LAYER8: [&str; 2] = [
    "0001_01_01_000000_create_users_table",
    "2026_12_26_130001_create_self_backups_table",
];

/// What the dump programs write, which is complete although nothing is in it.
const DUMPS: [(&str, &str); 3] = [
    (
        "pg_dump *",
        "--\n-- PostgreSQL database dump\n--\n\n--\n-- PostgreSQL database dump complete\n--\n",
    ),
    (
        "mysqldump *",
        "-- MySQL dump 10.13  Distrib 8.4.0, for Linux (x86_64)\n-- Dump completed on 2026-12-26\n",
    ),
    (
        "mariadb-dump *",
        "-- MariaDB dump 10.19-11.8.2-MariaDB, for Linux (x86_64)\n-- Dump completed on 2026-12-26\n",
    ),
];

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

async fn engine() -> Engine {
    Database::current().await.expect("the database is known").engine
}

async fn storage(name: &str) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(&format!("[{name}]\ntype = local\n"))?,
        checked_at: laravel::now().timestamp(),
    })
    .await
}

async fn plan(storage: &BackupDestination) -> laravel::Result<SelfBackupPlan> {
    create!(SelfBackupPlan {
        backup_destination_id: storage.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await
}

async fn backup(storage: &BackupDestination, failure: Option<&str>, started_at: &str) -> laravel::Result<SelfBackup> {
    create!(SelfBackup {
        backup_destination_id: storage.id,
        status: if failure.is_some() {
            BackupStatus::Failed
        } else {
            BackupStatus::Succeeded
        },
        key_fingerprint: "0123456789ab",
        failure,
        started_at: at(started_at),
        finished_at: at(started_at),
    })
    .await
}

/// A backup that is kept at the storage, made by this Layer8 or by the one whose backup was restored here.
async fn kept(storage: &BackupDestination, started_at: &str, is_inherited: bool) -> laravel::Result<SelfBackup> {
    let moment = at(started_at).format("%Y%m%dT%H%M%SZ");

    create!(SelfBackup {
        backup_destination_id: storage.id,
        status: BackupStatus::Succeeded,
        path: format!("layer8/layer8-{moment}-0123456789ab-k3x9q2.sql.gz"),
        size: 2048,
        key_fingerprint: "0123456789ab",
        is_inherited,
        started_at: at(started_at),
        finished_at: at(started_at),
    })
    .await
}

/// A storage whose settings another APP_KEY encrypted.
async fn sealed_storage() -> laravel::Result<BackupDestination> {
    let sealed = Encrypter::new(OTHER_KEY, Cipher::Aes256Cbc)?.encrypt_string("[Lokal]\ntype = local\n")?;

    create!(BackupDestination {
        name: "Lokal",
        kind: DestinationKind::Other,
        config: sealed,
        checked_at: laravel::now().timestamp(),
    })
    .await
}

fn schedule(storage: u64, hour: i8) -> Value {
    json!({ "backup_destination_id": storage, "frequency": "daily", "hour": hour, "timezone": "Asia/Jakarta",
        "keep_days": 7 })
}

/// Lets the dump programs and `rclone` answer as if everything works.
fn working_programs() -> ProcessFake {
    programs_keeping(&json!([]))
}

/// A dump program that writes this into the file that it's told to, as `--file` and `--result-file` tell it.
fn writing(dump: &'static str) -> impl Fn(&Invocation) -> FakeResult + Send + Sync + 'static {
    move |process: &Invocation| {
        let file = process
            .arguments()
            .iter()
            .find_map(|given| {
                let given = given.to_str()?;
                given
                    .strip_prefix("--file=")
                    .or_else(|| given.strip_prefix("--result-file="))
            })
            .expect("the program is told where to write");
        assert_closed_to_others(Path::new(file).parent().expect("the file is in a folder"));
        fs::write(file, dump).expect("the program writes its dump");

        process::result()
    }
}

/// Other users of the server can't open a folder that holds a copy of the database.
#[cfg(unix)]
fn assert_closed_to_others(folder: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(folder).expect("the folder is there").permissions().mode();
    assert_eq!(mode & 0o077, 0, "{} has the mode {mode:o}", folder.display());
}

#[cfg(not(unix))]
fn assert_closed_to_others(_: &Path) {}

/// Lets the dump programs of every engine work. MySQL's is asked for its version first.
fn dump_programs() -> ProcessFake {
    let fake = process::fake().with(
        "mysqldump --version",
        "mysqldump  Ver 8.4.0 for Linux on x86_64 (MySQL Community Server - GPL)",
    );

    DUMPS
        .iter()
        .fold(fake, |fake, (pattern, dump)| fake.with(pattern, writing(dump)))
}

/// Lets everything work, with a storage that holds these files.
fn programs_keeping(files: &Value) -> ProcessFake {
    dump_programs()
        .with("rclone lsjson --stat *", r#"{ "Size": 120 }"#)
        .with("rclone lsjson --files-only *", files.to_string())
        .with("rclone *", "")
        .prevent_stray_processes()
}

/// A complete backup of a database that these migrations made, or of another application without any.
async fn backup_of(engine: Engine, migrations: &[&str]) -> laravel::Result<Vec<u8>> {
    match engine {
        Engine::Sqlite => sqlite_backup(migrations).await,
        _ => Ok(dump_of(engine, migrations)),
    }
}

/// A dump laid out as the source of its program writes it: pg_dump 18 copies a row a line, mysqldump 8.4 inserts
/// the rows on one line, and mariadb-dump 11.8 begins with its sandbox line and puts each row on a line of its
/// own. Both start another INSERT once a statement grows past --net-buffer-length, here after two rows.
fn dump_of(engine: Engine, migrations: &[&str]) -> Vec<u8> {
    let numbered: Vec<(usize, &str)> = (1..).zip(migrations.iter().copied()).collect();

    match engine {
        Engine::Sqlite => unreachable!("a backup of SQLite is a copy of its file"),
        Engine::Postgres => {
            let rows: String = numbered.iter().map(|(id, name)| format!("{id}\t{name}\t1\n")).collect();
            let table = if migrations.is_empty() {
                "CREATE TABLE public.oc_users (uid text);\n".to_owned()
            } else {
                format!(
                    "CREATE TABLE public.migrations (id integer, migration character varying(255), batch integer);\n\
                     COPY public.migrations (id, migration, batch) FROM stdin;\n{rows}\\.\n\n\
                     COPY public.users (id, name) FROM stdin;\n1\tAdmin\n\\.\n"
                )
            };

            format!("--\n-- PostgreSQL database dump\n--\n\n{table}\n--\n-- PostgreSQL database dump complete\n--\n")
                .into_bytes()
        }
        Engine::Mysql | Engine::Mariadb => {
            let (head, after_values, between_rows) = if engine == Engine::Mysql {
                (
                    "-- MySQL dump 10.13  Distrib 8.4.0, for Linux (x86_64)\n--\n-- Server version\t8.4.0\n",
                    " ",
                    ",",
                )
            } else {
                (
                    "/*M!999999\\- enable the sandbox mode */ \n\
                     -- MariaDB dump 10.19-11.8.2-MariaDB, for debian-linux-gnu (x86_64)\n--\n\
                     -- Server version\t11.8.2-MariaDB-ubu2404\n",
                    "\n",
                    ",\n",
                )
            };
            let inserts: String = numbered
                .chunks(2)
                .map(|rows| {
                    let values: Vec<String> = rows.iter().map(|(id, name)| format!("({id},'{name}',1)")).collect();

                    format!(
                        "INSERT INTO `migrations` VALUES{after_values}{};\n",
                        values.join(between_rows)
                    )
                })
                .collect();
            let table = if migrations.is_empty() {
                "CREATE TABLE `wp_users` (`ID` bigint);\n".to_owned()
            } else {
                format!(
                    "CREATE TABLE `migrations` (`id` int, `migration` varchar(255), `batch` int);\n\
                     LOCK TABLES `migrations` WRITE;\n{inserts}UNLOCK TABLES;\n"
                )
            };

            format!("{head}\n{table}-- Dump completed on 2026-12-26 10:00:00\n").into_bytes()
        }
    }
}

/// A dump that stopped inside its last line, which every program ends with words of its own and MySQL with the time.
fn without_its_end(dump: &[u8]) -> &[u8] {
    &dump[..dump.len() - 30]
}

async fn origin(file: &Path) -> Result<(), String> {
    Dump::open(file)?.check_origin().await
}

async fn sqlite_backup(migrations: &[&str]) -> laravel::Result<Vec<u8>> {
    let folder = TempDir::new()?;
    let address = |name: &str| {
        let path = folder.path().join(name).display().to_string().replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    };
    let connection = db::manager().connect(ConnectionConfig::new(address("made.sqlite")))?;
    let table = if migrations.is_empty() {
        "CREATE TABLE wp_users (id INTEGER)"
    } else {
        "CREATE TABLE migrations (id INTEGER PRIMARY KEY, migration TEXT NOT NULL, batch INTEGER NOT NULL)"
    };
    connection.query(table).statement().await?;
    for name in migrations {
        connection
            .query(AssertSqlSafe(format!(
                "INSERT INTO migrations (migration, batch) VALUES ('{name}', 1)"
            )))
            .statement()
            .await?;
    }
    let copy = folder.path().join("backup.sqlite");
    connection
        .query(AssertSqlSafe(format!(
            "VACUUM INTO '{}'",
            copy.display().to_string().replace('\\', "/")
        )))
        .statement()
        .await?;
    connection.close().await;

    Ok(fs::read(copy)?)
}

fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).expect("the bytes can be packed");

    encoder.finish().expect("the bytes are packed")
}

fn telegram() -> HttpFake {
    client::fake().with(TELEGRAM, json!({ "ok": true, "result": {} }))
}

async fn add_channel(app: &Application, admin: &User) {
    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
    );
    app.post("/notification-channels")
        .json(
            json!({ "name": "Grup infra", "token": "123456:very-secret", "chat_id": "-100200", "is_silent": false,
            "timezone": "Asia/Jakarta", "down_message": "MATI {nama}", "up_message": "NYALA {nama}",
            "certificate_message": "SSL {nama}", "problem_message": "MASALAH {nama} | {alasan}\n{daftar}\n{link}" }),
        )
        .acting_as(admin)
        .await
        .assert_valid(&[]);
}

async fn told(app: &Application) -> laravel::Result<Vec<String>> {
    let http = telegram();
    send_alerts().await?;
    app.travel(1.minutes());

    Ok(http
        .sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect())
}

async fn problems() -> laravel::Result<Vec<ProblemCode>> {
    let graph = Graph::load().await?;

    Ok(SelfBackupState::load()
        .await?
        .problems(&graph)
        .iter()
        .map(|problem| problem.code)
        .collect())
}

#[laravel::test]
async fn only_admins_see_and_change_the_backups_of_layer8(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = User::factory().editor().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    backup(&storage, Some("The disk is full."), "2026-12-24T02:30:00Z").await?;

    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("Backups/Index")
        .equals("self_backup.key_fingerprint", credentials::current_fingerprint()?)
        .equals("self_backup.plan.keep_days", 7)
        .has_count("self_backup.backups", 1);
    for page in ["/", "/problems"] {
        app.get(page)
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("admin_problems", 1)
            .equals("admin_problems.0.code", "backup_failed")
            .equals("admin_problems.0.label", "Database Layer8 sendiri");
    }

    for user in [&editor, &viewer] {
        app.get("/backups")
            .acting_as(user)
            .await
            .assert_inertia()
            .equals("self_backup", Value::Null);
        for page in ["/", "/problems"] {
            app.get(page)
                .acting_as(user)
                .await
                .assert_inertia()
                .has_count("admin_problems", 0);
        }
        app.put("/self-backup-plan")
            .json(schedule(storage.id, 3))
            .acting_as(user)
            .await
            .assert_forbidden();
        app.post("/self-backups").acting_as(user).await.assert_forbidden();
        app.delete("/self-backup-plan").acting_as(user).await.assert_forbidden();
    }
    assert_eq!(SelfBackupPlan::current().await?.map(|plan| plan.hour), Some(2));

    Ok(())
}

#[laravel::test]
async fn a_schedule_starts_the_first_backup_with_the_fingerprint_of_the_key(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = storage("Lokal").await?;
    let _programs = working_programs();

    app.put("/self-backup-plan")
        .json(
            json!({ "backup_destination_id": storage.id, "frequency": "daily", "hour": 25, "timezone": "Mars/Base",
            "keep_days": 0 }),
        )
        .acting_as(&admin)
        .await
        .assert_invalid(&["hour", "timezone", "keep_days"]);
    app.put("/self-backup-plan")
        .json(schedule(storage.id, 2))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.put("/self-backup-plan")
        .json(schedule(storage.id, 4))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    let plans = SelfBackupPlan::query().get().await?;
    assert_eq!(plans.iter().map(|plan| plan.hour).collect::<Vec<_>>(), [4]);
    let backups = SelfBackup::query().get().await?;
    let [backup] = &backups[..] else {
        panic!("one backup starts, not {}", backups.len());
    };
    assert_eq!(backup.key_fingerprint, credentials::current_fingerprint()?);
    assert_eq!(backup.status, BackupStatus::Succeeded);
    let path = backup.path.as_deref().unwrap_or_default();
    let (start, end) = (
        format!("-{}-", backup.key_fingerprint),
        format!(".{}", engine().await.extension()),
    );
    assert!(
        path.starts_with("layer8/layer8-") && path.contains(&start) && path.ends_with(&end),
        "{path}"
    );
    assert_eq!(backup.size, Some(120));
    let remembered: Vec<_> = BackupPlace::query()
        .get()
        .await?
        .into_iter()
        .map(|place| (place.backup_destination_id, place.path))
        .collect();
    assert_eq!(remembered, [(storage.id, "layer8".to_owned())]);

    app.delete("/self-backup-plan")
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert!(SelfBackupPlan::current().await?.is_none());
    assert_eq!(SelfBackup::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_backup_now_needs_a_schedule_and_waits_for_the_running_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = storage("Lokal").await?;
    let _programs = working_programs();

    app.post("/self-backups")
        .acting_as(&admin)
        .await
        .assert_invalid(&["backup"]);

    plan(&storage).await?;
    SelfBackup::start(&storage, "0123456789ab").await?;
    app.post("/self-backups")
        .acting_as(&admin)
        .await
        .assert_invalid(&["backup"]);
    assert_eq!(SelfBackup::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_backup_that_was_killed_blocks_nothing_once_it_ran_too_long(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    let _programs = working_programs();
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let killed = SelfBackup::start(&storage, "0123456789ab").await?;

    app.travel_to(at("2026-12-24T14:00:00Z"));
    app.command("db:backup")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("sedang berjalan sejak 2026-12-24 03:00 UTC")
        .assert_error_output_contains("2026-12-24 15:00 UTC");
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("self_backup.is_running", true);

    app.travel_to(at("2026-12-24T19:00:00Z"));
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("self_backup.is_running", false);
    start_due_self_backup().await?;
    app.post("/self-backups").acting_as(&admin).await.assert_valid(&[]);
    app.command("db:backup").await.assert_successful();

    let killed = SelfBackup::find_or_fail(killed.id).await?;
    assert_eq!(killed.status, BackupStatus::Failed);
    assert!(killed.failure.is_some_and(|failure| !failure.is_empty()));
    let succeeded = SelfBackup::query()
        .filter(SelfBackup::status.eq(BackupStatus::Succeeded))
        .count()
        .await?;
    assert_eq!(succeeded, 3);

    Ok(())
}

fn app_of_its_own() -> Application {
    app::testing::on_own_database("backup_stopped", env!("CARGO_TARGET_TMPDIR"))
}

/// Ctrl+C, SIGTERM, and the SIGHUP of a closed SSH session.
#[cfg(unix)]
const STOPS: [Signal; 3] = [Signal::Interrupt, Signal::Terminate, Signal::Hangup];
#[cfg(not(unix))]
const STOPS: [Signal; 1] = [Signal::Interrupt];

/// On a database of its own, because the stop drops a query of the backup halfway, which ends the transaction
/// that the other tests run in.
#[laravel::test(app = app_of_its_own)]
async fn a_backup_stopped_on_the_command_line_ends_and_blocks_nothing(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    let _programs = working_programs();

    for signal in STOPS {
        app.command("db:backup")
            .sends_signal(signal)
            .await
            .assert_exit_code(130)
            .assert_error_output_contains("Backup gagal: Terhenti sebelum selesai.");
    }

    let stopped = SelfBackup::query().get().await?;
    assert_eq!(stopped.len(), STOPS.len());
    assert!(
        stopped
            .iter()
            .all(|backup| backup.status == BackupStatus::Failed && backup.finished_at.is_some())
    );
    app.command("db:backup").await.assert_successful();

    Ok(())
}

#[laravel::test]
async fn a_backup_that_meets_another_one_starting_says_to_try_again_soon(app: Application) -> laravel::Result<()> {
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    let _programs = working_programs();
    let starting = cache::lock("self-backup", 1.minutes())?;
    assert!(starting.acquire().await?);

    app.command("db:backup")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Backup Layer8 lain sedang dimulai. Coba lagi semenit lagi.")
        .assert_error_output_missing("sedang berjalan sejak");
    assert_eq!(SelfBackup::query().count().await?, 0);

    starting.release().await?;
    app.command("db:backup").await.assert_successful();

    Ok(())
}

#[laravel::test]
async fn a_backup_that_fails_once_its_file_has_its_name_is_deleted_with_the_file(
    app: Application,
) -> laravel::Result<()> {
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    app.travel_to(at("2026-12-01T19:00:00Z"));
    let unread = dump_programs()
        .with(
            "rclone lsjson --stat *",
            process::result().exit_code(1).error_output("the storage went away"),
        )
        .with("rclone *", "")
        .prevent_stray_processes();

    app.command("db:backup").await.assert_exit_code(1);
    drop(unread);
    let failed = SelfBackup::query().first_or_fail().await?;
    assert_eq!(failed.status, BackupStatus::Failed);
    let path = failed.path.clone().expect("the backup knows the name of its file");

    app.travel_to(at("2026-12-26T03:00:00Z"));
    let programs = working_programs();
    app.command("db:backup").await.assert_successful();

    programs.assert_ran(&format!("rclone deletefile Lokal:{path}"));
    assert!(SelfBackup::find(failed.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_backup_that_errors_ends_as_failed_with_its_reason(app: Application) -> laravel::Result<()> {
    sealed_storage().await?;
    let _programs = working_programs();

    for _ in 0..2 {
        app.command("db:backup --storage=Lokal")
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("APP_KEY tidak membuka pengaturan Lokal");
    }

    let backups = SelfBackup::query().get().await?;
    assert_eq!(backups.len(), 2);
    assert!(backups.iter().all(|backup| backup.status == BackupStatus::Failed));

    Ok(())
}

#[laravel::test]
async fn every_command_says_the_same_of_a_storage_that_app_key_does_not_open(app: Application) -> laravel::Result<()> {
    sealed_storage().await?;
    let _programs = process::fake().prevent_stray_processes();

    for command in [
        "db:backups --storage=Lokal",
        "db:restore layer8-20261226T190000Z-0123456789ab-k3x9q2.sql.gz --storage=Lokal",
    ] {
        app.command(command)
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("APP_KEY tidak membuka pengaturan Lokal")
            .assert_error_output_missing("MAC");
    }

    Ok(())
}

#[laravel::test]
async fn of_two_backups_that_start_at_once_one_runs(_app: Application) -> laravel::Result<()> {
    let storage = storage("Lokal").await?;

    let (one, other) = tokio::join!(begin_self_backup(storage.id), begin_self_backup(storage.id));

    assert_eq!(u8::from(one?.is_some()) + u8::from(other?.is_some()), 1);
    assert_eq!(SelfBackup::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_storage_stays_while_layer8_is_backed_up_there(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    let url = format!("/backup-destinations/{}", storage.id);

    app.delete(&url)
        .acting_as(&admin)
        .await
        .assert_invalid(&["destination"]);

    app.delete("/self-backup-plan").acting_as(&admin).await;
    app.delete(&url).acting_as(&admin).await.assert_valid(&[]);
    assert_eq!(BackupDestination::query().count().await?, 0);

    Ok(())
}

/// A storage that is only for backups and one where all files may be seen keep Layer8 alike, with the limits
/// of a backup rather than those of a check, and with a login that `rclone` renewed meanwhile.
#[laravel::test]
async fn layer8_is_backed_up_alike_at_every_storage(app: Application) -> laravel::Result<()> {
    for (name, access) in [("Drive1", Access::BackupsOnly), ("Drive2", Access::AllFiles)] {
        let storage = create!(BackupDestination {
            name,
            kind: DestinationKind::Drive,
            access,
            config: crypt::encrypt_string(&format!("[{name}]\ntype = drive\ntoken = old\n"))?,
            checked_at: laravel::now().timestamp(),
        })
        .await?;
        let renewed = format!("[{name}]\ntype = drive\ntoken = renewed\n");
        let programs = dump_programs()
            .with("rclone copyto *", move |process: &Invocation| {
                let config = process.env("RCLONE_CONFIG").expect("there are settings");
                fs::write(config, &renewed).expect("rclone writes its settings");
                process::result()
            })
            .with("rclone lsjson --stat *", r#"{ "Size": 120 }"#)
            .with("rclone lsjson --files-only *", "[]")
            .with("rclone *", "")
            .prevent_stray_processes();

        app.command(&format!("db:backup --storage={name}"))
            .await
            .assert_successful();
        app.command(&format!("db:backups --storage={name}"))
            .await
            .assert_successful();

        for step in ["rclone copyto ", "rclone lsjson --files-only "] {
            programs.assert_ran_where(|process| {
                process.command().starts_with(step)
                    && process.env("RCLONE_TIMEOUT") == Some(OsStr::new("5m"))
                    && process.env("RCLONE_RETRIES") == Some(OsStr::new("2"))
            });
        }
        let storage = BackupDestination::find_or_fail(storage.id).await?;
        assert!(storage.decrypted()?.contains("token = renewed"), "{access:?}");
    }

    Ok(())
}

#[laravel::test]
async fn a_failed_backup_of_layer8_is_told_once_until_one_succeeds(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_channel(&app, &admin).await;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let storage = storage("Lokal").await?;

    backup(&storage, Some("The disk is full."), "2026-12-24T02:30:00Z").await?;
    assert!(
        problems().await?.is_empty(),
        "nothing is expected of Layer8 without a schedule"
    );
    assert!(told(&app).await?.is_empty());

    plan(&storage).await?;
    assert_eq!(problems().await?, [ProblemCode::BackupFailed]);
    let link = laravel::url::to("/backups");
    assert_eq!(
        told(&app).await?,
        [format!(
            "MASALAH Database Layer8 sendiri | Backup terakhir gagal: The disk is full.\n\n{link}"
        )]
    );
    assert!(told(&app).await?.is_empty());

    backup(&storage, None, "2026-12-24T03:30:00Z").await?;
    assert!(problems().await?.is_empty());
    assert!(told(&app).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_backup_of_layer8_that_is_late_is_overdue(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut scheduler = create!(Heartbeat {
        process: Process::Scheduler,
        running_since: at("2026-12-01T00:00:00Z"),
        beat_at: at("2026-12-24T03:00:00Z"),
    })
    .await?;
    let storage = storage("Lokal").await?;
    plan(&storage).await?;

    backup(&storage, None, "2026-12-23T19:05:00Z").await?;
    assert!(problems().await?.is_empty());

    app.travel_to(at("2026-12-25T03:00:00Z"));
    update!(scheduler {
        beat_at: at("2026-12-25T03:00:00Z")
    })
    .await?;
    let graph = Graph::load().await?;
    let problems = SelfBackupState::load().await?.problems(&graph);
    assert_eq!(
        problems.iter().map(|problem| problem.code).collect::<Vec<_>>(),
        [ProblemCode::BackupOverdue]
    );
    assert_eq!(problems[0].values["is_running"], false);

    Ok(())
}

#[laravel::test]
async fn a_storage_lists_the_backups_of_layer8_with_their_keys(app: Application) -> laravel::Result<()> {
    storage("Lokal").await?;
    let current = credentials::current_fingerprint()?;
    let newest = format!("layer8-20261221T190000Z-{current}-k3x9q2.sql.gz");
    let listing = json!([
        { "Name": "layer8-20261220T190000Z-0123456789ab-7fz0aa.sql.gz", "Size": 2048 },
        { "Name": newest, "Size": 4096 },
        { "Name": "notes.txt", "Size": 12 },
    ]);
    let _programs = process::fake()
        .with("rclone lsjson --files-only Lokal:layer8", listing.to_string())
        .prevent_stray_processes();

    let listed = app.command("db:backups --storage=lokal").await;
    listed
        .assert_successful()
        .assert_output_contains(&format!("{current} (APP_KEY)"))
        .assert_output_contains("2026-12-20 19:00 UTC")
        .assert_output_contains("4.0 KB")
        .assert_output_missing("notes.txt");
    let output = listed.output();
    assert!(
        output.find(&newest) < output.find("layer8-20261220T190000Z"),
        "the newest comes first"
    );

    Ok(())
}

#[laravel::test]
async fn only_what_this_layer8_made_is_deleted_and_never_the_newest_three(app: Application) -> laravel::Result<()> {
    let storage = storage("Lokal").await?;
    plan(&storage).await?;
    let restored = kept(&storage, "2026-12-01T19:00:00Z", true).await?;
    let mut own = Vec::new();
    for day in 2..=5 {
        own.push(kept(&storage, &format!("2026-12-0{day}T19:00:00Z"), false).await?);
    }
    let failed = backup(&storage, Some("The disk is full."), "2026-12-06T19:00:00Z").await?;
    app.travel_to(at("2026-12-26T03:00:00Z"));
    let programs = working_programs();

    app.command("db:backup").await.assert_successful();

    let deletion =
        |backup: &SelfBackup| format!("rclone deletefile Lokal:{}", backup.path.as_deref().unwrap_or_default());
    programs
        .assert_ran(&deletion(&own[0]))
        .assert_ran(&deletion(&own[1]))
        .assert_not_ran(&deletion(&own[2]))
        .assert_not_ran(&deletion(&own[3]))
        .assert_not_ran(&deletion(&restored));
    let left: Vec<u64> = SelfBackup::query()
        .order_by(SelfBackup::started_at)
        .get()
        .await?
        .iter()
        .map(|backup| backup.id)
        .collect();
    assert_eq!(left[..3], [restored.id, own[2].id, own[3].id]);
    assert_eq!(left.len(), 4);
    assert!(!left.contains(&failed.id));

    Ok(())
}

#[laravel::test]
async fn a_backup_needs_a_storage(app: Application) -> laravel::Result<()> {
    let _programs = process::fake().prevent_stray_processes();

    app.command("db:backup")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Belum ada penyimpanan. Tambahkan dulu di halaman Penyimpanan.");

    storage("Lokal").await?;
    storage("R2").await?;
    app.command("db:backup")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("--storage: Lokal, R2");
    app.command("db:backup --storage=Drive")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Tidak ada penyimpanan bernama Drive");
    assert_eq!(SelfBackup::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_restore_checks_the_backup_before_it_touches_anything(app: Application) -> laravel::Result<()> {
    let _programs = process::fake().prevent_stray_processes();
    let user = User::factory().create().await?;
    let folder = TempDir::new()?;
    let engine = engine().await;
    let complete = backup_of(engine, &LAYER8).await?;
    let other = if engine == Engine::Sqlite {
        Engine::Postgres
    } else {
        Engine::Sqlite
    };
    let refusals = [
        (
            "random.sql.gz",
            b"not a backup at all".to_vec(),
            "bukan backup database Layer8",
        ),
        (
            "incomplete.sql",
            without_its_end(&complete).to_vec(),
            "tidak lengkap atau rusak",
        ),
        (
            "cut.sql.gz",
            packed(&complete)[..30].to_vec(),
            "tidak lengkap atau rusak",
        ),
        (
            "other.sql.gz",
            packed(&backup_of(other, &LAYER8).await?),
            "padahal Layer8 memakai",
        ),
        ("users.sql.gz", packed(&complete), "--force"),
    ];

    for (name, bytes, refusal) in refusals {
        let file = folder.path().join(name);
        fs::write(&file, bytes)?;

        app.command_args(["db:restore", &file.display().to_string()])
            .await
            .assert_exit_code(1)
            .assert_error_output_contains(refusal);
    }

    let missing = folder.path().join("missing.sql.gz").display().to_string();
    app.command_args(["db:restore", &missing])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains(&format!("Tidak ada file di {missing}."));

    app.command("db:restore notes.txt --storage=Lokal")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Belum ada penyimpanan");
    storage("Lokal").await?;
    app.command("db:restore ../notes.txt --storage=Lokal")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("bukan backup database Layer8");
    assert!(User::find(user.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn a_restore_takes_only_a_backup_of_this_layer8_or_an_older_one(app: Application) -> laravel::Result<()> {
    let _programs = process::fake().prevent_stray_processes();
    let user = User::factory().create().await?;
    let folder = TempDir::new()?;
    let engine = engine().await;
    let refusals = [
        ("another", backup_of(engine, &[]).await?, "bukan backup database Layer8"),
        (
            "starter",
            backup_of(engine, &LAYER8[..1]).await?,
            "bukan backup database Layer8",
        ),
        (
            "laravel",
            backup_of(engine, &["2014_10_12_000000_create_users_table"]).await?,
            "bukan backup database Layer8",
        ),
        (
            "newer",
            backup_of(engine, &[LAYER8[1], "2099_01_01_000000_create_robots_table"]).await?,
            "Perbarui Layer8 dulu",
        ),
    ];

    for (name, bytes, refusal) in refusals {
        let file = folder.path().join(format!("{name}.{}", engine.extension()));
        fs::write(&file, packed(&bytes))?;

        app.command_args(["db:restore", &file.display().to_string(), "--force"])
            .await
            .assert_exit_code(1)
            .assert_error_output_contains(refusal);
    }
    assert!(User::find(user.id).await?.is_some());

    Ok(())
}

/// What each program writes is read on any database, so that this runs without their servers too.
#[laravel::test]
async fn a_backup_is_known_however_its_program_lays_out_the_migrations(_app: Application) -> laravel::Result<()> {
    let folder = TempDir::new()?;
    let newer = [LAYER8[0], LAYER8[1], "2099_01_01_000000_create_robots_table"];

    for engine in [Engine::Postgres, Engine::Mysql, Engine::Mariadb] {
        let file = folder.path().join(format!("{}.sql", engine.name()));

        fs::write(&file, dump_of(engine, &LAYER8))?;
        assert_eq!(origin(&file).await, Ok(()), "{}", engine.name());

        fs::write(&file, dump_of(engine, &newer))?;
        let refused = origin(&file).await.expect_err("robots come from a newer Layer8");
        assert!(refused.contains("Perbarui Layer8 dulu"), "{}: {refused}", engine.name());

        fs::write(&file, without_its_end(&dump_of(engine, &LAYER8)))?;
        let refused = origin(&file).await.expect_err("its end is missing");
        assert!(
            refused.contains("tidak lengkap atau rusak"),
            "{}: {refused}",
            engine.name()
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_backup_with_the_line_ends_of_windows_is_known(_app: Application) -> laravel::Result<()> {
    let folder = TempDir::new()?;
    let file = folder.path().join("backup.sql");

    for engine in [Engine::Postgres, Engine::Mysql, Engine::Mariadb] {
        let dump = String::from_utf8(dump_of(engine, &LAYER8))?.replace('\n', "\r\n");

        for written in [dump.clone().into_bytes(), packed(dump.as_bytes())] {
            fs::write(&file, written)?;
            assert_eq!(origin(&file).await, Ok(()), "{}", engine.name());
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_restore_waits_until_web_queue_and_scheduler_have_stopped(app: Application) -> laravel::Result<()> {
    let _programs = process::fake().prevent_stray_processes();
    let folder = TempDir::new()?;
    let engine = engine().await;
    let file = folder.path().join(format!("layer8.{}", engine.extension()));
    fs::write(&file, packed(&backup_of(engine, &LAYER8).await?))?;
    let file = file.display().to_string();
    app.travel_to(at("2026-12-26T03:00:00Z"));
    for (process, beat_at) in [
        (Process::Worker, "2026-12-26T02:59:10Z"),
        (Process::Copier, "2026-12-26T02:58:00Z"),
        (Process::Web, "2026-12-26T02:50:00Z"),
    ] {
        create!(Heartbeat {
            process,
            running_since: at("2026-12-20T00:00:00Z"),
            beat_at: at(beat_at),
        })
        .await?;
    }

    for force in [&[][..], &["--force"]] {
        app.command_args([&["db:restore", file.as_str()][..], force].concat())
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("masih berjalan (queue, copies)")
            .assert_error_output_contains("--ignore-heartbeats");
    }
    app.command_args(["db:restore", &file, "--ignore-heartbeats"])
        .await
        .assert_error_output_missing("masih berjalan");

    app.travel_to(at("2026-12-26T03:05:00Z"));
    app.command_args(["db:restore", &file])
        .await
        .assert_error_output_missing("masih berjalan");

    // A heartbeat of a clock that was ahead keeps beating, as far as the time tells...
    create!(Heartbeat {
        process: Process::Scheduler,
        running_since: at("2026-12-20T00:00:00Z"),
        beat_at: at("2026-12-26T05:00:00Z"),
    })
    .await?;
    app.command_args(["db:restore", &file])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("masih berjalan (scheduler)");
    app.command_args(["db:restore", &file, "--ignore-heartbeats"])
        .await
        .assert_error_output_missing("masih berjalan");

    // A server database is copied by its dump program, which doesn't run here, so each restore stopped before
    // it replaced anything and kept nothing...
    let kept = laravel::config().app.storage_path("app/restore");
    for moment in ["20261226T030000Z", "20261226T030500Z"] {
        let file = kept.join(format!("layer8-before-restore-{moment}.{}", engine.extension()));
        match engine {
            Engine::Sqlite => fs::remove_file(file)?,
            _ => assert!(!file.exists(), "{}", file.display()),
        }
    }

    Ok(())
}

/// What a program prints on Windows ends every line with \r\n, so each of them writes the dump itself.
#[laravel::test]
async fn a_dump_keeps_what_its_program_wrote(_app: Application) -> laravel::Result<()> {
    let folder = TempDir::new()?;
    let file = folder.path().join("layer8.sql.gz");
    let addresses = [
        "postgres://layer8@db/layer8",
        "mysql://layer8@db/layer8",
        "mariadb://layer8@db/layer8",
    ];

    let _programs = dump_programs().prevent_stray_processes();

    for (address, (_, dump)) in addresses.into_iter().zip(DUMPS) {
        let database = Database::at(address).expect("the address is known");

        database.dump(&file).await.map_err(laravel::Error::msg)?;
        let mut unpacked = String::new();
        GzDecoder::new(File::open(&file)?).read_to_string(&mut unpacked)?;
        assert_eq!(unpacked, dump, "{address}");
    }

    Ok(())
}

#[laravel::test]
async fn the_programs_of_mysql_are_asked_whose_they_are(_app: Application) -> laravel::Result<()> {
    let database = Database::at("mysql://layer8:secret@db/layer8").expect("the address is known");
    let folder = TempDir::new()?;
    let file = folder.path().join("layer8.sql.gz");
    let dump = "-- MariaDB dump 10.19-11.8.2-MariaDB, for debian-linux-gnu (x86_64)\n--\n-- Host: db    Database: layer8\n\
                -- Server version\t8.4.0\n\n-- Dump completed on 2026-12-26\n";
    let has =
        |process: &Invocation, argument: &str| process.arguments().iter().any(|given| given.to_str() == Some(argument));
    let versions = [
        ("from 11.8.2-MariaDB, client 10.19 for debian-linux-gnu (x86_64)", true),
        (" Ver 8.4.0 for Linux on x86_64 (MySQL Community Server - GPL)", false),
    ];

    for (version, is_mariadbs) in versions {
        let programs = process::fake()
            .with("mysqldump --version", format!("mysqldump {version}"))
            .with("mysql --version", format!("mysql {version}"))
            .with("mysqldump *", writing(dump))
            .with("mysql *", "")
            .prevent_stray_processes();

        database.dump(&file).await.map_err(laravel::Error::msg)?;
        let opened = Dump::open(&file).map_err(laravel::Error::msg)?;
        assert_eq!(opened.engine, Engine::Mysql, "it's a dump of a MySQL server");
        database.restore(&opened).await.map_err(laravel::Error::msg)?;

        programs
            .assert_ran_where(|process| {
                process.program() == "mysqldump"
                    && has(process, "--single-transaction")
                    && has(process, "--set-gtid-purged=OFF") != is_mariadbs
            })
            .assert_ran_where(|process| {
                process.program() == "mysql"
                    && has(process, "--batch")
                    && has(process, "--abort-source-on-error") == is_mariadbs
            });
    }

    Ok(())
}
