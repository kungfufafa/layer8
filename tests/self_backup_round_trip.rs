//! Backs Layer8's own database up and restores it for real, with the programs of its engine. Only the
//! storage is a folder that stands in for `rclone`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use app::models::{
    BackupDestination, BackupStatus, Change, ChangeAction, ComputeCategory, ComputeNode, DestinationKind, SelfBackup,
    SubjectType, User,
};
use app::support::own_database::{Database, Engine};
use laravel::crypt::{Cipher, Encrypter};
use laravel::db::{AssertSqlSafe, Json};
use laravel::model::create;
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::{crypt, db};
use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = "[lokal]\ntype = local\n";

/// A key that the backup doesn't have.
const LOST_KEY: &str = "base64:AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM=";

const LAYER8_MIGRATION: &str = "2026_12_26_130001_create_self_backups_table";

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
    database_named("layer8_round_trip")
}

fn older_database() -> Application {
    database_named("layer8_round_trip_older")
}

#[cfg(windows)]
fn held_database() -> Application {
    database_named("layer8_round_trip_held")
}

fn missing_database() -> Application {
    database_named("layer8_round_trip_missing")
}

/// A database server that doesn't run, because nothing listens at port 9 of this computer.
fn silent_server() -> Application {
    let url = match (server_engine(), std::env::var("DATABASE_URL")) {
        (Some(_), Ok(url)) => {
            let scheme = url.split_once("://").map_or("", |(scheme, _)| scheme);

            format!("{scheme}://layer8@127.0.0.1:9/layer8")
        }
        _ => round_trip_url("layer8_round_trip_silent"),
    };

    app::testing::without_rollback().with_env("DATABASE_URL", url).create()
}

fn database_named(name: &str) -> Application {
    app::testing::without_rollback()
        .with_env("DATABASE_URL", round_trip_url(name))
        .create()
}

fn round_trip_url(name: &str) -> String {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();

    match url.split_once("://") {
        Some((scheme, rest)) if !scheme.starts_with("sqlite") => {
            let server = rest.split_once('/').map_or(rest, |(server, _)| server);

            format!("{scheme}://{server}/{name}")
        }
        _ => {
            let file = std::env::temp_dir().join(format!("{name}-{}.sqlite", std::process::id()));
            let _ = fs::remove_file(&file);

            format!("sqlite://{}?mode=rwc", file.display().to_string().replace('\\', "/"))
        }
    }
}

/// The engine of the database server that the tests run on, unless they run on SQLite.
fn server_engine() -> Option<Engine> {
    let database = Database::at(&std::env::var("DATABASE_URL").ok()?)?;

    (database.engine != Engine::Sqlite).then_some(database.engine)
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

/// A backup of Layer8 that looks complete, but fails halfway through restoring it.
fn broken_backup(engine: Engine) -> Vec<u8> {
    let (start, migrations, end) = match engine {
        Engine::Sqlite => return [b"SQLite format 3\0".as_slice(), &[0; 4080]].concat(),
        Engine::Postgres => (
            "--\n-- PostgreSQL database dump\n--\n",
            format!(
                "CREATE TABLE migrations (id integer, migration varchar(255), batch integer);\n\
                 COPY public.migrations (id, migration, batch) FROM stdin;\n1\t{LAYER8_MIGRATION}\t1\n\\.\n"
            ),
            "--\n-- PostgreSQL database dump complete\n--\n",
        ),
        Engine::Mysql | Engine::Mariadb => (
            if engine == Engine::Mysql {
                "-- MySQL dump 10.13  Distrib 8.4.0, for Linux (x86_64)\n-- Server version\t8.4.0\n"
            } else {
                "-- MariaDB dump 10.19-11.8.2-MariaDB, for Linux (x86_64)\n-- Server version\t11.8.2-MariaDB\n"
            },
            format!(
                "CREATE TABLE migrations (id integer, migration varchar(255), batch integer);\n\
                 INSERT INTO `migrations` VALUES (1,'{LAYER8_MIGRATION}',1);\n"
            ),
            "-- Dump completed on 2026-12-26 10:00:00\n",
        ),
    };

    format!("{start}{migrations}CREATE TABLE halfway (id integer);\nSELECT * FROM nowhere;\n{end}").into_bytes()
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
        "history": Change::query().order_by(Change::id).get().await?,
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
    create!(Change {
        subject_type: SubjectType::Storage,
        subject_id: storage.id,
        subject_name: "Lokal",
        action: ChangeAction::Update,
        summary: "Password diganti",
        diff: Json(serde_json::from_value(
            json!([{ "field": "password", "hidden": true }])
        )?),
        secret_diff: Encrypter::new(LOST_KEY, Cipher::Aes256Cbc)?.encrypt_string("[]")?,
        source: "Lokal",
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
        .assert_successful()
        .assert_error_output_contains("1 perubahan di riwayat")
        .assert_error_output_missing("login dan kunci");

    assert_eq!(rows().await?, kept);
    assert!(!db::default_connection()?.schema().has_table("leftovers").await?);
    let storage = BackupDestination::find_or_fail(storage.id).await?;
    assert_eq!(storage.decrypted()?, CONFIG);
    let backup = SelfBackup::latest().await?.expect("the backup is in its own copy");
    assert_eq!(backup.status, BackupStatus::Succeeded);
    assert_eq!(backup.path.as_deref(), Some(format!("layer8/{name}").as_str()));
    assert!(backup.finished_at.is_none(), "when it ended isn't in the copy");
    assert!(
        SelfBackup::query()
            .get()
            .await?
            .iter()
            .all(|backup| backup.is_inherited),
        "what was made before the restore belongs to the Layer8 that made it"
    );

    let renamed = folder.path().join(format!(
        "renamed.{}",
        Database::current()
            .await
            .expect("the database is known")
            .engine
            .extension()
    ));
    fs::copy(folder.path().join("layer8").join(name), &renamed)?;
    app.command_args(["db:restore", &renamed.display().to_string(), "--force"])
        .await
        .assert_successful();
    let backup = SelfBackup::latest().await?.expect("the backup is in its own copy");
    assert_eq!((backup.status, backup.failure), (BackupStatus::Succeeded, None));

    let restored = rows().await?;
    let broken = folder.path().join("broken.sql");
    fs::write(
        &broken,
        broken_backup(Database::current().await.expect("the database is known").engine),
    )?;
    app.command_args(["db:restore", &broken.display().to_string(), "--force"])
        .await
        .assert_exit_code(1);
    assert_eq!(rows().await?, restored);
    assert!(!db::default_connection()?.schema().has_table("halfway").await?);

    let copies: Vec<PathBuf> = previous_copies().difference(&earlier_copies).cloned().collect();
    assert!(!copies.is_empty(), "the database is copied before it's replaced");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let folder = laravel::config().app.storage_path("app/restore");
        assert_eq!(fs::metadata(folder)?.permissions().mode() & 0o077, 0);
    }
    for copy in copies {
        fs::remove_file(copy)?;
    }

    Ok(())
}

/// Restores what an older Layer8 backed up, which lacks the tables and columns of the newer one, as when a
/// server comes back with a newer Layer8 than the one that made its backup.
#[laravel::test(app = older_database)]
async fn a_backup_of_an_older_layer8_is_restored(app: Application) -> laravel::Result<()> {
    let folder = TempDir::new()?;
    let _programs = programs(folder.path());
    let earlier_copies = previous_copies();

    for older in [
        "before backing up Layer8",
        "before access per client",
        "before logging in in two steps",
    ] {
        app.command("migrate:fresh --force").await.assert_successful();
        User::factory().create().await?;

        if older == "before backing up Layer8" {
            db::query!("DROP TABLE self_backups").statement().await?;
            db::query!("DROP TABLE self_backup_plans").statement().await?;
            db::query!("DELETE FROM migrations WHERE migration LIKE '2026_12_26_13000%'")
                .statement()
                .await?;
        } else if older == "before access per client" {
            for statement in [
                "DROP TABLE storage_permissions",
                "DROP TABLE project_user",
                "DROP TABLE client_user",
                "ALTER TABLE users DROP COLUMN sees_all_clients",
                "ALTER TABLE users DROP COLUMN access_narrowed_at",
            ] {
                db::default_connection()?
                    .query(AssertSqlSafe(statement))
                    .statement()
                    .await?;
            }
            db::query!("DELETE FROM migrations WHERE migration LIKE '2026_12_26_1201%'")
                .statement()
                .await?;
        } else {
            for column in [
                "two_factor_secret",
                "two_factor_confirmed_at",
                "two_factor_recovery_codes",
                "two_factor_used_step",
            ] {
                db::default_connection()?
                    .query(AssertSqlSafe(format!("ALTER TABLE users DROP COLUMN {column}")))
                    .statement()
                    .await?;
            }
            db::query!("DELETE FROM migrations WHERE migration = '2026_12_25_150000_add_two_factor_to_users'")
                .statement()
                .await?;
        }

        let database = Database::current().await.expect("the database is known");
        let file = folder.path().join(format!("older.{}", database.engine.extension()));
        database.dump(&file).await.map_err(laravel::Error::msg)?;
        app.command("migrate:fresh --force").await.assert_successful();

        app.command_args(["db:restore", &file.display().to_string()])
            .await
            .assert_successful()
            .assert_output_contains("Nyalakan lagi");
        assert_eq!(User::query().count().await?, 1, "{older}");
        app.command("migrate --force").await.assert_successful();
        let user = User::query().first_or_fail().await?;
        assert!(user.sees_all_clients && user.access_narrowed_at.is_none(), "{older}");
    }

    for copy in previous_copies().difference(&earlier_copies) {
        fs::remove_file(copy)?;
    }

    Ok(())
}

/// Windows doesn't put a file in place of one that another program holds open, as SQLite does. The
/// database then stays as it was, with nothing left next to it.
#[cfg(windows)]
#[laravel::test(app = held_database)]
async fn a_restore_that_can_not_swap_the_file_leaves_nothing_behind(app: Application) -> laravel::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;

    const SHARE_READ_AND_WRITE: u32 = 0x1 | 0x2;

    app.command("migrate:fresh --force").await.assert_successful();
    let database = Database::current().await.expect("the database is known");
    if database.engine != Engine::Sqlite {
        return Ok(());
    }

    let folder = TempDir::new()?;
    let _programs = programs(folder.path());
    let earlier_copies = previous_copies();
    let backup = folder.path().join("layer8.sqlite.gz");
    database.dump(&backup).await.map_err(laravel::Error::msg)?;
    let path: String = db::query!("SELECT file FROM pragma_database_list WHERE name = 'main'")
        .scalar()
        .await?
        .unwrap_or_default();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_AND_WRITE)
        .open(&path)?;

    app.command_args(["db:restore", &backup.display().to_string()])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("tetap seperti semula");
    assert!(!Path::new(&format!("{path}-restoring")).exists());

    for copy in previous_copies().difference(&earlier_copies) {
        fs::remove_file(copy)?;
    }

    Ok(())
}

/// A new server may lack its empty database still, or its database server may not run yet. A restore says
/// which of the two it is.
#[laravel::test(app = missing_database)]
async fn a_restore_says_that_the_database_does_not_exist_yet(app: Application) -> laravel::Result<()> {
    let Some(engine) = server_engine() else {
        return Ok(());
    };
    let folder = TempDir::new()?;
    let backup = folder.path().join("layer8.sql.gz");
    fs::write(&backup, broken_backup(engine))?;

    app.command_args(["db:restore", &backup.display().to_string()])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Database layer8_round_trip_missing belum ada di servernya");

    Ok(())
}

#[laravel::test(app = silent_server)]
async fn a_restore_says_that_the_database_server_does_not_answer(app: Application) -> laravel::Result<()> {
    let Some(engine) = server_engine() else {
        return Ok(());
    };
    let folder = TempDir::new()?;
    let backup = folder.path().join("layer8.sql.gz");
    fs::write(&backup, broken_backup(engine))?;

    app.command_args(["db:restore", &backup.display().to_string()])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Server database di 127.0.0.1:9 tidak menjawab");

    Ok(())
}
