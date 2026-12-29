//! Backs Layer8's own database up and restores it with the programs of its engine.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use app::models::{
    BackupCopy, BackupDestination, BackupKey, BackupStatus, Change, ChangeAction, ComputeCategory, ComputeNode,
    CopyStatus, CryptKey, DestinationKind, Frequency, SelfBackup, SelfBackupPlan, SubjectType, User,
};
use app::support::own_database::{Database, Engine};
use app::support::rclone::sections;
use laravel::crypt::{Cipher, Encrypter};
use laravel::db::{AssertSqlSafe, Json};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::{crypt, db};
use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = "[lokal]\ntype = local\n";

/// How `rclone crypt` starts what it encrypts. The stand-in keeps the rest readable, which the real one doesn't.
const HEADER: &[u8] = b"RCLONE\0\0";

/// What the fake keeps for a file that it lists but can't read anymore.
const LOST: &[u8] = b"lost";

/// A key that the backup doesn't have.
const OLD_KEY: &str = "base64:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
const NEW_KEY: &str = "base64:AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=";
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

fn encrypted_database() -> Application {
    database_named("layer8_round_trip_encrypted")
}

fn rclone_database() -> Application {
    database_named("layer8_round_trip_rclone")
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
    programs_at(&[("lokal", folder)])
}

/// Keeps what `rclone` would keep at each of these places in its own folder.
fn programs_at(places: &[(&str, &Path)]) -> ProcessFake {
    let places: Vec<(String, PathBuf)> = places
        .iter()
        .map(|(name, folder)| ((*name).to_owned(), folder.to_path_buf()))
        .collect();
    let piped = places.clone();
    let mut fake = process::fake()
        .with("rclone *", move |process: &Invocation| rclone(&places, process))
        .with("sh *", move |process: &Invocation| pipe(&piped, process));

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

fn arguments(process: &Invocation) -> Vec<String> {
    process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

/// The settings that a run of `rclone` reads, from the file that it's given.
fn settings_in(file: &str) -> String {
    fs::read_to_string(file).unwrap_or_default()
}

/// The file that a path of `rclone` names with these settings, and whether `rclone crypt` encrypts it there.
fn file_at(places: &[(String, PathBuf)], config: &str, path: &str) -> (PathBuf, bool) {
    let named = path
        .split_once(':')
        .and_then(|(name, rest)| Some((sections(config).get(name)?.clone(), name, rest)));
    let Some((settings, name, rest)) = named else {
        return (PathBuf::from(path), false);
    };

    if settings.get("type").map(String::as_str) == Some("crypt") {
        let remote = &settings["remote"];
        let separator = if remote.ends_with([':', '/']) { "" } else { "/" };
        let (file, _) = file_at(places, config, &format!("{remote}{separator}{rest}"));

        return (PathBuf::from(format!("{}.bin", file.display())), true);
    }

    match places.iter().find(|(place, _)| place == name) {
        Some((_, folder)) => (folder.join(rest), false),
        None => (PathBuf::from(rest), false),
    }
}

fn read_at(places: &[(String, PathBuf)], config: &str, path: &str) -> Option<Vec<u8>> {
    let (file, is_encrypted) = file_at(places, config, path);
    let stored = fs::read(file).ok()?;

    Some(match is_encrypted {
        true => stored.strip_prefix(HEADER).expect("it was encrypted").to_vec(),
        false => stored,
    })
}

fn write_at(places: &[(String, PathBuf)], config: &str, path: &str, contents: &[u8]) {
    let (file, is_encrypted) = file_at(places, config, path);
    fs::create_dir_all(file.parent().expect("a file is in a folder")).expect("the folder can be made");
    let stored = match is_encrypted {
        true => [HEADER, contents].concat(),
        false => contents.to_vec(),
    };

    fs::write(file, stored).expect("the file can be written");
}

/// Copies a file from one storage to another, as `rclone cat` into `rclone rcat` does.
fn pipe(places: &[(String, PathBuf)], process: &Invocation) -> FakeResult {
    let arguments = arguments(process);
    let [_, script, _, _, target, notes, env, source_config, _, cat, source] = &arguments[..] else {
        panic!("unexpected: {}", process.command());
    };
    assert!(script.contains(" rcat ") && env == "env" && cat == "cat");
    fs::write(format!("{notes}/status"), "0\n").expect("the notes can be written");
    let source_config = settings_in(source_config.strip_prefix("RCLONE_CONFIG=").expect("its settings"));
    let target_config = settings_in(
        &process
            .env("RCLONE_CONFIG")
            .expect("there are settings")
            .to_string_lossy(),
    );
    let contents = read_at(places, &source_config, source).expect("the backup is there");
    write_at(places, &target_config, target, &contents);

    process::result()
}

fn rclone(places: &[(String, PathBuf)], process: &Invocation) -> FakeResult {
    let arguments = arguments(process);
    let config = settings_in(&process.env("RCLONE_CONFIG").unwrap_or_default().to_string_lossy());
    let local = |path: &str| file_at(places, &config, path).0;
    let missing = || {
        process::result()
            .exit_code(1)
            .error_output("ERROR : directory not found")
    };

    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["obscure", "-"] => process::result().output("hidden\n"),
        ["copyto", from, to] | ["moveto", from, to] => {
            let (file, is_encrypted) = file_at(places, &config, from);
            if is_encrypted && !fs::read(file).is_ok_and(|stored| stored.starts_with(HEADER)) {
                return process::result()
                    .exit_code(1)
                    .error_output("ERROR : Failed to copy: failed to authenticate decrypted block - bad password?");
            }
            let contents = read_at(places, &config, from).expect("the file is there");
            write_at(places, &config, to, &contents);

            if arguments[0] == "moveto" {
                fs::remove_file(local(from)).expect("the file can be moved");
            }

            process::result()
        }
        ["rcat", target] => {
            write_at(places, &config, target, process.input().unwrap_or_default());

            process::result()
        }
        // A file that an S3 server lists, but lost before it was read, only ends too soon...
        ["cat", target] if read_at(places, &config, target).as_deref() == Some(LOST) => process::result()
            .exit_code(1)
            .error_output("ERROR : Failed to send to output: unexpected EOF"),
        ["cat", target] => {
            read_at(places, &config, target).map_or_else(missing, |contents| process::result().output(contents))
        }
        ["lsjson", "--stat", "--files-only", target]
        | ["lsjson", "--stat", "--hash", target]
        | ["lsjson", "--stat", "--hash", "--files-only", target] => read_at(places, &config, target).map_or_else(
            || process::result().output("null\n"),
            |contents| process::result().output(json!({ "Size": contents.len() }).to_string()),
        ),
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
        ["delete", _, "--include", "*.partial{,.bin}", "--min-age", "1d"] => process::result(),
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

/// The tests that restore share the folder of [`previous_copies`], where a restore that fails on MySQL and
/// MariaDB reads its copy back, and each test deletes what is new there since it began. So they take turns.
static RESTORES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

async fn serve(folder: &Path, kind: &str, login: &[&str]) -> (tokio::process::Child, u16) {
    use std::net::TcpListener;
    use tokio::net::TcpStream;
    use tokio::time::{Duration, sleep, timeout};

    fs::create_dir(folder).unwrap();
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let mut server = tokio::process::Command::new("rclone")
        .args(["serve", kind, "--addr", &address.to_string()])
        .args(login)
        .arg(folder)
        .env("RCLONE_CONFIG", "")
        .env("RCLONE_CACHE_DIR", folder.with_extension("cache"))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    timeout(Duration::from_secs(15), async {
        while TcpStream::connect(address).await.is_err() {
            assert!(server.try_wait().unwrap().is_none(), "rclone serve {kind} stopped");
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("rclone started listening");
    (server, address.port())
}

#[laravel::test(app = rclone_database)]
#[ignore = "CI runs this with the rclone from the production image"]
async fn real_rclone_backs_up_copies_and_restores(app: Application) -> laravel::Result<()> {
    use app::support::rclone::Storage;

    app.command("migrate:fresh --force").await.assert_successful();
    let root = TempDir::new()?;
    let folder = |name: &str| root.path().join(name).display().to_string().replace('\\', "/");
    let local = Storage::open(CONFIG, &folder("local"))?;
    let archive = "server/one.tar.gz";
    let receive = |text: &str| {
        local.receive(vec!["printf".into(), "%s".into(), text.into()], archive, |_, error| {
            error.to_owned()
        })
    };
    assert_eq!(receive("original").await.unwrap().size, 8);
    assert!(receive("replacement").await.is_err());
    assert_eq!(local.read(archive, 0).await.unwrap(), b"original");

    let (mut sftp, port) = serve(&root.path().join("sftp"), "sftp", &["--user", "test", "--pass", "test"]).await;
    let pass = app::support::rclone::obscure("test").await.unwrap();
    let source = format!("[first]\ntype = sftp\nhost = 127.0.0.1\nport = {port}\nuser = test\npass = {pass}\n");
    let (mut s3, port) = serve(
        &root.path().join("s3"),
        "s3",
        &["--auth-key", "testKey,testSecretKey123456"],
    )
    .await;
    fs::create_dir(root.path().join("s3/bucket")).unwrap();
    let target = format!(
        "[second]\ntype = s3\nprovider = Other\nendpoint = http://127.0.0.1:{port}\naccess_key_id = testKey\nsecret_access_key = testSecretKey123456\nno_check_bucket = true\n"
    );
    let _turn = RESTORES.lock().await;
    let earlier_copies = previous_copies();
    User::factory().create().await?;
    let first = create!(BackupDestination {
        name: "Pertama",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(&source)?,
        folder: "first",
    })
    .await?;
    let mut second = create!(BackupDestination {
        name: "Kedua",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(&target)?,
        folder: "bucket/second",
    })
    .await?;
    let key = BackupKey::keep(&second, &CryptKey::random()?).await?;
    update!(second {
        encryption_key_id: key.id
    })
    .await?;
    create!(SelfBackupPlan {
        backup_destination_id: first.id,
        copy_destination_id: second.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let kept = rows().await?;
    app.command("db:backup").await.assert_successful();
    let copy = BackupCopy::query().first_or_fail().await?;
    assert_eq!(copy.status, CopyStatus::Succeeded, "{:?}", copy.failure);
    let path = SelfBackup::latest().await?.unwrap().path.unwrap();
    let name = path.strip_prefix("layer8/").unwrap();
    let encrypted = root.path().join(format!("s3/bucket/second/{path}.bin"));
    assert!(fs::read(encrypted)?.starts_with(HEADER));
    for (storage, suffix) in [("Pertama", ""), ("Kedua", ".bin")] {
        User::factory().create().await?;
        app.command(&format!("db:restore {name}{suffix} --storage={storage} --force"))
            .await
            .assert_successful();
        assert_eq!(rows().await?, kept, "{storage}");
    }
    sftp.kill().await?;
    s3.kill().await?;
    for copy in previous_copies().difference(&earlier_copies) {
        fs::remove_file(copy)?;
    }
    Ok(())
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
    let _turn = RESTORES.lock().await;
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

/// Layer8 encrypts its backups at one storage and copies them to another as they are there. Either one brings it
/// back, with the key that lies next to the encrypted one and APP_KEY, and so does that file once it's downloaded.
#[laravel::test(app = encrypted_database)]
async fn layer8_comes_back_from_an_encrypted_storage_and_from_its_copy(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let (first, second, downloads) = (TempDir::new()?, TempDir::new()?, TempDir::new()?);
    let _programs = programs_at(&[("lokal", first.path()), ("kedua", second.path())]);
    let _turn = RESTORES.lock().await;
    let earlier_copies = previous_copies();

    User::factory().create().await?;
    let mut lokal = create!(BackupDestination {
        name: "Lokal",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(CONFIG)?,
        folder: first.path().display().to_string().replace('\\', "/"),
    })
    .await?;
    let kedua = create!(BackupDestination {
        name: "Kedua",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string("[kedua]\ntype = local\n")?,
        folder: second.path().display().to_string().replace('\\', "/"),
    })
    .await?;
    let key = BackupKey::keep(&lokal, &CryptKey::random()?).await?;
    update!(lokal {
        encryption_key_id: key.id
    })
    .await?;
    create!(SelfBackupPlan {
        backup_destination_id: lokal.id,
        copy_destination_id: kedua.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let kept = rows().await?;

    let made = app.command("db:backup").await;
    made.assert_successful()
        .assert_error_output_contains("Salinannya juga disimpan di Kedua.");
    for step in ["Mem-backup database Layer8...", "Menyalin backup ke Kedua..."] {
        assert_eq!(made.error_output().matches(step).count(), 1, "{}", made.error_output());
    }
    let backup = SelfBackup::latest().await?.expect("a backup was made");
    assert_eq!(backup.encryption_key_id, Some(key.id));
    made.assert_error_output_contains(&format!("{}.bin.", backup.path.clone().unwrap_or_default()));
    let copy = BackupCopy::query().first_or_fail().await?;
    assert_eq!((copy.status, copy.encryption_key_id), (CopyStatus::Succeeded, None));
    let path = backup.path.expect("it's kept");
    let name = path.strip_prefix("layer8/").expect("it's in the folder of Layer8");
    let encrypted = first.path().join(format!("{path}.bin"));
    let key_file = first.path().join(format!("{path}.key"));
    assert!(fs::read(&encrypted)?.starts_with(HEADER));
    assert!(CryptKey::decrypt(&fs::read_to_string(&key_file)?)? == BackupKey::find_or_fail(key.id).await?.decrypted()?);
    assert!(!fs::read(second.path().join(&path))?.starts_with(HEADER));
    app.command("db:backups --storage=Lokal")
        .await
        .assert_successful()
        .assert_output_contains(&format!("{name}.bin"))
        .assert_output_contains("Ya");

    for (backup, storage) in [(format!("{name}.bin"), "Lokal"), (name.to_owned(), "Kedua")] {
        User::factory().create().await?;
        app.command(&format!("db:restore {backup} --storage={storage} --force"))
            .await
            .assert_successful();
        assert_eq!(rows().await?, kept, "{storage}");
    }

    // What is missing or wrong at the storage is said in words, and the database stays as it was...
    let restore = |backup: &str| app.command(&format!("db:restore {backup} --storage=Lokal --force"));
    restore(&format!("{}.bin", name.replacen("layer8-2", "layer8-1", 1)))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("tidak ada di Lokal");
    update!(lokal { name: "Lokal Saya" }).await?;
    app.command_args([
        "db:restore",
        "layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz",
        "--storage=Lokal Saya",
    ])
    .await
    .assert_exit_code(1)
    .assert_error_output_contains("db:backups --storage='Lokal Saya' menampilkan");
    update!(lokal { name: "Lokal" }).await?;
    let key_text = fs::read_to_string(&key_file)?;
    let (missing_key, cut) = (
        "tidak ada di sebelah backup di Lokal, atau kosong",
        "Kuncinya tidak membuka backup ini, atau file-nya terpotong.",
    );
    fs::write(&key_file, "")?;
    restore(&format!("{name}.bin"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains(missing_key);
    fs::remove_file(&key_file)?;
    restore(&format!("{name}.bin"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains(missing_key);
    fs::write(&key_file, LOST)?;
    restore(&format!("{name}.bin"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains(missing_key);
    fs::write(&key_file, &key_text)?;
    let stored = fs::read(&encrypted)?;
    fs::write(&encrypted, b"cut")?;
    restore(&format!("{name}.bin"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains(cut);
    fs::write(&encrypted, stored)?;
    assert_eq!(rows().await?, kept);

    let downloaded = downloads.path().join(format!("{name}.bin"));
    fs::copy(&encrypted, &downloaded)?;
    let restore = ["db:restore", &downloaded.display().to_string(), "--force"];
    app.command_args(restore)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("terenkripsi");
    fs::copy(&key_file, downloads.path().join(format!("{name}.key")))?;
    User::factory().create().await?;
    app.command_args(restore).await.assert_successful();
    assert_eq!(rows().await?, kept);

    fs::remove_file(downloads.path().join(format!("{name}.key")))?;
    app.command_args([restore[0], restore[1], restore[2], "--key="])
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Kunci yang diberikan lewat --key kosong.");
    User::factory().create().await?;
    let given = format!("--key={}", fs::read_to_string(&key_file)?);
    app.command_args([restore[0], restore[1], restore[2], &given])
        .await
        .assert_successful();
    assert_eq!(rows().await?, kept);

    for copy in previous_copies().difference(&earlier_copies) {
        fs::remove_file(copy)?;
    }

    Ok(())
}

/// After APP_KEY was changed, with the old key kept to read what it encrypted.
fn rotated() -> Application {
    app::testing::configure()
        .with_env("APP_KEY", NEW_KEY)
        .with_env("APP_PREVIOUS_KEYS", OLD_KEY)
        .create()
}

/// The key files next to an encrypted backup of Layer8 and next to its copy are written again with the new
/// APP_KEY, so that the new key alone restores either once the old one is gone.
#[laravel::test(app = rotated)]
async fn credentials_reencrypt_writes_the_key_files_again(app: Application) -> laravel::Result<()> {
    let (first, second) = (TempDir::new()?, TempDir::new()?);
    let _programs = programs_at(&[("lokal", first.path()), ("kedua", second.path())]);
    let old = Encrypter::new(OLD_KEY, Cipher::Aes256Cbc).expect("the test key is valid");
    let path = "layer8/layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz";
    let now = laravel::now().timestamp();
    let (mut kept, mut files) = (Vec::new(), Vec::new());

    for (name, folder) in [("lokal", first.path()), ("kedua", second.path())] {
        let storage = create!(BackupDestination {
            name,
            kind: DestinationKind::Other,
            config: old.encrypt_string(&format!("[{name}]\ntype = local\n"))?,
        })
        .await?;
        let key = CryptKey::random()?;
        let mut row = BackupKey::keep(&storage, &key).await?;
        let secret = old.encrypt_string(&serde_json::to_string(&key)?)?;
        update!(row { secret: secret.clone() }).await?;
        let file = folder.join(format!("{path}.key"));
        fs::create_dir_all(file.parent().expect("it's in a folder"))?;
        fs::write(&file, secret)?;
        kept.push((storage.id, row.id));
        files.push((file, key));
    }
    let backup = create!(SelfBackup {
        backup_destination_id: kept[0].0,
        status: BackupStatus::Succeeded,
        path,
        size: 1u64,
        key_fingerprint: "1a2b3c4d5e6f",
        started_at: now,
        finished_at: now,
        encryption_key_id: kept[0].1,
    })
    .await?;
    create!(BackupCopy {
        self_backup_id: backup.id,
        backup_destination_id: kept[1].0,
        encryption_key_id: kept[1].1,
        status: CopyStatus::Succeeded,
        finished_at: now,
        created_at: now,
    })
    .await?;

    app.command("credentials:reencrypt")
        .await
        .assert_successful()
        .assert_error_output_contains("2 file kunci di sebelah backup Layer8 yang terenkripsi ditulis ulang.");

    let only_new = Encrypter::new(NEW_KEY, Cipher::Aes256Cbc).expect("the test key is valid");
    for (file, key) in files {
        let opened: CryptKey = serde_json::from_str(&only_new.decrypt_string(&fs::read_to_string(&file)?)?)?;
        assert_eq!(opened, key, "{}", file.display());
    }

    Ok(())
}

/// Restores what an older Layer8 backed up, which lacks the tables and columns of the newer one, as when a
/// server comes back with a newer Layer8 than the one that made its backup.
#[laravel::test(app = older_database)]
async fn a_backup_of_an_older_layer8_is_restored(app: Application) -> laravel::Result<()> {
    let folder = TempDir::new()?;
    let _programs = programs(folder.path());
    let _turn = RESTORES.lock().await;
    let earlier_copies = previous_copies();

    for older in [
        "before encrypting and copying backups",
        "before backing up Layer8",
        "before access per client",
        "before logging in in two steps",
    ] {
        app.command("migrate:fresh --force").await.assert_successful();
        User::factory().create().await?;

        if matches!(
            older,
            "before encrypting and copying backups" | "before backing up Layer8"
        ) {
            for statement in [
                "DROP TABLE backup_copies",
                "DROP TABLE backup_keys",
                "ALTER TABLE backup_destinations DROP COLUMN encryption_key_id",
                "ALTER TABLE backups DROP COLUMN encryption_key_id",
                "ALTER TABLE self_backups DROP COLUMN encryption_key_id",
                "ALTER TABLE backup_plans DROP COLUMN copy_destination_id",
                "ALTER TABLE self_backup_plans DROP COLUMN copy_destination_id",
            ] {
                db::default_connection()?
                    .query(AssertSqlSafe(statement))
                    .statement()
                    .await?;
            }
            db::query!("DELETE FROM migrations WHERE migration LIKE '2026_12_27_11%'")
                .statement()
                .await?;
        }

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
        } else if older == "before logging in in two steps" {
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
    let _turn = RESTORES.lock().await;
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
