//! Second copies of backups at another storage, and storages that keep backups encrypted.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use app::actions::{
    Aged, back_up, copy_backup, copy_told, delete_copy, expired, fail_copy, send_alerts, start_due_backups,
    start_due_copies,
};
use app::graph::{Graph, ProblemCode};
use app::models::{
    AlertSending, Backup, BackupCopy, BackupDestination, BackupKey, BackupPlace, BackupPlan, BackupStatus, Change,
    ChangeAction, ComputeCategory, ComputeNode, CopyStatus, CryptKey, DataStore, DestinationKind, Frequency,
    KEPT_AT_LEAST, SelfBackup, SelfBackupPlan, SendingState, ServerConnection, User,
};
use app::support::rclone::sections;
use app::testing::{stored_sessions, with_stored_sessions};
use laravel::crypt;
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const FOUND: &str = "store\tpostgres\t17.2\ndatabase\t1000\tshop\n";

/// How `rclone crypt` starts what it encrypts. The fake keeps the rest readable, which the real one doesn't.
const HEADER: &[u8] = b"RCLONE\0\0";

const SHOP: &str = "vps-1/PostgreSQL-vps-1/shop/shop";

const TELEGRAM: &str = "api.telegram.org/*";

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

/// The files at every storage as `rclone` keeps them, by where they lie, and the places that refuse to keep any.
#[derive(Clone, Default)]
struct World {
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    refusing: Arc<Mutex<Vec<String>>>,
}

impl World {
    fn fake(&self) -> ProcessFake {
        let (kept, piped) = (self.clone(), self.clone());

        let fake = process::fake()
            .with("ssh *", FOUND)
            .with("sh *", move |process: &Invocation| piped.pipe(process))
            .with("rclone *", move |process: &Invocation| kept.rclone(process))
            .with(
                "mysqldump --version",
                "mysqldump  Ver 8.4.0 for Linux on x86_64 (MySQL Community Server - GPL)",
            );

        DUMPS
            .iter()
            .fold(fake, |fake, (pattern, dump)| fake.with(pattern, writing(dump)))
            .prevent_stray_processes()
    }

    fn refuse(&self, root: &str) {
        self.refusing.lock().unwrap().push(root.to_owned());
    }

    fn accept(&self) {
        self.refusing.lock().unwrap().clear();
    }

    fn refuses(&self, at: &str) -> bool {
        self.refusing.lock().unwrap().iter().any(|root| at.starts_with(root))
    }

    /// The files under a folder, by their names there.
    fn at(&self, root: &str) -> Vec<String> {
        let files = self.files.lock().unwrap();

        files
            .keys()
            .filter_map(|path| path.strip_prefix(root))
            .map(str::to_owned)
            .collect()
    }

    fn rclone(&self, process: &Invocation) -> FakeResult {
        let arguments = arguments(process);
        let config = config_of(process);
        let mut files = self.files.lock().unwrap();
        let missing = || process::result().exit_code(1).error_output("ERROR : object not found");

        match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["config", "dump"] => process::result().output(json!(sections(&read(&config))).to_string()),
            ["obscure", "-"] => process::result().output("hidden\n"),
            ["copyto", from, to] => {
                let (at, is_encrypted) = place(&config, to);
                if self.refuses(&at) {
                    return refused();
                }
                let contents = std::fs::read(from).expect("the dump can be read");
                files.insert(at, sealed(&contents, is_encrypted));
                process::result()
            }
            ["rcat", target] => {
                let (at, is_encrypted) = place(&config, target);
                if self.refuses(&at) {
                    return refused();
                }
                files.insert(at, sealed(process.input().unwrap_or_default(), is_encrypted));
                process::result()
            }
            ["cat", target] | ["cat", "--offset", "0", "--count", _, target] => {
                let (at, is_encrypted) = place(&config, target);
                files
                    .get(&at)
                    .map_or_else(missing, |stored| process::result().output(opened(stored, is_encrypted)))
            }
            ["moveto", from, to] => {
                let (from, to) = (place(&config, from).0, place(&config, to).0);
                let contents = files.remove(&from).expect("there's something to move");
                files.insert(to, contents);
                process::result()
            }
            ["lsjson", "--stat", "--files-only", target]
            | ["lsjson", "--stat", "--hash", target]
            | ["lsjson", "--stat", "--hash", "--files-only", target] => {
                let (at, is_encrypted) = place(&config, target);
                let Some(stored) = files.get(&at) else {
                    return process::result().output("null\n");
                };
                let size = match is_encrypted && stored.starts_with(HEADER) {
                    true => opened(stored, true).len(),
                    false => stored.len(),
                };
                let hashes = match is_encrypted {
                    true => json!({}),
                    false => json!({ "md5": checksum(stored) }),
                };
                process::result().output(json!({ "Size": size, "Hashes": hashes }).to_string())
            }
            ["hashsum", "md5", "--download", target] => {
                let (at, is_encrypted) = place(&config, target);
                files.get(&at).map_or_else(missing, |stored| {
                    if is_encrypted && !stored.starts_with(HEADER) {
                        return process::result().exit_code(1).error_output(
                            "ERROR : Failed to copy: failed to authenticate decrypted block - bad password?",
                        );
                    }
                    process::result().output(format!("{}  {target}\n", checksum(&opened(stored, is_encrypted))))
                })
            }
            ["delete", _, "--include", "*.partial{,.bin}", "--min-age", "1d"] => process::result(),
            ["about", "--json", _] => process::result()
                .exit_code(1)
                .error_output("ERROR : doesn't support about"),
            ["deletefile", target] => {
                let (at, _) = place(&config, target);
                if self.refuses(&at) {
                    return refused();
                }
                files.remove(&at).map_or_else(missing, |_| process::result())
            }
            _ => panic!("unexpected: {}", process.command()),
        }
    }

    /// Keeps a dump or a copy, or tries a restore.
    fn pipe(&self, process: &Invocation) -> FakeResult {
        let arguments = arguments(process);
        let [_, script, _, _, target, notes, command @ ..] = &arguments[..] else {
            panic!("unexpected: {}", process.command());
        };
        std::fs::write(format!("{notes}/status"), "0\n").expect("the notes can be written");
        let (at, is_encrypted) = place(&config_of(process), target);
        let mut files = self.files.lock().unwrap();

        if !script.contains(" rcat ") {
            return match files.get(&at).map(|stored| opened(stored, is_encrypted)) {
                Some(contents) if contents == b"dump" => process::result().output("2\n"),
                _ => process::result().exit_code(1).error_output("the file is damaged"),
            };
        }

        let contents = match command {
            [ssh, .., remote] if ssh == "ssh" => {
                if remote.contains("tar -c") {
                    std::fs::write(format!("{notes}/errors"), "layer8-entries 1\n").expect("the notes can be written");
                }
                b"dump".to_vec()
            }
            [env, source_config, _, cat, source] if env == "env" && cat == "cat" => {
                let source_config = source_config.strip_prefix("RCLONE_CONFIG=").expect("its settings");
                let (from, was_encrypted) = place(source_config, source);
                match files.get(&from) {
                    Some(stored) => opened(stored, was_encrypted),
                    None => return process::result().exit_code(1).error_output("ERROR : object not found"),
                }
            }
            _ => panic!("unexpected: {}", process.command()),
        };

        if self.refuses(&at) {
            return refused();
        }
        files.insert(at, sealed(&contents, is_encrypted));

        process::result()
    }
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

fn arguments(process: &Invocation) -> Vec<String> {
    process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

fn config_of(process: &Invocation) -> String {
    process
        .env("RCLONE_CONFIG")
        .map(|config| config.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read(config: &str) -> String {
    std::fs::read_to_string(config).expect("the settings can be read")
}

/// Where `rclone` keeps a path with these settings, and whether it encrypts it there.
fn place(config: &str, target: &str) -> (String, bool) {
    let (name, path) = target.split_once(':').expect("a place in the settings");

    match sections(&read(config)).get(name) {
        Some(settings) if settings.get("type").map(String::as_str) == Some("crypt") => {
            let remote = &settings["remote"];
            let separator = if remote.ends_with([':', '/']) { "" } else { "/" };
            (format!("{remote}{separator}{path}.bin"), true)
        }
        _ => (target.to_owned(), false),
    }
}

fn sealed(contents: &[u8], is_encrypted: bool) -> Vec<u8> {
    match is_encrypted {
        true => [HEADER, contents].concat(),
        false => contents.to_vec(),
    }
}

fn opened(stored: &[u8], is_encrypted: bool) -> Vec<u8> {
    match is_encrypted {
        true => stored.strip_prefix(HEADER).expect("it was encrypted").to_vec(),
        false => stored.to_vec(),
    }
}

/// What the fake takes for the MD5 of what a file holds.
fn checksum(contents: &[u8]) -> String {
    format!("{:x}", contents.iter().map(|byte| u64::from(*byte)).sum::<u64>())
}

fn refused() -> FakeResult {
    process::result().exit_code(1).error_output("ERROR : 403 Forbidden")
}

const FIRST: &str = "layer8:backups/first/";
const SECOND: &str = "layer8:backups/second/";

async fn storage(app: &Application, admin: &User, name: &str, folder: &str) -> laravel::Result<BackupDestination> {
    app.post("/backup-destinations")
        .json(
            json!({ "name": name, "kind": "s3", "endpoint": "https://account.r2.cloudflarestorage.com",
            "folder": folder, "access_key_id": "key-id", "secret_access_key": "very-secret" }),
        )
        .from("/backups")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();

    BackupDestination::query()
        .filter(BackupDestination::name.eq(name))
        .first_or_fail()
        .await
}

fn schedule(first: u64, second: Option<u64>) -> Value {
    json!({ "backup_destination_id": first, "copy_destination_id": second, "frequency": "daily", "hour": 2,
        "timezone": "Asia/Jakarta", "keep_days": 7, "tests_restores": false })
}

/// Backs up the database of a server to the first storage, and copies it to the second, for the first time.
async fn plan(app: &Application, admin: &User) -> laravel::Result<(BackupPlan, BackupDestination, BackupDestination)> {
    let (server, first, second) = server_and_storages(app, admin).await?;

    app.post("/backup-plans")
        .json(json!({
            "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
            "schedule": schedule(first.id, Some(second.id)),
        }))
        .from("/backups")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();

    Ok((BackupPlan::query().first_or_fail().await?, first, second))
}

/// Backs up a folder of a server like `plan` backs up its database.
async fn folder_plan(app: &Application, admin: &User) -> laravel::Result<BackupPlan> {
    let (server, first, second) = server_and_storages(app, admin).await?;

    app.post("/file-plans")
        .json(
            json!({ "compute_node_id": server.id, "paths": ["/srv/app"], "leave_out": [], "volume": null,
            "schedule": schedule(first.id, Some(second.id)) }),
        )
        .from("/backups")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();

    BackupPlan::query().first_or_fail().await
}

async fn server_and_storages(
    app: &Application,
    admin: &User,
) -> laravel::Result<(ComputeNode, BackupDestination, BackupDestination)> {
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.10",
        port: 22,
        username: "root",
        host_key: "",
    })
    .await?;
    let first = storage(app, admin, "Pertama", "backups/first/").await?;
    let second = storage(app, admin, "Kedua", "backups/second/").await?;

    Ok((server, first, second))
}

async fn problems(plan: &BackupPlan) -> laravel::Result<Vec<ProblemCode>> {
    let graph = Graph::load().await?;
    let name = &graph
        .find::<DataStore>(plan.data_store_id)
        .expect("the data store exists")
        .name;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.label == *name)
        .map(|problem| problem.code)
        .collect())
}

async fn copy_of(backup: &Backup) -> laravel::Result<BackupCopy> {
    BackupCopy::query()
        .filter(BackupCopy::backup_id.eq(backup.id))
        .first_or_fail()
        .await
}

fn at(moment: &str) -> Timestamp {
    moment.parse().expect("the moment is valid")
}

#[laravel::test]
async fn a_backup_is_copied_to_the_second_storage_and_tried_out_from_either(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, _, second) = plan(&app, &admin).await?;

    let backup = Backup::query().first_or_fail().await?;
    assert_eq!(backup.status, BackupStatus::Succeeded);
    let copy = copy_of(&backup).await?;
    assert_eq!(copy.status, CopyStatus::Succeeded);
    assert_eq!((copy.tries, copy.backup_destination_id), (1, second.id));
    let name = format!("{SHOP}-2026-12-23-100000.dump");
    assert_eq!(world.at(FIRST), [name.as_str()]);
    assert_eq!(world.at(SECOND), [name.as_str()]);
    // Where the copy went stays known after its backup, plan, or server are gone...
    let remembered: Vec<String> = BackupPlace::query()
        .filter(BackupPlace::backup_destination_id.eq(second.id))
        .pluck(BackupPlace::path)
        .await?;
    let server = backup.files.0[0].path().split('/').next().unwrap_or_default();
    assert_eq!(remembered, [server]);

    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("plans.0.copy_destination_id", second.id)
        .equals("plans.0.backups.0.copy.status", "succeeded");

    // The first storage lost the file, and the second still has it...
    world.files.lock().unwrap().remove(&format!("{FIRST}{name}"));
    app.post(format!("/backups/{}/test", backup.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let tested = Backup::find_or_fail(backup.id).await?;
    assert!(tested.test_failure.is_some());
    app.post(format!("/backups/{}/test", backup.id))
        .json(json!({ "side": "copy" }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let tested = Backup::find_or_fail(backup.id).await?;
    assert!(tested.tested_at.is_some() && tested.test_failure.is_none());
    let download = app
        .get(format!("/backups/{}/files/0?side=copy", backup.id))
        .acting_as(&admin)
        .await;
    download.assert_ok();
    assert_eq!(download.text(), "dump");
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

    Ok(())
}

#[laravel::test]
async fn a_backup_without_a_copy_that_arrived_has_no_second_side(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    plan(&app, &admin).await?;
    let backup = Backup::query().first_or_fail().await?;
    let mut copy = copy_of(&backup).await?;
    update!(copy {
        status: CopyStatus::Failed
    })
    .await?;

    app.get(format!("/backups/{}/files/0?side=copy", backup.id))
        .acting_as(&admin)
        .await
        .assert_not_found();
    app.post(format!("/backups/{}/test", backup.id))
        .json(json!({ "side": "copy" }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_not_found();
    assert!(!Backup::find_or_fail(backup.id).await?.is_testing);
    app.get(format!("/backups/{}/files/0", backup.id))
        .acting_as(&admin)
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_storage_is_removed_only_while_no_copy_from_or_to_it_runs(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, first, second) = plan(&app, &admin).await?;
    let third = storage(&app, &admin, "Ketiga", "backups/third/").await?;
    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(third.id, None))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let backup = Backup::query().first_or_fail().await?;
    let mut copy = copy_of(&backup).await?;
    update!(copy {
        status: CopyStatus::Running
    })
    .await?;

    // A copy that ends after its row is gone would leave a file at the second storage that nothing knows...
    for storage in [&first, &second] {
        app.delete(format!("/backup-destinations/{}", storage.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_invalid_messages(&[("destination", "sedang disalin dari atau ke sini")]);
    }
    assert!(BackupDestination::find(first.id).await?.is_some());
    assert_eq!(copy_of(&backup).await?.status, CopyStatus::Running);

    update!(copy {
        status: CopyStatus::Failed
    })
    .await?;
    app.delete(format!("/backup-destinations/{}", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    assert!(BackupCopy::find(copy.id).await?.is_none());
    assert!(Backup::find(backup.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_plan_copies_only_to_another_storage_that_stays_while_it_does(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let (plan, first, second) = plan(&app, &admin).await?;

    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(first.id, Some(first.id)))
        .acting_as(&admin)
        .await
        .assert_invalid(&["copy_destination_id"]);
    app.delete(format!("/backup-destinations/{}", second.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["destination"]);

    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(first.id, None))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(BackupPlan::find_or_fail(plan.id).await?.copy_destination_id, None);
    app.delete(format!("/backup-destinations/{}", second.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    Ok(())
}

/// The backups of Layer8 kept at a storage go with it, and so do their copies at another one, which nothing
/// would try again or tell about anymore.
#[laravel::test]
async fn a_storage_that_goes_takes_the_copies_of_layer8_kept_there(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let second = storage(&app, &admin, "Kedua", "kedua").await?;
    let mut copies = Vec::new();
    for name in ["Lama", "Baru"] {
        let first = storage(&app, &admin, name, &name.to_lowercase()).await?;
        let backup = create!(SelfBackup {
            backup_destination_id: first.id,
            status: BackupStatus::Succeeded,
            key_fingerprint: "1a2b3c4d5e6f",
            started_at: laravel::now().timestamp(),
        })
        .await?;
        copies.push((first, BackupCopy::of_self_backup(&backup, second.id).await?));
    }
    let [(old, gone), (_, kept)] = &copies[..] else {
        unreachable!("two storages keep a backup each");
    };

    app.delete(format!("/backup-destinations/{}", old.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    assert!(BackupCopy::find(gone.id).await?.is_none());
    assert!(BackupCopy::find(kept.id).await?.is_some());

    Ok(())
}

const THIRD: &str = "layer8:backups/third/";

/// The second copy is there for the day that the first storage dies. Removing that storage keeps the backups
/// whose copy arrived, now at the second storage with the key of their copy: listed, restorable, and deleted by
/// the rule of that side. Only the backup without a copy is forgotten, and the page counts both beforehand.
#[laravel::test]
async fn removing_a_dead_first_storage_keeps_the_backups_that_were_copied(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let (plan, first, second) = plan(&app, &admin).await?;
    app.post(format!("/backup-destinations/{}/encryption", second.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let key = BackupDestination::find_or_fail(second.id).await?.encryption_key_id;
    for _ in 0..2 {
        start_backup_now(&app, &admin, &plan).await;
    }
    world.refuse(SECOND);
    start_backup_now(&app, &admin, &plan).await;
    world.accept();
    let uncopied = Backup::query().latest(Backup::id).first_or_fail().await?;
    assert_eq!(copy_of(&uncopied).await?.status, CopyStatus::Waiting);
    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(&format!("removals.{}", first.id), json!({ "kept": 3, "forgotten": 1 }))
        .missing(&format!("removals.{}", second.id));

    world.refuse(FIRST);
    let third = storage(&app, &admin, "Ketiga", "backups/third/").await?;
    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(third.id, Some(second.id)))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    app.delete(format!("/backup-destinations/{}", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    let kept = Backup::query().order_by(Backup::id).get().await?;
    assert_eq!(kept.len(), 3);
    assert!(kept.iter().all(|backup| backup.backup_destination_id == second.id));
    let keys: Vec<Option<u64>> = kept.iter().map(|backup| backup.encryption_key_id).collect();
    assert_eq!(keys, [None, key, key]);
    assert!(Backup::find(uncopied.id).await?.is_none());
    assert_eq!(BackupCopy::query().count().await?, 0);
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("plans.0.backups", 3)
        .equals("plans.0.backups.0.backup_destination_id", second.id);
    for backup in &kept {
        app.post(format!("/backups/{}/test", backup.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
        let tested = Backup::find_or_fail(backup.id).await?;
        assert!(tested.test_failure.is_none(), "{:?}", tested.test_failure);
        let download = app
            .get(format!("/backups/{}/files/0", backup.id))
            .acting_as(&admin)
            .await;
        assert_eq!(download.text(), "dump");
    }

    // Three newer copies at the second storage, and the kept ones are old enough to go there...
    for moment in ["2026-12-20T03:00:00Z", "2026-12-21T03:00:00Z", "2026-12-22T03:00:00Z"] {
        app.travel_to(at(moment));
        start_due_backups().await?;
    }
    assert!(
        Backup::query()
            .filter(Backup::id.is_in(kept.iter().map(|backup| backup.id).collect::<Vec<_>>()))
            .get()
            .await?
            .is_empty()
    );
    let at_second = world.at(SECOND);
    assert_eq!(at_second.len(), 3, "{at_second:?}");
    assert!(at_second.iter().all(|name| name.contains("2026-12-2")), "{at_second:?}");
    assert_eq!(world.at(THIRD).len(), 3);

    Ok(())
}

/// The same for Layer8's own backups.
#[laravel::test]
async fn removing_a_dead_first_storage_keeps_layer8s_backups_that_were_copied(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let first = storage(&app, &admin, "Pertama", "backups/first/").await?;
    let second = storage(&app, &admin, "Kedua", "backups/second/").await?;
    app.post(format!("/backup-destinations/{}/encryption", second.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let key = BackupDestination::find_or_fail(second.id).await?.encryption_key_id;
    let mut backups = Vec::new();
    for status in [CopyStatus::Succeeded, CopyStatus::Failed] {
        let backup = create!(SelfBackup {
            backup_destination_id: first.id,
            status: BackupStatus::Succeeded,
            key_fingerprint: "1a2b3c4d5e6f",
            started_at: laravel::now().timestamp(),
        })
        .await?;
        let mut copy = BackupCopy::of_self_backup(&backup, second.id).await?;
        update!(copy {
            status: status,
            encryption_key_id: key,
        })
        .await?;
        backups.push(backup);
    }
    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(&format!("removals.{}", first.id), json!({ "kept": 1, "forgotten": 1 }));

    app.delete(format!("/backup-destinations/{}", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    let copied = SelfBackup::find_or_fail(backups[0].id).await?;
    assert_eq!(copied.backup_destination_id, second.id);
    assert_eq!(copied.encryption_key_id, key);
    assert!(SelfBackup::find(backups[1].id).await?.is_none());
    assert_eq!(BackupCopy::query().count().await?, 0);
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("self_backup.backups", 1)
        .equals("self_backup.backups.0.backup_destination_id", second.id);

    Ok(())
}

#[laravel::test]
async fn a_copy_that_keeps_failing_is_tried_again_then_a_problem_of_its_own(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, ..) = plan(&app, &admin).await?;
    add_channel(&app, &admin).await;
    // The first backup was copied before the second storage broke...
    world.refuse(SECOND);
    start_backup_now(&app, &admin, &plan).await;

    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;
    assert_eq!(backup.status, BackupStatus::Succeeded);
    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Waiting, 1));
    assert!(copy.failure.as_deref().is_some_and(|failure| failure.contains("403")));
    assert_eq!(copy.retry_at, Some(at("2026-12-23T03:16:00Z")));
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

    app.travel_to(at("2026-12-23T03:15:59Z"));
    start_due_copies().await?;
    assert_eq!(copy_of(&backup).await?.tries, 1);
    app.travel_to(at("2026-12-23T03:16:00Z"));
    start_due_copies().await?;
    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Waiting, 2));
    assert_eq!(copy.retry_at, Some(at("2026-12-23T04:16:00Z")));
    assert!(told(&app).await?.iter().all(|text| !text.contains("Salinan kedua")));

    app.travel_to(at("2026-12-23T04:16:00Z"));
    start_due_copies().await?;
    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Failed, 3));
    let found = problems(&plan).await?;
    assert!(found.contains(&ProblemCode::BackupCopyFailed), "{found:?}");
    assert!(!found.contains(&ProblemCode::BackupFailed), "{found:?}");
    let told = told(&app).await?;
    let copy_told: Vec<&String> = told.iter().filter(|text| text.contains("Salinan kedua")).collect();
    assert_eq!(copy_told.len(), 1, "{told:?}");
    assert!(copy_told[0].contains("Salinan kedua backup terakhir gagal: ") && copy_told[0].contains("403"));
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("plans.0.backups.0.copy.status", "failed");

    world.accept();
    start_backup_now(&app, &admin, &plan).await;
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

    Ok(())
}

/// A failed copy is told for as long as no copy arrived, also to a chat that was away for hours, and dropped
/// unsent once a copy arrives.
#[laravel::test]
async fn a_failed_copy_is_told_while_no_copy_arrived(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, ..) = plan(&app, &admin).await?;
    add_channel(&app, &admin).await;
    let fail_every_try = async || -> laravel::Result<()> {
        world.refuse(SECOND);
        start_backup_now(&app, &admin, &plan).await;
        for _ in 0..2 {
            app.travel(1.hours());
            start_due_copies().await?;
        }
        assert!(problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

        Ok(())
    };
    let away_for = async |hours: i64| -> laravel::Result<()> {
        let _http = client::fake().with(
            TELEGRAM,
            client::response()
                .status(502)
                .json(json!({ "ok": false, "error_code": 502, "description": "Bad Gateway" })),
        );
        for _ in 0..hours {
            send_alerts().await?;
            app.travel(1.hours());
        }

        Ok(())
    };
    let copy_told = |told: &[String]| told.iter().filter(|text| text.contains("Salinan kedua")).count();

    fail_every_try().await?;
    away_for(2).await?;
    world.accept();
    start_backup_now(&app, &admin, &plan).await;
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));
    away_for(1).await?;
    let after_a_copy = told(&app).await?;
    assert_eq!(copy_told(&after_a_copy), 0, "{after_a_copy:?}");

    fail_every_try().await?;
    away_for(6).await?;
    let after_hours = told(&app).await?;
    assert_eq!(copy_told(&after_hours), 1, "{after_hours:?}");
    let states: Vec<SendingState> = AlertSending::query()
        .order_by(AlertSending::id)
        .get()
        .await?
        .iter()
        .map(|sending| sending.state)
        .collect();
    assert!(states.contains(&SendingState::Dropped), "{states:?}");
    assert!(!states.contains(&SendingState::Failed), "{states:?}");

    Ok(())
}

/// How many of the messages are about the folder of `folder_plan`, and say this.
fn about_the_folder(told: &[String], what: &str) -> usize {
    told.iter()
        .filter(|text| text.starts_with("MASALAH Folder server /srv/app (vps-1) | ") && text.contains(what))
        .count()
}

/// A failed backup of folders is told under what it is while no backup arrived, and dropped unsent, also after
/// hours of a chat that couldn't be reached, once one does.
#[laravel::test]
async fn a_failed_backup_of_folders_is_told_while_no_backup_arrived(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let plan = folder_plan(&app, &admin).await?;
    add_channel(&app, &admin).await;
    let fail_the_backup = async || -> laravel::Result<()> {
        world.refuse(FIRST);
        start_backup_now(&app, &admin, &plan).await;
        world.accept();
        assert!(problems(&plan).await?.contains(&ProblemCode::BackupFailed));

        Ok(())
    };

    fail_the_backup().await?;
    {
        let _unreachable = client::fake().with(
            TELEGRAM,
            client::response()
                .status(502)
                .json(json!({ "ok": false, "error_code": 502, "description": "Bad Gateway" })),
        );
        for _ in 0..2 {
            send_alerts().await?;
            app.travel(1.hours());
        }
    }
    start_backup_now(&app, &admin, &plan).await;
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupFailed));
    let after_a_backup = told(&app).await?;
    assert_eq!(
        about_the_folder(&after_a_backup, "Backup terakhir gagal"),
        0,
        "{after_a_backup:?}"
    );
    let states: Vec<SendingState> = AlertSending::query()
        .get()
        .await?
        .iter()
        .map(|sending| sending.state)
        .collect();
    assert!(states.contains(&SendingState::Dropped), "{states:?}");
    assert!(!states.contains(&SendingState::Failed), "{states:?}");

    fail_the_backup().await?;
    let failed = told(&app).await?;
    assert_eq!(about_the_folder(&failed, "Backup terakhir gagal"), 1, "{failed:?}");

    Ok(())
}

/// A failed second copy of folders is told under what it is while no copy arrived, and again when one fails
/// after a copy did.
#[laravel::test]
async fn a_failed_copy_of_folders_is_told_while_no_copy_arrived(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let plan = folder_plan(&app, &admin).await?;
    add_channel(&app, &admin).await;
    let fail_the_copy = async || -> laravel::Result<()> {
        world.refuse(SECOND);
        start_backup_now(&app, &admin, &plan).await;
        for _ in 0..2 {
            app.travel(1.hours());
            start_due_copies().await?;
        }
        world.accept();
        assert!(problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

        Ok(())
    };

    fail_the_copy().await?;
    let failed = told(&app).await?;
    assert_eq!(about_the_folder(&failed, "Salinan kedua"), 1, "{failed:?}");
    start_backup_now(&app, &admin, &plan).await;
    assert!(!problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));
    let after_a_copy = told(&app).await?;
    assert_eq!(about_the_folder(&after_a_copy, "Salinan kedua"), 0, "{after_a_copy:?}");
    fail_the_copy().await?;
    let again = told(&app).await?;
    assert_eq!(about_the_folder(&again, "Salinan kedua"), 1, "{again:?}");

    Ok(())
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
        .from("/notification-channels")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();
}

/// What the alerts that are due now tell the channel.
async fn told(app: &Application) -> laravel::Result<Vec<String>> {
    let http: HttpFake = client::fake().with(TELEGRAM, json!({ "ok": true, "result": {} }));
    send_alerts().await?;
    app.travel(1.minutes());

    Ok(http
        .sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect())
}

async fn start_backup_now(app: &Application, admin: &User, plan: &BackupPlan) {
    app.travel(1.minutes());
    app.post("/backups")
        .json(json!({ "backup_plan_id": plan.id }))
        .from("/backups")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();
}

/// `db:backup` says how the copy went, also when the queue got to it first, and never that it failed without
/// saying why.
#[laravel::test]
async fn the_outcome_of_a_copy_is_told_with_its_reason(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    plan(&app, &admin).await?;
    let mut copy = copy_of(&Backup::query().first_or_fail().await?).await?;
    assert_eq!(
        copy_told(&copy, "Kedua"),
        Ok("Salinannya juga disimpan di Kedua.".to_owned())
    );

    for status in [CopyStatus::Waiting, CopyStatus::Running] {
        update!(copy {
            status: status,
            failure: None,
        })
        .await?;
        assert_eq!(
            copy_told(&copy, "Kedua"),
            Ok("Antrean sedang menyalin backup ke Kedua.".to_owned())
        );
    }
    for (status, told) in [
        (
            CopyStatus::Waiting,
            "Salinan ke Kedua gagal dan nanti dicoba lagi: 403 Forbidden",
        ),
        (CopyStatus::Failed, "Salinan ke Kedua gagal: 403 Forbidden"),
    ] {
        update!(copy {
            status: status,
            failure: "403 Forbidden",
        })
        .await?;
        assert_eq!(copy_told(&copy, "Kedua"), Err(told.to_owned()));
    }

    Ok(())
}

#[laravel::test]
async fn a_copy_whose_worker_died_does_not_stay_running(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, ..) = plan(&app, &admin).await?;
    world.refuse(SECOND);
    start_backup_now(&app, &admin, &plan).await;
    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;

    // A worker took the second try and was killed, and the queue gave up on its job...
    let mut copy = copy_of(&backup).await?;
    update!(copy {
        status: CopyStatus::Running,
        tries: 2,
        started_at: laravel::now().timestamp()
    })
    .await?;
    fail_copy(copy.clone(), &laravel::Error::msg("the worker was killed")).await?;
    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Waiting, 2));
    assert_eq!(copy.failure.as_deref(), Some("Terhenti sebelum selesai."));

    // ...and the third try lost its job altogether.
    let mut copy = copy;
    update!(copy {
        status: CopyStatus::Running,
        tries: 3,
        started_at: laravel::now().timestamp()
    })
    .await?;
    app.travel(11.hours());
    start_due_copies().await?;
    assert_eq!(copy_of(&backup).await?.status, CopyStatus::Running);
    app.travel(2.hours());
    start_due_copies().await?;
    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Failed, 3));
    assert!(problems(&plan).await?.contains(&ProblemCode::BackupCopyFailed));

    Ok(())
}

/// A storage in the folder of the first one, by an address that doesn't tell it apart: another port of the same
/// server, which Layer8 can't know is one.
async fn hidden_twin(app: &Application, admin: &User) -> laravel::Result<BackupDestination> {
    app.post("/backup-destinations")
        .json(
            json!({ "name": "Kembar", "kind": "s3", "endpoint": "https://account.r2.cloudflarestorage.com:8443",
            "folder": "backups/first/", "access_key_id": "key-id", "secret_access_key": "very-secret" }),
        )
        .from("/backups")
        .acting_as(admin)
        .await
        .assert_redirect_back_without_errors();

    BackupDestination::query()
        .filter(BackupDestination::name.eq("Kembar"))
        .first_or_fail()
        .await
}

/// No form takes a second storage that keeps its files in the folder of the first, and a copy to one that was
/// moved there later copies nothing.
#[laravel::test]
async fn a_second_storage_in_the_folder_of_the_first_is_refused(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (server, first, mut second) = server_and_storages(&app, &admin).await?;
    let twin = storage(&app, &admin, "Kembar", "backups/first").await?;
    let refused = "Penyimpanan kedua memakai folder yang sama dengan Pertama, jadi tidak ada salinan kedua.";

    app.post("/backup-plans")
        .json(json!({
            "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
            "schedule": schedule(first.id, Some(twin.id)),
        }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("schedule.copy_destination_id", refused)]);
    app.post("/file-plans")
        .json(
            json!({ "compute_node_id": server.id, "paths": ["/srv/app"], "leave_out": [], "volume": null,
            "schedule": schedule(first.id, Some(twin.id)) }),
        )
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("schedule.copy_destination_id", refused)]);
    app.put("/self-backup-plan")
        .json(
            json!({ "backup_destination_id": first.id, "copy_destination_id": twin.id, "frequency": "daily",
            "hour": 2, "timezone": "Asia/Jakarta", "keep_days": 7 }),
        )
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("copy_destination_id", refused)]);
    assert_eq!(BackupPlan::query().count().await?, 0);

    app.post("/backup-plans")
        .json(json!({
            "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
            "schedule": schedule(first.id, Some(second.id)),
        }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let plan = BackupPlan::query().first_or_fail().await?;
    update!(second {
        folder: first.folder.clone()
    })
    .await?;
    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(first.id, Some(second.id)))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("copy_destination_id", refused)]);

    app.travel(1.days());
    start_backup_now(&app, &admin, &plan).await;
    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;
    let mut copy = copy_of(&backup).await?;
    assert_eq!(copy.status, CopyStatus::Waiting);
    assert_eq!(
        copy.failure.as_deref(),
        Some(
            "Penyimpanan itu memakai folder yang sama dengan Pertama, jadi salinannya akan menjadi backup itu sendiri. Pilih penyimpanan kedua di tempat lain."
        )
    );
    let path = backup.files.0[0].path().to_owned();
    assert!(world.at(FIRST).contains(&path));
    assert!(!delete_copy(copy.clone()).await?);
    update!(copy {
        status: CopyStatus::Failed
    })
    .await?;
    assert!(delete_copy(copy).await?);
    assert!(world.at(FIRST).contains(&path));

    Ok(())
}

/// A second storage that is the first by another address finds the backup where its copy goes, and keeps it.
/// The backup is that copy, as it holds the backup.
#[laravel::test]
async fn a_copy_to_the_first_storage_by_another_address_keeps_the_backup(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (server, first, _) = server_and_storages(&app, &admin).await?;
    let twin = hidden_twin(&app, &admin).await?;

    for (plans, body) in [
        (
            "/backup-plans",
            json!({
                "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
                "schedule": schedule(first.id, Some(twin.id)),
            }),
        ),
        (
            "/file-plans",
            json!({ "compute_node_id": server.id, "paths": ["/srv/app"], "leave_out": [], "volume": null,
            "schedule": schedule(first.id, Some(twin.id)) }),
        ),
    ] {
        app.post(plans)
            .json(body)
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
    }

    let backups = Backup::query().get().await?;
    assert_eq!(backups.len(), 2);
    for backup in backups {
        assert_eq!(backup.status, BackupStatus::Succeeded);
        let copy = copy_of(&backup).await?;
        assert_eq!((copy.status, copy.failure), (CopyStatus::Succeeded, None));
        let path = backup.files.0[0].path().to_owned();
        assert!(world.at(FIRST).contains(&path), "{path}");
    }

    Ok(())
}

/// What lies where a copy goes and isn't the backup stays as it is, and the copy fails.
#[laravel::test]
async fn a_copy_replaces_nothing_that_lies_where_it_goes(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let theirs = format!("{SECOND}{SHOP}-2026-12-23-100000.dump");
    world.files.lock().unwrap().insert(theirs.clone(), b"theirs".to_vec());

    plan(&app, &admin).await?;

    let copy = copy_of(&Backup::query().first_or_fail().await?).await?;
    assert_eq!(copy.status, CopyStatus::Waiting);
    assert_eq!(
        copy.failure.as_deref(),
        Some(
            "Sudah ada file lain dengan nama yang sama di tempat salinannya, jadi tidak ada yang disalin atau diganti."
        )
    );
    assert_eq!(world.files.lock().unwrap()[&theirs], b"theirs");

    Ok(())
}

/// A copy that doesn't match its backup never gets the name of one, and nothing is left of it.
#[laravel::test]
async fn a_copy_that_doesnt_match_its_backup_leaves_nothing(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, ..) = plan(&app, &admin).await?;
    let copied = world.at(SECOND);
    app.travel(1.days());
    world.refuse(SECOND);
    start_backup_now(&app, &admin, &plan).await;
    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;
    world.files.lock().unwrap().insert(
        format!("{FIRST}{SHOP}-2026-12-24-100100.dump"),
        b"dump, changed".to_vec(),
    );
    world.accept();

    app.travel(15.minutes());
    start_due_copies().await?;

    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.tries), (CopyStatus::Waiting, 2));
    assert_eq!(
        copy.failure.as_deref(),
        Some("Salinannya 13 byte, padahal backup-nya 4 byte.")
    );
    assert_eq!(world.at(SECOND), copied);

    Ok(())
}

/// A copy of Layer8's own backup at the first storage by another address, with another key, leaves the key of
/// the backup where it is, and so the backup readable.
#[laravel::test]
async fn a_copy_of_layer8_to_the_first_storage_by_another_address_keeps_its_key(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let first = storage(&app, &admin, "Pertama", "backups/first/").await?;
    let twin = hidden_twin(&app, &admin).await?;
    for storage in [&first, &twin] {
        app.post(format!("/backup-destinations/{}/encryption", storage.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
    }
    let key_id = BackupDestination::find_or_fail(first.id).await?.encryption_key_id;
    let key = BackupKey::find_or_fail(key_id.expect("the first storage encrypts"))
        .await?
        .decrypted()?;
    let path = "layer8/layer8-2026-12-23-100000-0123456789ab-k3x9q2.sql.gz";
    world.files.lock().unwrap().extend([
        (format!("{FIRST}{path}.bin"), [HEADER, b"layer8"].concat()),
        (format!("{FIRST}{path}.key"), key.encrypted()?.into_bytes()),
    ]);
    let kept = world.files.lock().unwrap().clone();
    let backup = create!(SelfBackup {
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        path: path,
        size: 6u64,
        key_fingerprint: "0123456789ab",
        started_at: laravel::now().timestamp(),
        encryption_key_id: key_id,
    })
    .await?;

    let copy = copy_backup(BackupCopy::of_self_backup(&backup, twin.id).await?).await?;

    assert_eq!(copy.status, CopyStatus::Waiting);
    assert_eq!(
        copy.failure.as_deref(),
        Some("Sudah ada kunci lain di tempat kunci salinannya, jadi tidak ada yang disalin atau diganti.")
    );
    assert_eq!(*world.files.lock().unwrap(), kept);

    Ok(())
}

async fn stored_at(
    name: &str,
    kind: DestinationKind,
    folder: &str,
    config: &str,
) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind,
        config: crypt::encrypt_string(config)?,
        folder,
        checked_at: laravel::now().timestamp(),
    })
    .await
}

#[laravel::test]
async fn two_storages_that_may_differ_can_keep_a_second_copy(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.10",
        port: 22,
        username: "root",
        host_key: "",
    })
    .await?;

    let drive_a = stored_at(
        "Drive-A",
        DestinationKind::Drive,
        "",
        "[layer8]\ntype = drive\nclient_id = cid-a\n",
    )
    .await?;
    let drive_b = stored_at(
        "Drive-B",
        DestinationKind::Drive,
        "",
        "[layer8]\ntype = drive\nclient_id = cid-b\n",
    )
    .await?;
    let sftp_a = stored_at(
        "SFTP-A",
        DestinationKind::Sftp,
        "/backups",
        "[layer8]\ntype = sftp\nhost = 10.0.0.1\nport = 22\nuser = backup\nhost_keys = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAaWInRmUC8VNAeWBlP7NsAoYLyWBR8zserverA\n",
    )
    .await?;
    let sftp_b = stored_at(
        "SFTP-B",
        DestinationKind::Sftp,
        "/backups",
        "[layer8]\ntype = sftp\nhost = 10.0.0.2\nport = 22\nuser = backup\nhost_keys = ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQserverB\n",
    )
    .await?;
    let drop_a = stored_at(
        "Dropbox-A",
        DestinationKind::Other,
        "backups",
        "[a]\ntype = dropbox\ntoken = {\"access_token\":\"tokA\"}\n",
    )
    .await?;
    let drop_b = stored_at(
        "Dropbox-B",
        DestinationKind::Other,
        "backups",
        "[b]\ntype = dropbox\ntoken = {\"access_token\":\"tokB\"}\n",
    )
    .await?;

    for (first, second) in [(drive_a.id, drive_b.id), (sftp_a.id, sftp_b.id), (drop_a.id, drop_b.id)] {
        app.post("/backup-plans")
            .json(json!({
                "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
                "schedule": schedule(first, Some(second)),
            }))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
        app.put("/self-backup-plan")
            .json(json!({
                "backup_destination_id": first, "copy_destination_id": second, "frequency": "daily",
                "hour": 2, "timezone": "Asia/Jakarta", "keep_days": 7
            }))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
        BackupPlan::query().delete().await?;
        SelfBackupPlan::query().delete().await?;
        SelfBackup::query().delete().await?;
        BackupCopy::query().delete().await?;
        Backup::query().delete().await?;
    }

    Ok(())
}

#[laravel::test]
async fn retention_leaves_a_file_the_copy_did_not_write(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let theirs = format!("{SECOND}{SHOP}-2026-12-01-100000.dump");
    world.files.lock().unwrap().insert(theirs.clone(), b"theirs".to_vec());
    plan(&app, &admin).await?;
    let first = Backup::query().first_or_fail().await?;
    assert_eq!(copy_of(&first).await?.status, CopyStatus::Waiting);
    assert_eq!(world.files.lock().unwrap()[&theirs], b"theirs");
    app.travel(15.minutes());
    start_due_copies().await?;
    app.travel(1.hours());
    start_due_copies().await?;
    assert_eq!(copy_of(&first).await?.status, CopyStatus::Failed);
    assert_eq!(world.files.lock().unwrap()[&theirs], b"theirs");

    for moment in ["2026-12-20T03:00:00Z", "2026-12-21T03:00:00Z", "2026-12-22T03:00:00Z"] {
        app.travel_to(at(moment));
        start_due_backups().await?;
    }

    assert!(Backup::find(first.id).await?.is_none());
    assert_eq!(world.files.lock().unwrap()[&theirs], b"theirs");

    Ok(())
}

#[laravel::test]
async fn retention_deletes_a_leftover_that_holds_the_backup(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    plan(&app, &admin).await?;
    let first = Backup::query().first_or_fail().await?;
    let mut copy = copy_of(&first).await?;
    assert_eq!(copy.status, CopyStatus::Succeeded);
    let copied = format!("{SECOND}{}", first.files.0[0].path());
    assert!(world.files.lock().unwrap().contains_key(&copied));
    update!(copy {
        status: CopyStatus::Failed,
        tries: 3,
        failure: "Terhenti sebelum selesai.",
    })
    .await?;

    for moment in ["2026-12-20T03:00:00Z", "2026-12-21T03:00:00Z", "2026-12-22T03:00:00Z"] {
        app.travel_to(at(moment));
        start_due_backups().await?;
    }

    assert!(Backup::find(first.id).await?.is_none());
    assert!(!world.files.lock().unwrap().contains_key(&copied));

    Ok(())
}

#[laravel::test]
async fn retention_of_layer8_deletes_only_the_copy_it_wrote(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let first = storage(&app, &admin, "Pertama", "backups/first/").await?;
    let second = storage(&app, &admin, "Kedua", "backups/second/").await?;
    for storage in [&first, &second] {
        app.post(format!("/backup-destinations/{}/encryption", storage.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
    }
    let first_key = BackupKey::find_or_fail(
        BackupDestination::find_or_fail(first.id)
            .await?
            .encryption_key_id
            .expect("the first storage encrypts"),
    )
    .await?
    .decrypted()?;
    let second_key_id = BackupDestination::find_or_fail(second.id).await?.encryption_key_id;
    let second_key = BackupKey::find_or_fail(second_key_id.expect("the second storage encrypts"))
        .await?
        .decrypted()?;
    create!(SelfBackupPlan {
        backup_destination_id: first.id,
        copy_destination_id: second.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;

    let foreign_path = "layer8/layer8-2026-12-01-100000-0123456789ab-k3x9q2.sql.gz";
    let leftover_path = "layer8/layer8-2026-12-02-100000-0123456789ab-k3x9q2.sql.gz";
    world.files.lock().unwrap().extend([
        (format!("{FIRST}{foreign_path}.bin"), [HEADER, b"layer8"].concat()),
        (
            format!("{FIRST}{foreign_path}.key"),
            first_key.encrypted()?.into_bytes(),
        ),
        (format!("{SECOND}{foreign_path}.bin"), b"theirs".to_vec()),
        (format!("{FIRST}{leftover_path}.bin"), [HEADER, b"layer8"].concat()),
        (
            format!("{FIRST}{leftover_path}.key"),
            first_key.encrypted()?.into_bytes(),
        ),
        (format!("{SECOND}{leftover_path}.bin"), [HEADER, b"layer8"].concat()),
        (
            format!("{SECOND}{leftover_path}.key"),
            second_key.encrypted()?.into_bytes(),
        ),
    ]);

    let foreign = create!(SelfBackup {
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        path: foreign_path,
        size: 6u64,
        key_fingerprint: "0123456789ab",
        started_at: at("2026-12-01T03:00:00Z"),
        encryption_key_id: BackupDestination::find_or_fail(first.id).await?.encryption_key_id,
    })
    .await?;
    let mut foreign_copy = copy_backup(BackupCopy::of_self_backup(&foreign, second.id).await?).await?;
    assert_eq!(foreign_copy.status, CopyStatus::Waiting);
    assert!(!world.at(SECOND).contains(&format!("{foreign_path}.key")));
    let foreign_key = second_key.encrypted()?.into_bytes();
    world
        .files
        .lock()
        .unwrap()
        .insert(format!("{SECOND}{foreign_path}.key"), foreign_key.clone());
    update!(foreign_copy {
        status: CopyStatus::Failed,
        tries: 3,
    })
    .await?;
    let leftover = create!(SelfBackup {
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        path: leftover_path,
        size: 6u64,
        key_fingerprint: "0123456789ab",
        started_at: at("2026-12-02T03:00:00Z"),
        encryption_key_id: BackupDestination::find_or_fail(first.id).await?.encryption_key_id,
    })
    .await?;
    let mut leftover_copy = BackupCopy::of_self_backup(&leftover, second.id).await?;
    update!(leftover_copy {
        status: CopyStatus::Failed,
        tries: 3,
        encryption_key_id: second_key_id,
        failure: "Terhenti sebelum selesai.",
    })
    .await?;

    for day in 3..=6 {
        let path = format!("layer8/layer8-2026-12-0{day}-100000-0123456789ab-k3x9q2.sql.gz");
        world.files.lock().unwrap().extend([
            (format!("{FIRST}{path}.bin"), [HEADER, b"layer8"].concat()),
            (format!("{FIRST}{path}.key"), first_key.encrypted()?.into_bytes()),
            (format!("{SECOND}{path}.bin"), [HEADER, b"layer8"].concat()),
            (format!("{SECOND}{path}.key"), second_key.encrypted()?.into_bytes()),
        ]);
        let backup = create!(SelfBackup {
            backup_destination_id: first.id,
            status: BackupStatus::Succeeded,
            path: path,
            size: 6u64,
            key_fingerprint: "0123456789ab",
            started_at: at(&format!("2026-12-0{day}T03:00:00Z")),
            encryption_key_id: BackupDestination::find_or_fail(first.id).await?.encryption_key_id,
        })
        .await?;
        let mut copy = BackupCopy::of_self_backup(&backup, second.id).await?;
        update!(copy {
            status: CopyStatus::Succeeded,
            encryption_key_id: second_key_id,
        })
        .await?;
    }

    app.travel_to(at("2026-12-22T03:00:00Z"));
    app.command("db:backup").await.assert_successful();

    assert!(SelfBackup::find(foreign.id).await?.is_none());
    assert!(SelfBackup::find(leftover.id).await?.is_none());
    let files = world.files.lock().unwrap();
    assert_eq!(files[&format!("{SECOND}{foreign_path}.bin")], b"theirs");
    assert_eq!(files[&format!("{SECOND}{foreign_path}.key")], foreign_key);
    assert!(!files.contains_key(&format!("{SECOND}{leftover_path}.bin")));
    assert!(!files.contains_key(&format!("{SECOND}{leftover_path}.key")));

    Ok(())
}

#[laravel::test]
async fn retention_retries_an_encrypted_copy_when_its_file_cannot_be_deleted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let first = storage(&app, &admin, "Pertama", "backups/first/").await?;
    let second = storage(&app, &admin, "Kedua", "backups/second/").await?;
    for storage in [&first, &second] {
        app.post(format!("/backup-destinations/{}/encryption", storage.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
    }
    create!(SelfBackupPlan {
        backup_destination_id: first.id,
        copy_destination_id: second.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    app.command("db:backup").await.assert_successful();
    let backup = SelfBackup::query().first_or_fail().await?;
    let copy = BackupCopy::query().first_or_fail().await?;
    assert_eq!(copy.status, CopyStatus::Succeeded);
    let path = backup.path.as_deref().unwrap();
    let bin = format!("{path}.bin");
    let key = format!("{path}.key");
    assert!(world.files.lock().unwrap().remove(&format!("{FIRST}{bin}")).is_some());
    world.refuse(&format!("{SECOND}{bin}"));

    for day in 20..=23 {
        app.travel_to(at(&format!("2026-12-{day}T03:00:00Z")));
        app.command("db:backup").await.assert_successful();
    }

    assert!(SelfBackup::find(backup.id).await?.is_some());
    assert!(BackupCopy::find(copy.id).await?.is_some());
    assert!(world.at(SECOND).contains(&bin));
    assert!(world.at(SECOND).contains(&key));

    world.accept();
    app.travel_to(at("2026-12-24T03:00:00Z"));
    app.command("db:backup").await.assert_successful();

    assert!(SelfBackup::find(backup.id).await?.is_none());
    assert!(BackupCopy::find(copy.id).await?.is_none());
    assert!(!world.at(SECOND).contains(&bin));
    assert!(!world.at(SECOND).contains(&key));

    Ok(())
}

/// A worker that was killed right after the copy arrived leaves it whole there, and the next try keeps it.
#[laravel::test]
async fn a_copy_that_arrived_before_its_worker_died_is_made_again(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, ..) = plan(&app, &admin).await?;
    start_backup_now(&app, &admin, &plan).await;
    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;
    let mut copy = copy_of(&backup).await?;
    assert_eq!(copy.status, CopyStatus::Succeeded);

    update!(copy {
        status: CopyStatus::Running,
        started_at: laravel::now().timestamp()
    })
    .await?;
    fail_copy(copy, &laravel::Error::msg("the worker was killed")).await?;
    assert_eq!(copy_of(&backup).await?.status, CopyStatus::Waiting);
    app.travel(1.hours());
    start_due_copies().await?;

    let copy = copy_of(&backup).await?;
    assert_eq!((copy.status, copy.failure), (CopyStatus::Succeeded, None));

    Ok(())
}

#[laravel::test]
async fn old_backups_go_from_both_storages_but_the_newest_good_ones_stay(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    plan(&app, &admin).await?;
    let first = Backup::query().first_or_fail().await?;
    let first_copy = copy_of(&first).await?;

    for (moment, is_kept) in [
        ("2026-12-20T03:00:00Z", true),
        ("2026-12-21T03:00:00Z", true),
        ("2026-12-22T03:00:00Z", false),
    ] {
        app.travel_to(at(moment));
        start_due_backups().await?;
        assert_eq!(Backup::find(first.id).await?.is_some(), is_kept, "{moment}");
    }

    assert!(BackupCopy::find(first_copy.id).await?.is_none());
    for root in [FIRST, SECOND] {
        let kept = world.at(root);
        assert_eq!(kept.len(), 3, "{root}");
        assert!(kept.iter().all(|name| !name.contains("2026-12-01")), "{root}: {kept:?}");
    }

    // A copy on its way keeps its backup, which is only deleted once the copy is over...
    world.refuse(SECOND);
    app.travel_to(at("2026-12-23T03:00:00Z"));
    start_due_backups().await?;
    let waiting = Backup::query().latest(Backup::id).first_or_fail().await?;
    assert_eq!(copy_of(&waiting).await?.status, CopyStatus::Waiting);
    let mut old = waiting.clone();
    update!(old {
        started_at: at("2026-12-01T03:00:00Z")
    })
    .await?;
    world.accept();
    app.travel_to(at("2026-12-24T03:00:00Z"));
    start_due_backups().await?;
    assert!(Backup::find(waiting.id).await?.is_some());

    Ok(())
}

#[test]
fn retention_follows_its_rule_in_every_order() {
    let states: Vec<(bool, bool, Option<CopyStatus>)> = [false, true]
        .into_iter()
        .flat_map(|is_old| [false, true].map(|has_succeeded| (is_old, has_succeeded)))
        .flat_map(|(is_old, has_succeeded)| {
            [
                None,
                Some(CopyStatus::Waiting),
                Some(CopyStatus::Running),
                Some(CopyStatus::Succeeded),
                Some(CopyStatus::Failed),
            ]
            .map(|copy| (is_old, has_succeeded, copy))
        })
        .collect();
    let mut seed: u64 = 8;
    let mut next = |bound: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % bound
    };

    let mut orders: Vec<Vec<usize>> = (0..states.len())
        .flat_map(|one| (0..states.len()).map(move |other| vec![one, other]))
        .collect();
    orders.extend((0..3000).map(|_| (0..2 + next(7)).map(|_| next(states.len())).collect()));

    for order in orders {
        let newest_first: Vec<Aged> = order
            .iter()
            .enumerate()
            .map(|(id, state)| {
                let (is_old, has_succeeded, copy) = states[*state];
                Aged {
                    id: id as u64,
                    is_old,
                    has_succeeded,
                    copy,
                }
            })
            .collect();

        // A backup goes once it's old, its copy is over, and newer than it are enough that succeeded, and
        // enough whose copies succeeded, unless it's neither...
        let worked_out: Vec<u64> = newest_first
            .iter()
            .enumerate()
            .filter(|(at, aged)| {
                let newer = &newest_first[..*at];
                let good_newer = newer.iter().filter(|other| other.has_succeeded).count();
                let copied_newer = newer
                    .iter()
                    .filter(|other| other.copy == Some(CopyStatus::Succeeded))
                    .count();
                let is_on_its_way = matches!(aged.copy, Some(CopyStatus::Waiting | CopyStatus::Running));

                aged.is_old
                    && !is_on_its_way
                    && (!aged.has_succeeded || good_newer >= KEPT_AT_LEAST)
                    && (aged.copy != Some(CopyStatus::Succeeded) || copied_newer >= KEPT_AT_LEAST)
            })
            .map(|(_, aged)| aged.id)
            .collect();

        assert_eq!(expired(&newest_first), worked_out, "{newest_first:?}");
    }
}

#[laravel::test]
async fn backups_from_before_during_and_after_encryption_all_restore(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-20T03:00:00Z"));
    let (plan, first, _) = plan(&app, &admin).await?;
    app.put(format!("/backup-plans/{}", plan.id))
        .json(schedule(first.id, None))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let before = Backup::query().first_or_fail().await?;

    // One starts while it's plain, and ends once encryption is on...
    app.travel_to(at("2026-12-21T03:00:00Z"));
    let during = Backup::start(&plan).await?;
    app.post(format!("/backup-destinations/{}/encryption", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    back_up(during.clone()).await?;
    let key = BackupDestination::find_or_fail(first.id).await?.encryption_key_id;
    assert!(key.is_some());

    app.travel_to(at("2026-12-22T03:00:00Z"));
    start_due_backups().await?;
    app.post(format!("/backup-destinations/{}/encryption", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    start_due_backups().await?;
    app.delete(format!("/backup-destinations/{}/encryption", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    app.travel_to(at("2026-12-24T03:00:00Z"));
    start_due_backups().await?;

    let backups = Backup::query().order_by(Backup::id).get().await?;
    assert_eq!(backups.len(), 5);
    assert_eq!((backups[0].id, backups[1].id), (before.id, during.id));
    assert_eq!(BackupDestination::find_or_fail(first.id).await?.encryption_key_id, None);
    let keys: Vec<Option<u64>> = backups.iter().map(|backup| backup.encryption_key_id).collect();
    assert_eq!(keys[0], None);
    assert_eq!(keys[1], None);
    assert_eq!(keys[2], key);
    assert!(keys[3].is_some() && keys[3] != key);
    assert_eq!(keys[4], None);

    let kept = world.at(FIRST);
    assert_eq!(
        kept.iter().filter(|name| name.ends_with(".dump.bin")).count(),
        2,
        "{kept:?}"
    );
    let files = world.files.lock().unwrap().clone();
    assert!(
        files
            .iter()
            .filter(|(path, _)| path.ends_with(".bin"))
            .all(|(_, stored)| stored.starts_with(HEADER))
    );

    for backup in &backups {
        app.post(format!("/backups/{}/test", backup.id))
            .from("/backups")
            .acting_as(&admin)
            .await
            .assert_redirect_back_without_errors();
        let tested = Backup::find_or_fail(backup.id).await?;
        assert!(tested.test_failure.is_none(), "{:?}", tested.test_failure);
        let download = app
            .get(format!("/backups/{}/files/0", backup.id))
            .acting_as(&admin)
            .await;
        assert_eq!(download.text(), "dump");
    }

    // A key stays when no backup that Layer8 knows needs it, since a file that it forgot may...
    assert_eq!(BackupKey::query().count().await?, 2);
    Backup::find_or_fail(backups[2].id).await?.delete().await?;
    app.post(format!("/backup-destinations/{}/encryption", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(BackupKey::query().count().await?, 3);

    let changes: Vec<String> = Change::query()
        .filter(Change::action.eq(ChangeAction::Update))
        .order_by(Change::id)
        .get()
        .await?
        .into_iter()
        .map(|change| change.summary)
        .filter(|summary| summary.contains("Backup baru"))
        .collect();
    assert_eq!(
        changes,
        [
            "Backup baru di Pertama dienkripsi.",
            "Backup baru di Pertama dienkripsi dengan kunci baru.",
            "Backup baru di Pertama tidak dienkripsi lagi.",
            "Backup baru di Pertama dienkripsi.",
        ]
    );

    Ok(())
}

/// Layer8 can't know every file that a key opens, so it never deletes one: not when the plan whose backups
/// needed it stops, nor when its storage is removed. An admin sees the keys of a removed storage under its name.
#[laravel::test]
async fn keys_stay_after_their_backups_and_their_storage_are_gone(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = User::factory().editor().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let (plan, first, _) = plan(&app, &admin).await?;
    let encrypt = || {
        app.post(format!("/backup-destinations/{}/encryption", first.id))
            .from("/backups")
            .acting_as(&admin)
    };
    encrypt().await.assert_redirect_back_without_errors();
    start_backup_now(&app, &admin, &plan).await;
    encrypt().await.assert_redirect_back_without_errors();
    let passwords: Vec<String> = BackupKey::query()
        .get()
        .await?
        .iter()
        .map(|key| Ok(key.decrypted()?.password))
        .collect::<laravel::Result<_>>()?;
    assert_eq!(passwords.len(), 2);

    app.delete(format!("/backup-plans/{}", plan.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(Backup::query().count().await?, 0);
    assert_eq!(BackupKey::query().count().await?, 2);
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(&format!("keys.counts.{}", first.id), 2)
        .equals("keys.removed", json!([]));
    app.post(format!("/backup-destinations/{}/key-disclosure", first.id))
        .json(json!({ "current_password": "password" }))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_count_at("0.keys", 2);

    app.delete(format!("/backup-destinations/{}", first.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let names: Vec<Option<String>> = BackupKey::query().pluck(BackupKey::storage_name).await?;
    assert_eq!(names, [Some("Pertama".to_owned()), Some("Pertama".to_owned())]);
    app.get("/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .missing(&format!("keys.counts.{}", first.id))
        .equals("keys.removed", json!(["Pertama"]));

    let removed = "/removed-storage-keys";
    app.post(removed)
        .json(json!({ "current_password": "password" }))
        .acting_as(&editor)
        .await
        .assert_forbidden();
    app.post(removed)
        .json(json!({ "current_password": "salah" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["current_password"]);
    let shown = app
        .post(removed)
        .json(json!({ "current_password": "password" }))
        .acting_as(&admin)
        .await;
    shown
        .assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_json_count(1)
        .assert_json_path("0.storage_name", "Pertama")
        .assert_json_count_at("0.keys", 2)
        .assert_json_path_where("0.keys.0.settings", |settings: String| {
            settings.contains("type = crypt") && settings.contains("password = hidden")
        });
    for password in &passwords {
        assert!(shown.text().contains(password.as_str()));
    }
    let settings: Vec<String> = serde_json::from_str::<Value>(&shown.text())?[0]["keys"]
        .as_array()
        .expect("the keys")
        .iter()
        .map(|key| key["settings"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(
        settings
            .iter()
            .all(|settings| passwords.iter().all(|password| !settings.contains(password.as_str())))
    );
    let change = Change::query()
        .filter(Change::action.eq(ChangeAction::Grant))
        .latest(Change::id)
        .first_or_fail()
        .await?;
    assert_eq!(change.summary, "Kunci enkripsi Pertama ditampilkan.");
    assert_eq!(change.changed_by, admin.name);

    Ok(())
}

/// An id can come back once its row is gone, as SQLite gives out the highest one again.
#[laravel::test]
async fn keys_of_an_earlier_storage_with_the_same_id_stay_apart(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let storage = storage(&app, &admin, "Pertama", "backups/first/").await?;
    app.post(format!("/backup-destinations/{}/encryption", storage.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    create!(BackupKey {
        backup_destination_id: storage.id,
        storage_name: Some("Lama".to_owned()),
        secret: CryptKey::random()?.encrypted()?,
        fingerprint: "lama",
        created_at: laravel::now().timestamp(),
    })
    .await?;

    app.post(format!("/backup-destinations/{}/key-disclosure", storage.id))
        .json(json!({ "current_password": "password" }))
        .acting_as(&admin)
        .await
        .assert_json_count_at("0.keys", 1)
        .assert_json_missing_path("0.keys.1");
    app.delete(format!("/backup-destinations/{}", storage.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    let names: Vec<Option<String>> = BackupKey::query()
        .order_by(BackupKey::id)
        .pluck(BackupKey::storage_name)
        .await?;
    assert_eq!(names, [Some("Pertama".to_owned()), Some("Lama".to_owned())]);

    Ok(())
}

#[laravel::test]
async fn an_encrypted_copy_restores_without_another_step(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let world = World::default();
    let _processes = world.fake();
    app.travel_to(at("2026-12-20T03:00:00Z"));
    let (plan, _, second) = plan(&app, &admin).await?;
    app.post(format!("/backup-destinations/{}/encryption", second.id))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();

    start_backup_now(&app, &admin, &plan).await;
    let backup = Backup::query().latest(Backup::id).first_or_fail().await?;
    let copy = copy_of(&backup).await?;
    assert_eq!(copy.status, CopyStatus::Succeeded);
    assert!(copy.encryption_key_id.is_some());
    assert_eq!(backup.encryption_key_id, None);
    let name = format!("{SHOP}-2026-12-20-100100.dump");
    assert!(
        world.at(SECOND).contains(&format!("{name}.bin")),
        "{:?}",
        world.at(SECOND)
    );

    world.files.lock().unwrap().remove(&format!("{FIRST}{name}"));
    app.post(format!("/backups/{}/test", backup.id))
        .json(json!({ "side": "copy" }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    assert!(Backup::find_or_fail(backup.id).await?.test_failure.is_none());
    let download = app
        .get(format!("/backups/{}/files/0?side=copy", backup.id))
        .acting_as(&admin)
        .await;
    assert_eq!(download.text(), "dump");

    // A try from the copy that fails says that it read the copy...
    world.files.lock().unwrap().remove(&format!("{SECOND}{name}.bin"));
    app.post(format!("/backups/{}/test", backup.id))
        .json(json!({ "side": "copy" }))
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let failure = Backup::find_or_fail(backup.id).await?.test_failure.unwrap_or_default();
    assert!(failure.starts_with("Dari salinan kedua: "), "{failure}");

    Ok(())
}

#[laravel::test(app = with_stored_sessions)]
async fn only_admins_switch_encryption_and_see_keys_after_their_password(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = User::factory().editor().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let world = World::default();
    let _processes = world.fake();
    let storage = storage(&app, &admin, "Pertama", "backups/first/").await?;
    let encryption = format!("/backup-destinations/{}/encryption", storage.id);
    let disclosure = format!("/backup-destinations/{}/key-disclosure", storage.id);

    for user in [&editor, &viewer] {
        app.post(&encryption).acting_as(user).await.assert_forbidden();
        app.delete(&encryption).acting_as(user).await.assert_forbidden();
        app.post(&disclosure)
            .json(json!({ "current_password": "password" }))
            .acting_as(user)
            .await
            .assert_forbidden();
    }
    assert_eq!(BackupKey::query().count().await?, 0);

    app.post(&encryption)
        .from("/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_back_without_errors();
    let key = BackupKey::query().first_or_fail().await?;
    let password = key.decrypted()?.password;
    assert!(!key.secret.contains(&password));
    let page = app.get("/backups").acting_as(&admin).await;
    assert!(!page.text().contains(&password));
    page.assert_inertia().equals("destinations.0.encryption_key_id", key.id);

    app.post(&disclosure)
        .json(json!({ "current_password": "salah" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["current_password"]);
    assert!(
        !Change::query()
            .filter(Change::action.eq(ChangeAction::Grant))
            .exists()
            .await?
    );

    // The keys are in the answer alone, not in the session that rests in the database until the next request...
    let disclosed = app
        .post(&disclosure)
        .json(json!({ "current_password": "password" }))
        .from("/backups")
        .acting_as(&admin)
        .await;
    disclosed
        .assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_json_path("0.storage_name", "Pertama")
        .assert_json_path("0.keys.0.password", password.as_str())
        .assert_json_path("0.keys.0.is_current", true)
        .assert_json_missing_path("0.keys.1");
    let stored = stored_sessions().await?;
    assert!(!stored.is_empty());
    assert!(stored.iter().all(|session| !session.contains(&password)));
    let page = app
        .get("/backups")
        .acting_as(&admin)
        .with_cookies_from(&disclosed)
        .await;
    assert!(!page.text().contains(&password));

    let shown = Change::query()
        .filter(Change::action.eq(ChangeAction::Grant))
        .first_or_fail()
        .await?;
    assert_eq!(shown.summary, "Kunci enkripsi Pertama ditampilkan.");
    assert_eq!(shown.changed_by, admin.name);
    assert!(!shown.summary.contains(&password));
    let switched = Change::query()
        .filter(Change::action.eq(ChangeAction::Update))
        .latest(Change::id)
        .first_or_fail()
        .await?;
    assert_eq!(switched.summary, "Backup baru di Pertama dienkripsi.");
    assert_eq!(switched.changed_by, admin.name);

    Ok(())
}
