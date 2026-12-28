use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use app::actions::{end_stale_restores, fail_backup, fail_restore, restore_files};
use app::graph::{Graph, ProblemCode};
use app::models::{
    Backup, BackupDestination, BackupFile, BackupPlan, BackupSource, BackupStatus, ComputeCategory, ComputeNode,
    DataStore, FileRestore, Heartbeat, Process, Role, ServerConnection, User,
};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const FOUND: &str = "store\tpostgres\t17.2
database\t1000\tshop
";

/// The files at a place for backups, by their path.
type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// How the scripts on the server end, and what they say, as the test wants them to.
#[derive(Clone)]
struct Answer {
    status: i32,
    said: String,
    /// What reading an archive back, or unpacking it, prints.
    printed: String,
}

type Answers = Arc<Mutex<Answer>>;

/// Every command that a pipeline ran besides `rclone`, which is where the scripts are.
type Commands = Arc<Mutex<Vec<Vec<String>>>>;

const ARCHIVED: &str = "layer8-entries 42
tar: srv/app/log/today.log: file changed as we read it
";

fn arguments(process: &Invocation) -> Vec<String> {
    process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

/// Answers like `rclone` does for a place that keeps these files.
fn rclone(files: &Files, process: &Invocation) -> FakeResult {
    let arguments = arguments(process);
    let mut files = files.lock().unwrap();
    let missing = || process::result().exit_code(1).error_output("ERROR : object not found");

    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["config", "dump"] => {
            let path = process.env("RCLONE_CONFIG").expect("there are settings");
            let config = std::fs::read_to_string(path).expect("the settings can be read");
            process::result().output(json!(app::support::rclone::sections(&config)).to_string())
        }
        ["obscure", "-"] => process::result().output("hidden\n"),
        ["rcat", target] => {
            files.insert(target.to_owned(), process.input().unwrap_or_default().to_vec());
            process::result()
        }
        ["cat", target] | ["cat", "--offset", "0", "--count", _, target] => files
            .get(target)
            .map_or_else(missing, |contents| process::result().output(contents.clone())),
        ["moveto", from, to] => {
            let contents = files.remove(from).expect("there's something to move");
            files.insert(to.to_owned(), contents);
            process::result()
        }
        ["lsjson", "--stat", "--files-only", target] => files.get(target).map_or_else(
            || process::result().output("null\n"),
            |contents| process::result().output(json!({ "Size": contents.len() }).to_string()),
        ),
        ["delete", _, "--include", "*.partial{,.bin}", "--min-age", "1d"] => process::result(),
        ["about", "--json", _] => process::result()
            .exit_code(1)
            .error_output("ERROR : doesn't support about"),
        ["deletefile", target] => files.remove(target).map_or_else(missing, |_| process::result()),
        _ => panic!("unexpected: {}", process.command()),
    }
}

/// Runs the pipelines between a server and a place for backups: what a server prints is kept, even when its
/// script fails, as `rclone rcat` keeps what it was given.
fn pipeline(files: &Files, answers: &Answers, commands: &Commands, process: &Invocation) -> FakeResult {
    let arguments = arguments(process);
    let [_, script, _, _, target, notes, command @ ..] = &arguments[..] else {
        panic!("unexpected: {}", process.command());
    };
    commands.lock().unwrap().push(command.to_vec());
    let answer = answers.lock().unwrap().clone();
    let note =
        |name: &str, text: &str| std::fs::write(format!("{notes}/{name}"), text).expect("the notes can be written");

    if script.contains(" rcat ") {
        files.lock().unwrap().insert(target.clone(), b"archive".to_vec());
        let is_dump = command.last().is_some_and(|remote| remote.contains("pg_dump"));
        note("status", &format!("{}\n", if is_dump { 0 } else { answer.status }));
        note("errors", if is_dump { "" } else { &answer.said });
        return process::result();
    }

    note("status", "0\n");
    if !files.lock().unwrap().contains_key(target) {
        note("status", "1\n");
        note("errors", "ERROR : object not found");
        return process::result();
    }
    match command[0].as_str() {
        "ssh" if command.last().is_some_and(|remote| remote.contains("pg_restore")) => process::result().output("2\n"),
        _ if answer.status == 0 => process::result().output(answer.printed),
        _ => {
            // The server stopped reading first, so rclone couldn't write the rest, as Windows words it...
            note("status", "1\n");
            note(
                "errors",
                "ERROR : archive.tar.gz: Failed to send to output: write /dev/stdout: The pipe is being closed.\n",
            );
            process::result().exit_code(answer.status).error_output(answer.said)
        }
    }
}

struct Fakes {
    files: Files,
    answers: Answers,
    commands: Commands,
    _processes: ProcessFake,
}

impl Fakes {
    fn new() -> Self {
        let files = Files::default();
        let answers = Arc::new(Mutex::new(Answer {
            status: 0,
            said: ARCHIVED.to_owned(),
            printed: "42\n".to_owned(),
        }));
        let commands = Commands::default();
        let (piped, kept, answered, ran) = (files.clone(), files.clone(), answers.clone(), commands.clone());
        let processes = process::fake()
            .with("ssh *", FOUND)
            .with("sh *", move |process: &Invocation| {
                pipeline(&piped, &answered, &ran, process)
            })
            .with("rclone *", move |process: &Invocation| rclone(&kept, process))
            .prevent_stray_processes();

        Self {
            files,
            answers,
            commands,
            _processes: processes,
        }
    }

    fn answer(&self, status: i32, said: &str, printed: &str) {
        *self.answers.lock().unwrap() = Answer {
            status,
            said: said.to_owned(),
            printed: printed.to_owned(),
        };
    }

    fn kept(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }

    /// The script that ran on the server last, as its shell gets it.
    fn last_remote(&self) -> String {
        let commands = self.commands.lock().unwrap();
        let remote = commands
            .iter()
            .rfind(|command| command[0] == "ssh")
            .expect("a script ran on the server");

        remote.last().cloned().unwrap_or_default()
    }
}

fn schedule(destination: u64) -> Value {
    json!({ "backup_destination_id": destination, "frequency": "daily", "hour": 2, "timezone": "Asia/Jakarta",
        "keep_days": 7, "tests_restores": true })
}

async fn connected_server(name: &str) -> laravel::Result<ComputeNode> {
    let server = create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.10",
        port: 22,
        username: "deploy",
        host_key: "",
    })
    .await?;

    Ok(server)
}

async fn destination(app: &Application, user: &User) -> laravel::Result<BackupDestination> {
    app.post("/backup-destinations")
        .json(
            json!({ "name": "R2", "kind": "s3", "endpoint": "https://account.r2.cloudflarestorage.com",
            "folder": "backups/layer8/", "access_key_id": "key-id", "secret_access_key": "very-secret" }),
        )
        .acting_as(user)
        .await
        .assert_valid(&[]);

    BackupDestination::query().first_or_fail().await
}

fn paths(server: &ComputeNode, destination: &BackupDestination, paths: &[&str], leave_out: &[&str]) -> Value {
    json!({ "compute_node_id": server.id, "paths": paths, "leave_out": leave_out, "volume": null,
        "schedule": schedule(destination.id) })
}

fn volume(server: &ComputeNode, destination: &BackupDestination, name: &str) -> Value {
    json!({ "compute_node_id": server.id, "paths": [], "leave_out": [], "volume": name,
        "schedule": schedule(destination.id) })
}

async fn problems(store: u64) -> laravel::Result<Vec<ProblemCode>> {
    let graph = Graph::load().await?;
    let name = &graph.find::<DataStore>(store).expect("the data store exists").name;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.label == *name)
        .map(|problem| problem.code)
        .collect())
}

fn at(moment: &str) -> Timestamp {
    moment.parse().expect("the moment is valid")
}

/// Where the first backup of the folders is kept, in a folder of their own plan.
fn archive(plan: &BackupPlan) -> String {
    format!(
        "vps-1/srv-app-1-vps-1-{}/srv-app-1-vps-1-2026-12-23-100000.tar.gz",
        plan.data_store_id
    )
}

/// Backs up two folders of a server for the first time.
async fn folders(app: &Application, user: &User) -> laravel::Result<(BackupPlan, Backup)> {
    let server = connected_server("vps-1").await?;
    let destination = destination(app, user).await?;

    app.post("/file-plans")
        .json(paths(
            &server,
            &destination,
            &["/srv/app/", "/etc/nginx"],
            &["*.log", "/srv/app/cache"],
        ))
        .acting_as(user)
        .await
        .assert_valid(&[]);

    let plan = BackupPlan::query().first_or_fail().await?;
    let backup = Backup::query().latest(Backup::started_at).first_or_fail().await?;

    Ok((plan, backup))
}

#[laravel::test]
async fn folders_are_backed_up_as_one_archive_that_is_read_back_here(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, backup) = folders(&app, &user).await?;

    assert_eq!(
        plan.source,
        BackupSource::Paths {
            paths: vec!["/srv/app".to_owned(), "/etc/nginx".to_owned()],
            leave_out: vec!["*.log".to_owned(), "/srv/app/cache".to_owned()],
        }
    );
    let store = DataStore::find_or_fail(plan.data_store_id).await?;
    assert_eq!(
        (store.name.as_str(), store.kind.as_str()),
        ("/srv/app +1 (vps-1)", "files")
    );
    assert_eq!(store.backup_target.as_deref(), Some("R2"));

    assert_eq!(backup.status, BackupStatus::Succeeded);
    let [
        BackupFile::Archive {
            path,
            size,
            entries,
            remark,
        },
    ] = &backup.files.0[..]
    else {
        panic!("one archive was kept: {:?}", backup.files);
    };
    assert_eq!((path, *size, *entries), (&archive(&plan), 7, 42));
    assert!(
        remark
            .as_deref()
            .is_some_and(|remark| remark.contains("/srv/app/log/today.log")),
        "{remark:?}"
    );
    assert_eq!(fakes.kept(), [format!("layer8:backups/layer8/{}", archive(&plan))]);

    // The server runs tar with every path and pattern as a value, as root where it may...
    let remote = fakes.last_remote();
    for part in [
        "srv/app",
        "etc/nginx",
        "--exclude=*.log",
        "--exclude=srv/app/cache",
        "sudo -n",
        "tar -c -z -v",
    ] {
        assert!(remote.contains(part), "{part} in {remote}");
    }

    // ...and the archive is read back whole on this computer, not on the server.
    let commands = fakes.commands.lock().unwrap().clone();
    assert!(
        commands
            .last()
            .is_some_and(|command| command[..2] == ["sh", "-c"] && command[2].contains("tar -t -z"))
    );
    assert!(backup.tested_at.is_some() && backup.test_failure.is_none() && !backup.is_testing);
    assert_eq!(
        DataStore::find_or_fail(store.id).await?.last_restore_test,
        Some("2026-12-23".parse()?)
    );
    let backup_problems = [
        ProblemCode::BackupFailed,
        ProblemCode::BackupOverdue,
        ProblemCode::RestoreUntested,
        ProblemCode::RestoreFailed,
    ];
    assert!(
        problems(store.id)
            .await?
            .iter()
            .all(|code| !backup_problems.contains(code))
    );

    let download = app
        .get(format!("/backups/{}/files/0", backup.id))
        .acting_as(&user)
        .await;
    download
        .assert_ok()
        .assert_download("srv-app-1-vps-1-2026-12-23-100000.tar.gz");

    Ok(())
}

#[laravel::test]
async fn a_volume_and_databases_of_one_server_are_backed_up_side_by_side(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let server = connected_server("vps-1").await?;
    let destination = destination(&app, &user).await?;

    app.post("/backup-plans")
        .json(json!({
            "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
            "schedule": schedule(destination.id),
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app.post("/file-plans")
        .json(volume(&server, &destination, "app_data"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let plans = BackupPlan::query().order_by(BackupPlan::id).get().await?;
    let stores: Vec<(String, String)> = DataStore::query()
        .order_by(DataStore::id)
        .get()
        .await?
        .into_iter()
        .map(|store| (store.name, store.kind))
        .collect();
    assert_eq!(
        stores,
        [
            ("PostgreSQL (vps-1)".to_owned(), "postgresql".to_owned()),
            ("app_data (vps-1)".to_owned(), "docker_volume".to_owned()),
        ]
    );
    assert_eq!(
        plans[1].source,
        BackupSource::Volume {
            name: "app_data".to_owned()
        }
    );
    assert!(fakes.last_remote().contains("docker volume inspect --format"));
    assert!(fakes.last_remote().contains("app_data"));

    for plan in &plans {
        let backup = plan.latest_backup().await?.expect("it was backed up");
        assert_eq!(backup.status, BackupStatus::Succeeded, "{:?}", backup.failure);
        assert!(backup.test_failure.is_none(), "{:?}", backup.test_failure);
    }
    let dump = plans[0].latest_backup().await?.expect("it was backed up");
    assert!(matches!(&dump.files.0[..], [BackupFile::Dump { database, .. }] if database == "shop"));

    // Adding the same volume again changes nothing...
    app.post("/file-plans")
        .json(volume(&server, &destination, "app_data"))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("volume", "sudah di-backup di vps-1")]);
    assert_eq!(BackupPlan::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn what_goes_wrong_on_the_server_is_told_with_what_to_do(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    fakes.answer(
        2,
        "tar: srv/app: Cannot stat: No such file or directory\ntar: Exiting with failure status due to previous errors\nlayer8-entries 3\n",
        "",
    );
    let (plan, backup) = folders(&app, &user).await?;

    assert_eq!(backup.status, BackupStatus::Failed);
    assert_eq!(
        backup.failure.as_deref(),
        Some(
            "/srv/app tidak ada di vps-1. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan path yang benar."
        )
    );
    assert!(backup.files.0.is_empty());
    // What the server printed before it failed isn't kept, under any name...
    assert!(fakes.kept().is_empty(), "{:?}", fakes.kept());
    assert!(problems(plan.data_store_id).await?.contains(&ProblemCode::BackupFailed));

    let failures = [
        (
            2,
            "tar: srv/app/secret: Cannot open: Permission denied\n",
            "Layer8 tidak diizinkan membaca /srv/app/secret di vps-1. Hubungkan servernya sebagai root, atau dengan user yang boleh sudo tanpa password.",
        ),
        (
            0,
            "layer8-entries 0\n",
            "Tidak ada yang bisa di-backup di vps-1: path-nya kosong, atau semua isinya dikecualikan. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan path atau pengecualian lain.",
        ),
        (
            255,
            "Connection to 192.0.2.10 closed by remote host.\n",
            "vps-1 tidak bisa dihubungi, atau koneksinya terputus. Pastikan servernya menyala, lalu coba lagi.",
        ),
        (
            2,
            "gzip: stdout: No space left on device\n",
            "Ruang di vps-1 sudah habis. Kosongkan sebagian, atau pilih folder atau server lain.",
        ),
    ];
    for (status, said, told) in failures {
        fakes.answer(status, said, "");
        app.post("/backups")
            .json(json!({ "backup_plan_id": plan.id }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        let backup = plan.latest_backup().await?.expect("it was backed up");
        assert_eq!(backup.failure.as_deref(), Some(told));
        assert!(fakes.kept().is_empty(), "{:?}", fakes.kept());
    }

    // A worker that is stopped halfway leaves a backup that says so, with nothing that looks kept...
    let mut running = Backup::start(&plan).await?;
    update!(running {
        started_at: at("2026-12-23T03:30:00Z")
    })
    .await?;
    fail_backup(running.clone(), &laravel::Error::msg("the worker was stopped")).await?;
    let stopped = Backup::find_or_fail(running.id).await?;
    assert_eq!(stopped.status, BackupStatus::Failed);
    assert_eq!(stopped.failure.as_deref(), Some("Terhenti sebelum selesai."));
    assert!(stopped.files.0.is_empty());

    Ok(())
}

#[laravel::test]
async fn an_archive_that_reads_back_differently_fails_its_try_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    fakes.answer(0, ARCHIVED, "41\n");
    let (plan, backup) = folders(&app, &user).await?;

    assert_eq!(backup.status, BackupStatus::Succeeded);
    assert_eq!(
        backup.test_failure.as_deref(),
        Some("Arsipnya berisi 41 entri, padahal saat backup tercatat 42.")
    );
    assert_eq!(
        DataStore::find_or_fail(plan.data_store_id).await?.last_restore_test,
        None
    );
    assert!(
        problems(plan.data_store_id)
            .await?
            .contains(&ProblemCode::RestoreFailed)
    );

    fakes.answer(2, "tar: Unexpected EOF in archive\n", "");
    app.post(format!("/backups/{}/test", backup.id))
        .json(json!({}))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(
        Backup::find_or_fail(backup.id).await?.test_failure.as_deref(),
        Some("Arsipnya terpotong, jadi rusak atau tidak tersimpan utuh.")
    );

    Ok(())
}

#[laravel::test]
async fn only_what_tar_can_read_back_as_given_is_backed_up(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _fakes = Fakes::new();
    let server = connected_server("vps-1").await?;
    let unconnected = create!(ComputeNode {
        name: "vps-2",
        category: ComputeCategory::Host
    })
    .await?;
    let destination = destination(&app, &user).await?;
    let refused = [
        (
            paths(&server, &destination, &["srv/app"], &[]),
            "paths.0",
            "Isi path lengkap",
        ),
        (
            paths(&server, &destination, &["/srv/../etc"], &[]),
            "paths.0",
            "Isi path lengkap",
        ),
        (
            paths(&server, &destination, &["/srv/./app"], &[]),
            "paths.0",
            "Isi path lengkap",
        ),
        (
            paths(&server, &destination, &["/srv", "/srv/app"], &[]),
            "paths",
            "/srv/app sudah termasuk",
        ),
        (
            paths(&server, &destination, &["/srv/app", "/srv/app/"], &[]),
            "paths",
            "sudah termasuk",
        ),
        (
            paths(&server, &destination, &["/srv/app", "/srv//app"], &[]),
            "paths",
            "sudah termasuk",
        ),
        (
            paths(&server, &destination, &["/"], &[]),
            "paths.0",
            "Isi path di bawah /",
        ),
        (
            paths(&server, &destination, &["/proc"], &[]),
            "paths.0",
            "Isi path di bawah /",
        ),
        (
            paths(&server, &destination, &["/sys/kernel"], &[]),
            "paths.0",
            "Isi path di bawah /",
        ),
        (
            paths(&server, &destination, &["//dev/"], &[]),
            "paths.0",
            "Isi path di bawah /",
        ),
        (
            paths(&server, &destination, &[], &[]),
            "paths",
            "Isi minimal satu folder",
        ),
        (
            paths(&server, &destination, &["/srv/a\0b"], &[]),
            "paths.0",
            "Isi path lengkap",
        ),
        (
            paths(&server, &destination, &["/srv/app"], &["*.lo\0g"]),
            "leave_out.0",
            "Isi pola",
        ),
        (volume(&server, &destination, "-rf"), "volume", "Isi nama volume Docker"),
        (
            volume(&server, &destination, "app data"),
            "volume",
            "Isi nama volume Docker",
        ),
        (
            volume(&server, &destination, "it's"),
            "volume",
            "Isi nama volume Docker",
        ),
        (
            volume(&server, &destination, "$HOME"),
            "volume",
            "Isi nama volume Docker",
        ),
        (
            volume(&server, &destination, "app\ndata"),
            "volume",
            "Isi nama volume Docker",
        ),
        (
            paths(&unconnected, &destination, &["/srv/app"], &[]),
            "compute_node_id",
            "belum terhubung lewat SSH",
        ),
    ];
    for (input, field, told) in refused {
        app.post("/file-plans")
            .json(input.clone())
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[(field, told)]);
    }
    let mut both = paths(&server, &destination, &["/srv/app"], &[]);
    both["volume"] = json!("app_data");
    app.post("/file-plans")
        .json(both)
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("volume", "jangan keduanya")]);
    assert_eq!(BackupPlan::query().count().await?, 0);

    // A name may hold anything but a NUL, and still is a value...
    app.post("/file-plans")
        .json(paths(
            &server,
            &destination,
            &["/srv/it's $HOME\n-rf"],
            &["-x*", "'; rm -rf /"],
        ))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    Ok(())
}

#[laravel::test]
async fn a_backup_of_files_is_restored_into_a_new_folder_only(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut editor = User::factory().create().await?;
    update!(editor { role: Role::Editor }).await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (_, backup) = folders(&app, &user).await?;
    let other = connected_server("vps-2").await?;
    let restore = |server: u64, folder: &str| json!({ "compute_node_id": server, "folder": folder });

    app.post(format!("/backups/{}/restores", backup.id))
        .json(restore(other.id, "/srv/restored app/"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let restored = FileRestore::query().first_or_fail().await?;
    assert_eq!(restored.status, BackupStatus::Succeeded, "{:?}", restored.failure);
    assert_eq!(
        (
            restored.folder.as_str(),
            restored.entries,
            restored.user_id,
            restored.from_copy
        ),
        ("/srv/restored app", Some(42), Some(user.id), false)
    );
    let remote = fakes.last_remote();
    assert!(
        remote.contains("restored app") && remote.contains("tar -x -z -v -k"),
        "{remote}"
    );

    let outcomes = [
        (0, "", "40\n", "40 entri dibuka, padahal saat backup tercatat 42."),
        (
            3,
            "layer8: the folder exists\n",
            "",
            "Folder itu sudah ada di vps-2. Pilih folder yang belum ada.",
        ),
        (
            2,
            "tar: srv/app/big: Cannot write: No space left on device\n",
            "",
            "Ruang di vps-2 sudah habis. Kosongkan sebagian, atau pilih folder atau server lain.",
        ),
    ];
    for (status, said, printed, told) in outcomes {
        fakes.answer(status, said, printed);
        app.post(format!("/backups/{}/restores", backup.id))
            .json(restore(other.id, "/srv/again"))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        let restored = FileRestore::query().latest(FileRestore::id).first_or_fail().await?;
        assert_eq!(restored.status, BackupStatus::Failed);
        assert_eq!(restored.failure.as_deref(), Some(told));
    }

    app.post(format!("/backups/{}/restores", backup.id))
        .json(restore(other.id, "srv/relative"))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("folder", "Isi path lengkap")]);
    app.post(format!("/backups/{}/restores", backup.id))
        .json(json!({ "compute_node_id": other.id, "folder": "/srv/copy", "side": "copy" }))
        .acting_as(&user)
        .await
        .assert_not_found();
    app.post(format!("/backups/{}/restores", backup.id))
        .json(restore(other.id, "/srv/editor"))
        .acting_as(&editor)
        .await
        .assert_forbidden();
    assert_eq!(FileRestore::query().count().await?, 4);

    // Who restored where is for admins, because a restore can name a server that someone else doesn't see...
    let shown = app.get("/backups").acting_as(&user).await.text();
    assert!(shown.contains("restored app"));
    let shown = app.get("/backups").acting_as(&editor).await.text();
    assert!(!shown.contains("restored app"));

    Ok(())
}

#[laravel::test]
async fn a_stopped_plan_and_a_deleted_server_leave_the_archives_where_they_are(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, _) = folders(&app, &user).await?;

    app.delete(format!("/backup-plans/{}", plan.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(fakes.kept(), [format!("layer8:backups/layer8/{}", archive(&plan))]);
    assert_eq!(DataStore::find_or_fail(plan.data_store_id).await?.backup_schedule, None);

    let server = ComputeNode::query()
        .filter(ComputeNode::name.eq("vps-1"))
        .first_or_fail()
        .await?;
    let destination = BackupDestination::query().first_or_fail().await?;
    app.post("/file-plans")
        .json(volume(&server, &destination, "app_data"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app.delete(format!("/compute-nodes/{}", server.id))
        .json(json!({ "force": true }))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(BackupPlan::query().count().await?, 0);
    assert_eq!(fakes.kept().len(), 2);
    app.get("/backups").acting_as(&user).await.assert_ok();

    Ok(())
}

/// Plans whose names look alike as names of folders keep their archives apart, and no backup replaces a file that
/// is already there.
#[laravel::test]
async fn archives_of_plans_that_look_alike_stay_apart(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let server = connected_server("vps-1").await?;
    let destination = destination(&app, &user).await?;

    for input in [
        paths(&server, &destination, &["/srv/app"], &[]),
        paths(&server, &destination, &["/srv//app/"], &["*.log"]),
        volume(&server, &destination, "srv-app"),
    ] {
        app.post("/file-plans")
            .json(input)
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    }

    let names: Vec<String> = DataStore::query()
        .order_by(DataStore::id)
        .pluck(DataStore::name)
        .await?;
    assert_eq!(names, ["/srv/app (vps-1)", "/srv/app (vps-1) #2", "srv-app (vps-1)"]);
    let plans = BackupPlan::query().order_by(BackupPlan::id).get().await?;
    assert!(matches!(&plans[1].source, BackupSource::Paths { paths, .. } if paths == &["/srv/app"]));
    let mut kept = Vec::new();
    for plan in &plans {
        let backup = plan.latest_backup().await?.expect("it was backed up");
        assert_eq!(backup.status, BackupStatus::Succeeded, "{:?}", backup.failure);
        kept.push(format!("layer8:backups/layer8/{}", backup.files.0[0].path()));
    }
    kept.sort();
    assert_eq!(fakes.kept(), kept);

    app.travel_to(at("2026-12-24T03:00:00Z"));
    let theirs = format!(
        "layer8:backups/layer8/vps-1/srv-app-vps-1-{0}/srv-app-vps-1-2026-12-24-100000.tar.gz",
        plans[0].data_store_id
    );
    fakes.files.lock().unwrap().insert(theirs.clone(), b"theirs".to_vec());
    app.post("/backups")
        .json(json!({ "backup_plan_id": plans[0].id }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let backup = plans[0].latest_backup().await?.expect("it was backed up");
    assert_eq!(backup.status, BackupStatus::Failed);
    assert_eq!(
        backup.failure.as_deref(),
        Some("Sudah ada file dengan nama yang sama, jadi tidak ada yang ditimpa. Coba lagi sebentar lagi.")
    );
    assert_eq!(fakes.files.lock().unwrap()[&theirs], b"theirs");
    assert!(fakes.kept().iter().all(|path| !path.ends_with(".partial")));

    Ok(())
}

/// A backup that is being restored or tried out stays past its time, and goes once nothing reads it.
#[laravel::test]
async fn retention_waits_for_a_backup_that_is_being_read(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, restoring) = folders(&app, &user).await?;
    let server = ComputeNode::query().first_or_fail().await?;
    let mut restore = create!(FileRestore {
        backup_id: restoring.id,
        compute_node_id: server.id,
        folder: "/srv/restored",
        status: BackupStatus::Running,
        user_id: user.id,
        started_at: laravel::now().timestamp(),
    })
    .await?;
    let back_up = async |moment: &str| {
        app.travel_to(at(moment));
        app.post("/backups")
            .json(json!({ "backup_plan_id": plan.id }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        plan.latest_backup().await
    };
    let mut testing = back_up("2026-12-24T03:00:00Z").await?.expect("it was backed up");
    update!(testing { is_testing: true }).await?;
    back_up("2026-12-25T03:00:00Z").await?;
    back_up("2026-12-26T03:00:00Z").await?;

    back_up("2027-01-02T03:00:00Z").await?;
    assert!(Backup::find(restoring.id).await?.is_some());
    assert!(Backup::find(testing.id).await?.is_some());

    update!(restore {
        status: BackupStatus::Succeeded
    })
    .await?;
    update!(testing { is_testing: false }).await?;
    back_up("2027-01-03T03:00:00Z").await?;
    assert!(Backup::find(restoring.id).await?.is_none());
    assert!(Backup::find(testing.id).await?.is_none());

    Ok(())
}

/// A tar that doesn't count what it read, as BusyBox's doesn't, makes no backup, so it never takes the place of a
/// real one among those that retention keeps.
#[laravel::test]
async fn a_run_that_doesnt_count_what_it_read_never_pushes_a_backup_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, first) = folders(&app, &user).await?;
    let back_up = async |moment: &str| {
        app.travel_to(at(moment));
        app.post("/backups")
            .json(json!({ "backup_plan_id": plan.id }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        plan.latest_backup().await
    };
    let second = back_up("2026-12-24T03:00:00Z").await?.expect("it was backed up");
    let kept = fakes.kept();
    assert_eq!(kept.len(), 2);

    for (moment, said) in [
        ("2027-01-05T03:00:00Z", ""),
        ("2027-01-06T03:00:00Z", "layer8-entries\n"),
        ("2027-01-07T03:00:00Z", "tar: blocking factor ignored\n"),
    ] {
        fakes.answer(0, said, "");
        let run = back_up(moment).await?.expect("it ran");
        assert_eq!(run.status, BackupStatus::Failed, "{said:?}");
        assert_eq!(
            run.failure.as_deref(),
            Some(
                "Layer8 tidak tahu apa saja yang dimasukkan tar di vps-1 ke arsip, jadi arsipnya tidak disimpan. Layer8 butuh GNU tar di sana (di Alpine: apk add tar)."
            )
        );
    }

    assert!(Backup::find(first.id).await?.is_some());
    assert!(Backup::find(second.id).await?.is_some());
    assert_eq!(fakes.kept(), kept);

    Ok(())
}

/// A folder that was emptied, such as when its disk isn't mounted, makes no backup, so no number of runs of it
/// push a real one out of those that retention keeps.
#[laravel::test]
async fn an_emptied_folder_never_pushes_a_backup_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (plan, first) = folders(&app, &user).await?;
    let back_up = async |moment: &str| {
        app.travel_to(at(moment));
        app.post("/backups")
            .json(json!({ "backup_plan_id": plan.id }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        plan.latest_backup().await
    };
    let mut real = vec![first.id];
    for moment in ["2026-12-24T03:00:00Z", "2026-12-25T03:00:00Z"] {
        real.push(back_up(moment).await?.expect("it was backed up").id);
    }
    let kept = fakes.kept();
    assert_eq!(kept.len(), 3);

    fakes.answer(3, "layer8-entries 3\nlayer8: only empty folders\n", "");
    for day in 5..=20 {
        let run = back_up(&format!("2027-01-{day:02}T03:00:00Z")).await?.expect("it ran");
        assert_eq!(run.status, BackupStatus::Failed);
        assert_eq!(
            run.failure.as_deref(),
            Some(
                "Yang di-backup jadwal ini di vps-1 tidak berisi file, hanya folder kosong, jadi tidak ada yang disimpan. Biasanya disk, share, atau volume belum di-mount di sana, atau semua isinya dikecualikan."
            )
        );
    }

    for id in real {
        assert!(Backup::find(id).await?.is_some());
    }
    assert_eq!(fakes.kept(), kept);

    Ok(())
}

/// A restore that no worker runs anymore ends, and its job does nothing when it comes back.
#[laravel::test]
async fn a_restore_ends_once_no_worker_runs(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (_, backup) = folders(&app, &user).await?;
    let server = ComputeNode::query().first_or_fail().await?;
    let restore = create!(FileRestore {
        backup_id: backup.id,
        compute_node_id: server.id,
        folder: "/srv/restored",
        status: BackupStatus::Running,
        user_id: user.id,
        started_at: laravel::now().timestamp(),
    })
    .await?;
    Heartbeat::record(Process::Worker).await?;
    Heartbeat::record(Process::Scheduler).await?;

    for minute in 1..=5 {
        app.travel(1.minutes());
        Heartbeat::record(Process::Scheduler).await?;
        end_stale_restores().await?;
        let status = FileRestore::find_or_fail(restore.id).await?.status;
        assert_eq!(status == BackupStatus::Running, minute < 5, "at minute {minute}");
    }

    let ended = FileRestore::find_or_fail(restore.id).await?;
    assert_eq!(ended.failure.as_deref(), Some("Terhenti sebelum selesai."));
    restore_files(ended).await?;
    assert_eq!(
        FileRestore::find_or_fail(restore.id).await?.status,
        BackupStatus::Failed
    );
    assert!(!fakes.last_remote().contains("tar -x"));

    Ok(())
}

/// A restore whose job failed, or that ran longer than its job may while a worker runs, ends as interrupted, and
/// one that already ended keeps how it ended.
#[laravel::test]
async fn a_restore_whose_job_failed_or_ran_too_long_ends(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _fakes = Fakes::new();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let (_, backup) = folders(&app, &user).await?;
    let server = ComputeNode::query().first_or_fail().await?;
    let restore = async |status: BackupStatus| {
        create!(FileRestore {
            backup_id: backup.id,
            compute_node_id: server.id,
            folder: "/srv/restored",
            status: status,
            user_id: user.id,
            started_at: laravel::now().timestamp(),
        })
        .await
    };
    let failed = restore(BackupStatus::Running).await?;
    let finished = restore(BackupStatus::Succeeded).await?;
    let long = restore(BackupStatus::Running).await?;
    let error = laravel::Error::msg("the worker was stopped");

    fail_restore(failed.clone(), &error).await?;
    fail_restore(finished.clone(), &error).await?;
    let failed = FileRestore::find_or_fail(failed.id).await?;
    assert_eq!(
        (failed.status, failed.failure.as_deref()),
        (BackupStatus::Failed, Some("Terhenti sebelum selesai."))
    );
    assert!(failed.finished_at.is_some());
    assert_eq!(
        FileRestore::find_or_fail(finished.id).await?.status,
        BackupStatus::Succeeded
    );

    for hours in [11, 12] {
        app.travel_to(at("2026-12-23T03:00:00Z") + (hours * 60 + 1).minutes());
        Heartbeat::record(Process::Worker).await?;
        Heartbeat::record(Process::Scheduler).await?;
        end_stale_restores().await?;
        let status = FileRestore::find_or_fail(long.id).await?.status;
        assert_eq!(status == BackupStatus::Running, hours < 12, "after {hours} hours");
    }

    Ok(())
}
