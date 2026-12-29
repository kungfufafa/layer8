//! Copies between storages. `rclone` is faked with a folder of this computer for each server, and its copy copies
//! the listed files between them and tells of each one as `rclone` does.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use app::actions::look_after_transfers;
use app::ai::agents::Assistant;
use app::graph::Graph;
use app::jobs::CopyFiles;
use app::models::{
    Access, AiConnection, AiProvider, BackupDestination, Change, ChangeAction, Clearance, ConversationMessage,
    DestinationKind, Heartbeat, LeftOut, LeftOutReason, Process, Role, StorageAbility, StoragePermission,
    StorageTransfer, SubjectType, TransferFailure, TransferStatus, User,
};
use laravel::ai::Agent;
use laravel::crypt;
use laravel::db::Json;
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::queue;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

const OFFICE: &str = "[fil]\ntype = sftp\nhost = files.example\nuser = layer8\n";

const DEPOT: &str = "[gudang]\ntype = sftp\nhost = depot.example\nuser = layer8\n";

/// What Layer8 names a backup of its own, which is one in any folder named `layer8`.
const NAMED_LIKE_A_BACKUP: &str = "arsip/catatan/layer8/layer8-20261227T020000Z-0123456789ab-k3x9q2.sqlite.gz";

/// From this size on the fake `rclone` sends a file in parts, as `rclone` does from 256 MiB on with S3.
const MULTI_THREAD_CUTOFF: u64 = 15;

/// The settings files that the copies read, as they were while `rclone` ran.
type Settings = Arc<Mutex<Vec<String>>>;

/// An office with Layer8's backups in `arsip/layer8`, and a depot with its own in `simpan/layer8`.
struct Servers {
    office: TempDir,
    depot: TempDir,
}

impl Servers {
    fn new() -> Self {
        let servers = Self {
            office: TempDir::new().expect("a folder for the office"),
            depot: TempDir::new().expect("a folder for the depot"),
        };
        servers.write(
            "fil",
            &[
                ("arsip/laporan/2026.pdf", "laporan tahunan"),
                ("arsip/laporan/bulanan/januari.pdf", "laporan januari"),
                ("arsip/catatan.txt", "catatan rapat"),
                ("arsip/layer8/layer8-2026.sqlite.gz", "cadangan kantor"),
            ],
        );
        servers.write("gudang", &[("simpan/layer8/layer8-2026.sqlite.gz", "cadangan gudang")]);
        fs::create_dir_all(servers.depot.path().join("masuk")).expect("the folder can be made");

        servers
    }

    fn folder(&self, remote: &str) -> &Path {
        match remote {
            "fil" => self.office.path(),
            "gudang" => self.depot.path(),
            _ => panic!("no server for {remote}"),
        }
    }

    fn write(&self, remote: &str, files: &[(&str, &str)]) {
        for (path, contents) in files {
            let path = self.folder(remote).join(path);
            fs::create_dir_all(path.parent().expect("a file is in a folder")).expect("the folder can be made");
            fs::write(path, contents).expect("the file can be written");
        }
    }

    fn read(&self, remote: &str, path: &str) -> Option<String> {
        fs::read_to_string(self.folder(remote).join(path)).ok()
    }

    /// Answers like `rclone` for both servers, and keeps the settings that each copy read.
    fn fake(&self) -> (ProcessFake, Settings) {
        let folders: BTreeMap<String, PathBuf> = ["fil", "gudang"]
            .into_iter()
            .map(|remote| (remote.to_owned(), self.folder(remote).to_owned()))
            .collect();
        let settings = Settings::default();
        let kept = settings.clone();
        let fake = process::fake()
            .with("rclone *", move |process: &Invocation| rclone(&folders, &kept, process))
            .prevent_stray_processes();

        (fake, settings)
    }
}

fn rclone(folders: &BTreeMap<String, PathBuf>, settings: &Settings, process: &Invocation) -> FakeResult {
    let arguments: Vec<String> = process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let local = |target: &str| {
        let (remote, path) = target.split_once(':').expect("a path at a server");
        let remote = remote
            .trim_start_matches("layer8-from-")
            .trim_start_matches("layer8-to-");

        folders[remote].join(path.trim_start_matches('/'))
    };
    let missing = || {
        process::result()
            .exit_code(3)
            .error_output("ERROR : directory not found")
    };

    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["lsjson", "--no-mimetype", "--", target] => match listed(&local(target), false) {
            Some(entries) => process::result().output(json!(entries).to_string()),
            None => missing(),
        },
        ["lsjson", "-R", "--no-mimetype", "--", target] => match listed(&local(target), true) {
            Some(entries) => process::result().output(as_lines(&entries)),
            None => missing(),
        },
        ["lsjson", "--stat", "--no-mimetype", "--", target] => {
            let path = local(target);

            match (path.exists(), path.is_dir()) {
                (true, true) => process::result().output(
                    json!({
                        "Path": "",
                        "Name": "",
                        "Size": -1,
                        "ModTime": "2026-12-27T10:00:00+07:00",
                        "IsDir": true,
                    })
                    .to_string(),
                ),
                (true, false) => process::result().output(told(path.parent().expect("in a folder"), &path).to_string()),
                (false, _) => process::result().exit_code(3),
            }
        }
        ["deletefile", "--", target] => match fs::remove_file(local(target)) {
            Ok(()) => process::result(),
            Err(_) => missing(),
        },
        ["mkdir", "--", target] => match fs::create_dir_all(local(target)) {
            Ok(()) => process::result(),
            Err(_) => missing(),
        },
        [
            "copy",
            "--files-from-raw",
            list,
            "--use-json-log",
            "--log-level",
            "INFO",
            "--stats",
            "2s",
            "--stats-log-level",
            "NOTICE",
            "--partial-suffix",
            _suffix,
            ref rest @ ..,
        ] => {
            let (keeps_existing, from, to) = match rest {
                ["--ignore-existing", "--", from, to] => (true, from, to),
                ["--", from, to] => (false, from, to),
                _ => panic!("unexpected: {}", process.command()),
            };
            let config = process.env("RCLONE_CONFIG").expect("the settings of both sides");
            settings
                .lock()
                .expect("the settings")
                .push(fs::read_to_string(config).expect("the settings are there while rclone runs"));

            copied(
                &local(from),
                &local(to),
                &fs::read_to_string(list).expect("the list"),
                keeps_existing,
            )
        }
        _ => panic!("unexpected: {}", process.command()),
    }
}

/// Copies the listed files as `rclone` does: one that is gone is skipped without a word, one named `tolak.txt` is
/// refused by the target, as OneDrive refuses some names, and a large one is said to go in parts.
fn copied(from: &Path, to: &Path, list: &str, keeps_existing: bool) -> FakeResult {
    let (mut said, mut bytes, mut failed) = (Vec::new(), 0, false);

    for file in list.lines().filter(|line| !line.is_empty()) {
        let (source, target) = (from.join(file), to.join(file));

        if !source.is_file() || (keeps_existing && target.exists()) {
            continue;
        }
        if file.ends_with("tolak.txt") {
            said.push(json!({"level": "error", "msg": "Failed to copy: invalid name", "object": file}));
            failed = true;
            continue;
        }
        fs::create_dir_all(target.parent().expect("a file is in a folder")).expect("the folder can be made");
        let size = fs::copy(&source, &target).expect("the file can be copied");
        let told = if size >= MULTI_THREAD_CUTOFF {
            "Multi-thread Copied (new)"
        } else {
            "Copied (new)"
        };
        bytes += size;
        said.push(json!({"level": "info", "msg": told, "object": file}));
    }
    said.push(json!({
        "level": "notice",
        "msg": "stats",
        "stats": {"bytes": bytes, "transfers": said.len(), "speed": 0.0, "transferring": []},
    }));
    let lines: Vec<String> = said.iter().map(Value::to_string).collect();

    process::result()
        .error_output(format!("{}\n", lines.join("\n")))
        .exit_code(i32::from(failed))
}

fn listed(folder: &Path, deep: bool) -> Option<Vec<Value>> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];

    while let Some(next) = folders.pop() {
        for item in fs::read_dir(&next).ok()? {
            let path = item.ok()?.path();

            if deep && path.is_dir() {
                folders.push(path.clone());
            }
            found.push(told(folder, &path));
        }
    }

    Some(found)
}

/// Entries as `rclone` writes them while it looks deeper: one a line, with a comma after all but the last.
fn as_lines(entries: &[Value]) -> String {
    let lines: Vec<String> = entries.iter().map(Value::to_string).collect();

    format!("[\n{}\n]\n", lines.join(",\n"))
}

/// What `rclone` tells of a file or folder. A file named `baris-baru.txt` stands for one with a line break in its
/// name, which this computer can't keep.
fn told(folder: &Path, path: &Path) -> Value {
    let names: Vec<String> = path
        .strip_prefix(folder)
        .expect("it's in the folder")
        .components()
        .map(|name| name.as_os_str().to_string_lossy().replace("baris-baru", "baris\nbaru"))
        .collect();
    let is_folder = path.is_dir();

    json!({
        "Path": names.join("/"),
        "Name": names.last(),
        "Size": if is_folder { -1 } else { fs::metadata(path).expect("the file is there").len() as i64 },
        "ModTime": "2026-12-27T10:00:00+07:00",
        "IsDir": is_folder,
    })
}

async fn storage(name: &str, config: &str, folder: &str, access: Access) -> laravel::Result<BackupDestination> {
    storage_kind(name, DestinationKind::Sftp, config, folder, access).await
}

async fn storage_kind(
    name: &str,
    kind: DestinationKind,
    config: &str,
    folder: &str,
    access: Access,
) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind,
        config: crypt::encrypt_string(config)?,
        folder,
        access,
        checked_at: laravel::now().timestamp(),
    })
    .await
}

async fn office() -> laravel::Result<BackupDestination> {
    storage("Kantor", OFFICE, "arsip", Access::AllFiles).await
}

async fn depot() -> laravel::Result<BackupDestination> {
    storage("Gudang", DEPOT, "simpan", Access::AllFiles).await
}

/// Someone who isn't an admin, with the storages and abilities that an admin gave them.
async fn given(role: Role, storages: &[(&BackupDestination, StorageAbility)]) -> laravel::Result<User> {
    let mut user = User::factory().create().await?;
    update!(user { role }).await?;
    for (storage, ability) in storages {
        create!(StoragePermission {
            user_id: user.id,
            backup_destination_id: storage.id,
            ability: *ability,
        })
        .await?;
    }

    Ok(user)
}

async fn ask(
    app: &Application,
    user: &User,
    (source, path): (&BackupDestination, &str),
    (target, folder): (&BackupDestination, &str),
    replaces: bool,
) -> TestResponse {
    app.post("/storage-transfers")
        .json(json!({
            "source_destination_id": source.id,
            "source_path": path,
            "target_destination_id": target.id,
            "target_folder": folder,
            "replaces": replaces,
        }))
        .acting_as(user)
        .await
}

async fn latest() -> laravel::Result<StorageTransfer> {
    Ok(StorageTransfer::query()
        .latest(StorageTransfer::id)
        .first()
        .await?
        .expect("a copy was asked for"))
}

/// Asks for a copy and runs it on the worker of copies at once.
async fn copy(
    app: &Application,
    user: &User,
    source: (&BackupDestination, &str),
    target: (&BackupDestination, &str),
    replaces: bool,
) -> laravel::Result<StorageTransfer> {
    let queue = queue::fake();
    ask(app, user, source, target, replaces).await.assert_valid(&[]);
    let transfer = latest().await?;
    queue.assert_pushed_where::<CopyFiles>(|job| job.transfer.id == transfer.id && job.queue() == "copies");

    app.job(CopyFiles { transfer }).await.assert_succeeded();

    latest().await
}

/// The copies that someone reads on the page of a storage.
async fn shown(app: &Application, user: &User, storage: &BackupDestination) -> Value {
    app.get(format!("/backup-destinations/{}", storage.id))
        .acting_as(user)
        .await
        .assert_inertia()
        .prop("transfers")
        .cloned()
        .unwrap_or_default()
}

async fn assistant_changes(app: &Application, user: &User) -> laravel::Result<String> {
    let connection = match AiConnection::query().first().await? {
        Some(connection) => connection,
        None => {
            create!(AiConnection {
                name: "AI kantor",
                provider: AiProvider::Anthropic,
                model: "claude-opus-5-6",
                api_key: laravel::crypt::encrypt_string("right-key")?,
            })
            .await?
        }
    };
    let _fake = Assistant::fake().script([
        laravel::ai::Reply::call("list_changes", json!({})),
        laravel::ai::Reply::text("Baik."),
    ]);
    let started = app
        .post("/conversations")
        .json(json!({ "text": "apa yang berubah?" }))
        .acting_as(user)
        .await;
    let id = started.assert_ok().json()["id"].as_str().unwrap_or_default().to_owned();
    app.post(format!("/conversations/{id}/messages"))
        .acting_as(user)
        .json(json!({
            "text": "apa yang berubah?",
            "ai_connection_id": connection.id,
            "page": "Server",
            "item": null,
            "timezone": "Asia/Jakarta",
        }))
        .await
        .assert_ok();

    Ok(ConversationMessage::query()
        .filter(ConversationMessage::conversation_id.eq(&id))
        .filter(ConversationMessage::role.eq("tool"))
        .get()
        .await?
        .into_iter()
        .map(|answer| answer.payload)
        .collect())
}

fn partial_of(transfer: u64, tries: i32) -> String {
    fn base36(mut value: u64, width: usize) -> String {
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut chars = vec![b'0'; width];
        for slot in chars.iter_mut().rev() {
            *slot = DIGITS[(value % 36) as usize];
            value /= 36;
        }

        String::from_utf8(chars).expect("base36")
    }

    format!(".{}{}", base36(transfer, 13), base36(tries as u64, 2))
}

fn left_out(transfer: &StorageTransfer) -> Vec<(&str, LeftOutReason)> {
    transfer
        .left_out
        .0
        .iter()
        .map(|left| (left.path.as_str(), left.reason))
        .collect()
}

#[laravel::test]
async fn a_folder_is_copied_into_another_storage(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (rclone, settings) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;

    let transfer = copy(&app, &manager, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    assert_eq!(transfer.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("gudang", "masuk/laporan/bulanan/januari.pdf").as_deref(),
        Some("laporan januari")
    );
    assert_eq!(
        servers.read("gudang", "masuk/laporan/2026.pdf").as_deref(),
        Some("laporan tahunan")
    );
    assert_eq!((transfer.files_done, transfer.files_total), (2, Some(2)));
    assert_eq!(transfer.bytes_done, 30);
    assert_eq!(transfer.bytes_total, Some(30));
    assert_eq!(transfer.user_id, Some(manager.id));
    rclone.assert_not_ran("rclone sync *");
    let settings = settings.lock().expect("the settings").clone();
    assert_eq!(settings.len(), 1);
    assert!(settings[0].contains("[layer8-from-fil]") && settings[0].contains("[layer8-to-gudang]"));
    assert!(settings[0].contains("host = depot.example"));

    let changes = Change::query().get().await?;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].subject_type, Some(SubjectType::Storage));
    assert_eq!(changes[0].subject_id, Some(depot.id));
    assert_eq!(changes[0].action, ChangeAction::Copy);
    assert_eq!(
        changes[0].summary,
        "arsip/laporan dari Kantor disalin ke masuk di Gudang."
    );
    assert_eq!(changes[0].changed_by, manager.name);

    Ok(())
}

#[laravel::test]
async fn a_copy_in_the_targets_history_keeps_its_source_private(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    let reader = given(Role::Viewer, &[(&depot, StorageAbility::View)]).await?;
    let editor = given(Role::Editor, &[(&depot, StorageAbility::Manage)]).await?;
    let mut limited = given(Role::Viewer, &[(&depot, StorageAbility::View)]).await?;
    update!(limited {
        sees_all_clients: false
    })
    .await?;

    copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    for user in [&reader, &editor, &limited] {
        for at in ["/changes", "/changes?kind=storage"] {
            let page = app.get(at).acting_as(user).await;
            let changes = page.assert_inertia().prop("changes").cloned().unwrap_or_default();
            assert_eq!(changes["data"][0]["summary"], "Sebuah berkas disalin di Gudang.");
            assert!(!page.text().contains("Kantor"));
            assert!(!page.text().contains("laporan"));
        }
        let answer = assistant_changes(&app, user).await?;
        assert!(answer.contains("Gudang"), "{answer}");
        assert!(!answer.contains("Kantor"), "{answer}");
        assert!(!answer.contains("laporan"), "{answer}");
    }
    for at in ["/changes", "/changes?kind=storage"] {
        let page = app.get(at).acting_as(&admin).await;
        assert!(page.text().contains("laporan dari Kantor"));
    }

    Ok(())
}

#[laravel::test]
async fn a_copy_preserves_unrelated_partials_at_the_target(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let parts = [
        ("masuk/laporan/2026.pdf.0a1b2c3d.partial", "salinan lain"),
        ("masuk/laporan/bulanan/januari.pdf.cafebabe.partial", "berkas asli"),
    ];
    servers.write("gudang", &parts);
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let transfer = copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    assert_eq!(transfer.status, TransferStatus::Succeeded);
    for (path, contents) in parts {
        assert_eq!(servers.read("gudang", path).as_deref(), Some(contents));
    }

    Ok(())
}

#[laravel::test]
async fn a_file_copy_clears_only_its_own_leftover_beside_the_file(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    let _queue = queue::fake();
    ask(&app, &admin, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    app.delete(format!("/storage-transfers/{}", transfer.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    let own = format!("masuk/catatan.txt.abcd1234{}", partial_of(transfer.id, 1));
    let other = format!("masuk/catatan.txt.abcd1234{}", partial_of(transfer.id + 9, 1));
    servers.write(
        "gudang",
        &[
            (own.as_str(), "sisa"),
            (other.as_str(), "salinan lain"),
            ("masuk/catatan.txt.user.partial", "berkas orang"),
        ],
    );
    app.post(format!("/storage-transfers/{}/retry", transfer.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let waiting = latest().await?;
    app.job(CopyFiles { transfer: waiting }).await.assert_succeeded();
    assert_eq!(servers.read("gudang", &own), None);
    assert_eq!(servers.read("gudang", &other).as_deref(), Some("salinan lain"));
    assert_eq!(
        servers.read("gudang", "masuk/catatan.txt.user.partial").as_deref(),
        Some("berkas orang")
    );
    assert_eq!(
        servers.read("gudang", "masuk/catatan.txt").as_deref(),
        Some("catatan rapat")
    );

    Ok(())
}

#[laravel::test]
async fn a_copy_keeps_empty_folders(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    fs::create_dir_all(servers.office.path().join("arsip/kosong/dalam"))?;
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let transfer = copy(&app, &admin, (&office, "arsip/kosong"), (&depot, "masuk"), false).await?;

    assert_eq!(transfer.status, TransferStatus::Succeeded);
    assert_eq!((transfer.files_done, transfer.files_total), (0, Some(0)));
    assert!(servers.depot.path().join("masuk/kosong/dalam").is_dir());

    Ok(())
}

#[laravel::test]
async fn a_copy_between_twin_storages_keeps_the_source(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    fs::create_dir_all(servers.office.path().join("salin"))?;
    fs::create_dir_all(servers.office.path().join("masuk"))?;
    let (_rclone, _) = servers.fake();
    let office = office().await?;
    let twin = storage("Kantor lagi", OFFICE, "arsip", Access::AllFiles).await?;
    let rooted = storage("Kantor akar", OFFICE, "/arsip", Access::AllFiles).await?;
    let admin = User::factory().create().await?;
    let refused = "Salinan tidak bisa ditaruh di tempat asalnya atau di dalamnya";

    ask(&app, &admin, (&office, "arsip/catatan.txt"), (&twin, "arsip"), true)
        .await
        .assert_invalid_messages(&[("target_folder", refused)]);
    ask(&app, &admin, (&office, "arsip/catatan.txt"), (&rooted, "arsip"), true)
        .await
        .assert_invalid_messages(&[("target_folder", refused)]);
    ask(&app, &admin, (&office, "arsip"), (&rooted, "arsip"), true)
        .await
        .assert_invalid_messages(&[("target_folder", refused)]);
    assert_eq!(
        servers.read("fil", "arsip/catatan.txt").as_deref(),
        Some("catatan rapat")
    );

    let disjoint = copy(&app, &admin, (&office, "arsip/catatan.txt"), (&rooted, "masuk"), true).await?;
    assert_eq!(disjoint.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("fil", "arsip/catatan.txt").as_deref(),
        Some("catatan rapat")
    );
    assert_eq!(
        servers.read("fil", "masuk/catatan.txt").as_deref(),
        Some("catatan rapat")
    );

    let beside = copy(&app, &admin, (&office, "arsip/catatan.txt"), (&twin, "salin"), true).await?;
    assert_eq!(beside.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("fil", "arsip/catatan.txt").as_deref(),
        Some("catatan rapat")
    );
    assert_eq!(
        servers.read("fil", "salin/catatan.txt").as_deref(),
        Some("catatan rapat")
    );

    Ok(())
}

#[laravel::test]
async fn what_is_at_the_target_stays_unless_replacing_was_chosen(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write("gudang", &[("masuk/laporan/2026.pdf", "versi gudang")]);
    let (rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let kept = copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    assert_eq!(kept.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("gudang", "masuk/laporan/2026.pdf").as_deref(),
        Some("versi gudang")
    );
    assert_eq!((kept.files_done, kept.files_total, kept.files_skipped), (1, Some(1), 1));
    rclone.assert_ran_where(|process| {
        process
            .arguments()
            .iter()
            .any(|argument| argument == "--ignore-existing")
    });

    let replaced = copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), true).await?;

    assert_eq!(replaced.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("gudang", "masuk/laporan/2026.pdf").as_deref(),
        Some("laporan tahunan")
    );
    assert_eq!((replaced.files_done, replaced.files_skipped), (2, 0));

    Ok(())
}

#[laravel::test]
async fn whoever_may_not_copy_is_refused(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (rclone, _) = servers.fake();
    let queue = queue::fake();
    let (office, depot) = (office().await?, depot().await?);
    let vault = storage("Brankas", DEPOT, "brankas", Access::BackupsOnly).await?;
    let looker = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::View)],
    )
    .await?;
    let viewer = given(
        Role::Viewer,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::View)],
    )
    .await?;
    let stranger = given(Role::Editor, &[(&depot, StorageAbility::Manage)]).await?;
    let admin = User::factory().create().await?;

    ask(&app, &viewer, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false)
        .await
        .assert_forbidden();
    ask(&app, &looker, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false)
        .await
        .assert_invalid_messages(&[("target_destination_id", "tidak bisa menyalin ke penyimpanan ini")]);
    ask(
        &app,
        &stranger,
        (&office, "arsip/catatan.txt"),
        (&depot, "masuk"),
        false,
    )
    .await
    .assert_not_found();
    ask(&app, &stranger, (&depot, "masuk"), (&office, "arsip"), false)
        .await
        .assert_invalid_messages(&[("target_destination_id", "sudah tidak ada")]);
    ask(&app, &admin, (&office, "arsip/catatan.txt"), (&vault, ""), false)
        .await
        .assert_invalid_messages(&[("target_destination_id", "tidak bisa menyalin ke penyimpanan ini")]);
    ask(&app, &admin, (&vault, "brankas"), (&depot, "masuk"), false)
        .await
        .assert_not_found();
    for path in ["arsip/../..", "arsip//catatan.txt", "/arsip", "arsip/\ncatatan.txt"] {
        ask(&app, &admin, (&office, path), (&depot, "masuk"), false)
            .await
            .assert_not_found();
        ask(&app, &admin, (&office, "arsip/catatan.txt"), (&depot, path), false)
            .await
            .assert_not_found();
    }
    ask(&app, &admin, (&office, ""), (&depot, "masuk"), false)
        .await
        .assert_invalid_messages(&[("source_path", "Pilih file atau folder di penyimpanan ini")]);
    ask(&app, &admin, (&office, "arsip/tidak-ada.txt"), (&depot, "masuk"), false)
        .await
        .assert_invalid_messages(&[("source_path", "Ini sudah tidak ada")]);
    ask(
        &app,
        &admin,
        (&office, "arsip/catatan.txt"),
        (&depot, "tidak-ada"),
        false,
    )
    .await
    .assert_invalid_messages(&[("target_folder", "Ini sudah tidak ada")]);

    queue.assert_nothing_pushed();
    rclone.assert_not_ran("rclone copy *");
    assert_eq!(StorageTransfer::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn nobody_copies_into_backups_and_others_copy_none_out(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write("gudang", &[("layer8/catatan.txt", "bukan backup")]);
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::Manage), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;

    ask(
        &app,
        &admin,
        (&office, "arsip/catatan.txt"),
        (&depot, "simpan/layer8"),
        false,
    )
    .await
    .assert_invalid_messages(&[("target_folder", "Di sini tersimpan backup")]);
    ask(
        &app,
        &manager,
        (&office, "arsip/catatan.txt"),
        (&depot, "simpan/layer8"),
        false,
    )
    .await
    .assert_invalid_messages(&[("target_folder", "sudah tidak ada")]);
    ask(&app, &manager, (&depot, "layer8"), (&depot, "simpan"), false)
        .await
        .assert_invalid_messages(&[("target_folder", "sudah tidak ada")]);
    ask(&app, &manager, (&office, "arsip/layer8"), (&depot, "masuk"), false)
        .await
        .assert_invalid_messages(&[("source_path", "Ini sudah tidak ada")]);

    let theirs = copy(&app, &manager, (&office, "arsip"), (&depot, "masuk"), false).await?;
    assert_eq!(theirs.status, TransferStatus::Succeeded);
    assert_eq!(theirs.files_total, Some(3));
    assert_eq!(left_out(&theirs), []);
    assert_eq!(servers.read("gudang", "masuk/arsip/layer8/layer8-2026.sqlite.gz"), None);

    servers.write("fil", &[(NAMED_LIKE_A_BACKUP, "cadangan bernama")]);
    let admins = copy(&app, &admin, (&office, "arsip"), (&depot, "masuk"), false).await?;
    assert_eq!(admins.status, TransferStatus::Succeeded);
    assert_eq!(
        servers
            .read("gudang", "masuk/arsip/layer8/layer8-2026.sqlite.gz")
            .as_deref(),
        Some("cadangan kantor")
    );
    let named = format!("masuk/{NAMED_LIKE_A_BACKUP}");
    assert_eq!(left_out(&admins), [(&named["masuk/".len()..], LeftOutReason::Backups)]);
    assert_eq!(servers.read("gudang", &named), None);

    Ok(())
}

#[laravel::test]
async fn a_copy_never_lands_on_or_inside_what_it_copies(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let office = office().await?;
    let same_login = storage("Kantor lengkap", OFFICE, "", Access::AllFiles).await?;
    let admin = User::factory().create().await?;
    let refused = "Salinan tidak bisa ditaruh di tempat asalnya atau di dalamnya";

    for (storage, folder) in [
        (&office, "arsip"),
        (&office, "arsip/laporan"),
        (&office, "arsip/laporan/bulanan"),
        (&same_login, "arsip"),
        (&same_login, "arsip/laporan/bulanan"),
    ] {
        ask(&app, &admin, (&office, "arsip/laporan"), (storage, folder), false)
            .await
            .assert_invalid_messages(&[("target_folder", refused)]);
    }
    ask(
        &app,
        &admin,
        (&office, "arsip/laporan/bulanan"),
        (&same_login, "arsip/laporan"),
        false,
    )
    .await
    .assert_invalid_messages(&[("target_folder", refused)]);

    let beside = copy(
        &app,
        &admin,
        (&office, "arsip/laporan/bulanan"),
        (&same_login, "arsip"),
        false,
    )
    .await?;
    assert_eq!(beside.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("fil", "arsip/bulanan/januari.pdf").as_deref(),
        Some("laporan januari")
    );

    Ok(())
}

#[laravel::test]
async fn rights_are_asked_again_when_the_copy_starts(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let waiting = async || -> laravel::Result<StorageTransfer> {
        let _queue = queue::fake();
        ask(&app, &manager, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false)
            .await
            .assert_valid(&[]);

        latest().await
    };
    let run = async |transfer: StorageTransfer| -> laravel::Result<StorageTransfer> {
        app.job(CopyFiles { transfer }).await.assert_succeeded();

        latest().await
    };

    let transfer = waiting().await?;
    StoragePermission::query()
        .filter(StoragePermission::backup_destination_id.eq(depot.id))
        .update()
        .ability(StorageAbility::View)
        .await?;
    let ended = run(transfer).await?;
    assert_eq!(ended.status, TransferStatus::Failed);
    assert_eq!(ended.failure_code, Some(TransferFailure::AccessTaken));

    StoragePermission::query()
        .filter(StoragePermission::backup_destination_id.eq(depot.id))
        .update()
        .ability(StorageAbility::Manage)
        .await?;
    let transfer = waiting().await?;
    BackupDestination::query()
        .filter(BackupDestination::id.eq(depot.id))
        .update()
        .access(Access::BackupsOnly)
        .await?;
    let ended = run(transfer).await?;
    assert_eq!(ended.failure_code, Some(TransferFailure::BackupsOnly));

    BackupDestination::query()
        .filter(BackupDestination::id.eq(depot.id))
        .update()
        .access(Access::AllFiles)
        .await?;
    let transfer = waiting().await?;
    app.delete(format!("/backup-destinations/{}", depot.id))
        .acting_as(&User::factory().create().await?)
        .await
        .assert_redirect();
    let mut removed = StorageTransfer::find(transfer.id).await?.expect("the copy is kept");
    assert_eq!(removed.status, TransferStatus::Failed);
    assert_eq!(removed.failure_code, Some(TransferFailure::StorageRemoved));
    assert_eq!(removed.target_destination_id, None);
    assert_eq!(removed.target_name, "Gudang");
    removed = run(removed).await?;
    assert_eq!(removed.status, TransferStatus::Failed);

    rclone.assert_not_ran("rclone copy *");
    assert_eq!(servers.read("gudang", "masuk/catatan.txt"), None);

    Ok(())
}

#[laravel::test]
async fn a_copy_whose_worker_stopped_goes_on_three_times_then_fails(app: Application) -> laravel::Result<()> {
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    let long_ago = (laravel::now() - 10.minutes()).timestamp();
    let running = async |tries: i32, is_stopping: bool| -> laravel::Result<StorageTransfer> {
        create!(StorageTransfer {
            user_id: admin.id,
            source_destination_id: office.id,
            target_destination_id: depot.id,
            source_name: "Kantor",
            target_name: "Gudang",
            source_path: "arsip/catatan.txt",
            target_folder: "masuk",
            status: TransferStatus::Running,
            tries,
            cancel_requested_at: is_stopping.then_some(long_ago),
            left_out: Json(Vec::<LeftOut>::new()),
            created_at: long_ago,
            started_at: long_ago,
            beat_at: long_ago,
        })
        .await
    };
    let resumed = running(1, false).await?;
    let given_up = running(3, false).await?;
    let stopped = running(2, true).await?;
    let mut fresh = running(1, false).await?;
    update!(fresh {
        beat_at: laravel::now().timestamp()
    })
    .await?;
    let queue = queue::fake();

    look_after_transfers().await?;

    let status = async |transfer: &StorageTransfer| -> laravel::Result<(TransferStatus, Option<TransferFailure>)> {
        let now = StorageTransfer::find(transfer.id).await?.expect("the copy is there");

        Ok((now.status, now.failure_code))
    };
    assert_eq!(status(&resumed).await?, (TransferStatus::Waiting, None));
    assert_eq!(
        status(&given_up).await?,
        (TransferStatus::Failed, Some(TransferFailure::Interrupted))
    );
    assert_eq!(status(&stopped).await?, (TransferStatus::Cancelled, None));
    assert_eq!(status(&fresh).await?, (TransferStatus::Running, None));
    app.delete(format!("/storage-transfers/{}", fresh.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    let page = shown(&app, &admin, &office).await;
    let read = |transfer: &StorageTransfer| {
        let rows = page["transfers"].as_array()?;
        let row = rows.iter().find(|row| row["id"] == transfer.id)?;

        Some((row["status"].clone(), row["is_stopping"].clone()))
    };
    assert_eq!(read(&stopped), Some((json!("cancelled"), json!(false))));
    assert_eq!(read(&fresh), Some((json!("running"), json!(true))));
    queue.assert_pushed_times::<CopyFiles>(1);
    queue.assert_pushed_where::<CopyFiles>(|job| job.transfer.id == resumed.id);

    drop(queue);
    let queue = queue::fake();
    look_after_transfers().await?;
    queue.assert_pushed_where::<CopyFiles>(|job| job.transfer.id == resumed.id);

    Ok(())
}

#[laravel::test]
async fn a_copy_is_stopped_and_goes_on_where_it_stopped(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let asker = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let other = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let queue = queue::fake();
    ask(&app, &asker, (&office, "arsip/laporan"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    let at = format!("/storage-transfers/{}", transfer.id);

    app.delete(&at).acting_as(&other).await.assert_not_found();
    app.delete(&at).acting_as(&asker).await.assert_redirect();
    assert_eq!(latest().await?.status, TransferStatus::Cancelled);
    app.post(format!("{at}/retry"))
        .acting_as(&other)
        .await
        .assert_not_found();

    let leftover = format!("masuk/laporan/2026.pdf.abcd1234{}", partial_of(transfer.id, 1));
    servers.write(
        "gudang",
        &[
            ("masuk/laporan/2026.pdf", "laporan tahunan"),
            ("masuk/laporan/bulanan/januari.pdf.1a2b3c4d.partial", "lapor"),
            (&leftover, "sisa"),
        ],
    );
    app.post(format!("{at}/retry"))
        .acting_as(&asker)
        .await
        .assert_valid(&[]);
    let waiting = latest().await?;
    assert_eq!((waiting.status, waiting.tries), (TransferStatus::Waiting, 0));
    queue.assert_pushed::<CopyFiles>();
    app.job(CopyFiles { transfer: waiting }).await.assert_succeeded();

    let ended = latest().await?;
    assert_eq!(ended.status, TransferStatus::Succeeded);
    assert_eq!((ended.files_done, ended.files_skipped), (1, 1));
    assert_eq!(
        servers.read("gudang", "masuk/laporan/bulanan/januari.pdf").as_deref(),
        Some("laporan januari")
    );
    assert_eq!(
        servers
            .read("gudang", "masuk/laporan/bulanan/januari.pdf.1a2b3c4d.partial")
            .as_deref(),
        Some("lapor")
    );
    assert_eq!(servers.read("gudang", &leftover), None);
    let authors: Vec<String> = Change::query()
        .order_by(Change::id)
        .get()
        .await?
        .into_iter()
        .map(|change| change.changed_by)
        .collect();
    assert_eq!(authors, [asker.name.clone(), asker.name.clone()]);

    Ok(())
}

#[laravel::test]
async fn an_admin_retries_with_the_original_askers_access(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let asker = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;
    let _queue = queue::fake();
    ask(&app, &asker, (&office, "arsip"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    let at = format!("/storage-transfers/{}", transfer.id);
    app.delete(&at).acting_as(&asker).await.assert_redirect();
    app.post(format!("{at}/retry"))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let waiting = latest().await?;
    assert_eq!(waiting.status, TransferStatus::Waiting);
    app.job(CopyFiles { transfer: waiting }).await.assert_succeeded();

    let ended = latest().await?;
    assert_eq!(ended.status, TransferStatus::Succeeded);
    assert_eq!(ended.user_id, Some(asker.id));
    assert_eq!(shown(&app, &asker, &depot).await["transfers"][0]["id"], transfer.id);
    assert_eq!(
        servers.read("gudang", "masuk/arsip/catatan.txt").as_deref(),
        Some("catatan rapat")
    );
    assert!(!servers.depot.path().join("masuk/arsip/layer8").exists());
    let changes = Change::query().order_by(Change::id).get().await?;
    assert_eq!(changes[1].changed_by, admin.name);

    Ok(())
}

#[laravel::test]
async fn an_admin_retry_stops_when_the_asker_lost_the_source(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let asker = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;
    let _queue = queue::fake();
    ask(&app, &asker, (&office, "arsip"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    let at = format!("/storage-transfers/{}", transfer.id);
    app.delete(&at).acting_as(&asker).await.assert_redirect();
    StoragePermission::query()
        .filter(StoragePermission::user_id.eq(asker.id))
        .filter(StoragePermission::backup_destination_id.eq(office.id))
        .delete()
        .await?;
    servers.write("gudang", &[("masuk/arsip/catatan.txt", "lama")]);
    app.post(format!("{at}/retry"))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.job(CopyFiles {
        transfer: latest().await?,
    })
    .await
    .assert_succeeded();

    let ended = latest().await?;
    assert_eq!(ended.status, TransferStatus::Failed);
    assert_eq!(ended.failure_code, Some(TransferFailure::AccessTaken));
    assert_eq!(ended.user_id, Some(asker.id));
    assert_eq!(
        servers.read("gudang", "masuk/arsip/catatan.txt").as_deref(),
        Some("lama")
    );
    assert!(!servers.depot.path().join("masuk/arsip/layer8").exists());

    Ok(())
}

#[laravel::test]
async fn the_files_that_stay_behind_are_named_with_why(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write("fil", &[("arsip/laporan/tolak.txt", "ditolak")]);
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let transfer = copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    assert_eq!(transfer.status, TransferStatus::Failed);
    assert_eq!(left_out(&transfer), [("laporan/tolak.txt", LeftOutReason::Refused)]);
    assert_eq!(transfer.files_done, 2);
    assert_eq!(transfer.told_failure().as_deref(), Some("Failed to copy: invalid name"));
    let page = shown(&app, &admin, &depot).await;
    let row = &page["transfers"][0];
    assert_eq!(row["failure"], "Penyalinan berhenti. Admin bisa melihat sebabnya.");
    assert_eq!(row["detail"], "Failed to copy: invalid name");
    assert_eq!(row["left_out"][0]["reason"], "Tidak bisa disalin ke tujuan.");
    assert_eq!(page["waits_for_worker"], false);

    Ok(())
}

#[laravel::test]
async fn a_name_that_rclone_cant_be_given_is_left_out(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write(
        "fil",
        &[
            ("arsip/laporan/baris-baru.txt", "baris"),
            ("arsip/layer8/baris-baru.txt", "baris"),
        ],
    );
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;

    let theirs = copy(&app, &manager, (&office, "arsip"), (&depot, "masuk"), false).await?;
    assert_eq!(
        left_out(&theirs),
        [("arsip/laporan/baris\nbaru.txt", LeftOutReason::Name)]
    );

    let admins = copy(&app, &admin, (&office, "arsip"), (&depot, "masuk"), false).await?;
    let mut named = left_out(&admins);
    named.sort_unstable_by_key(|(path, _)| *path);
    assert_eq!(
        named,
        [
            ("arsip/laporan/baris\nbaru.txt", LeftOutReason::Name),
            ("arsip/layer8/baris\nbaru.txt", LeftOutReason::Name),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn others_read_their_own_copies_and_nothing_of_backups(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;
    copy(&app, &admin, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false).await?;
    let mut theirs = copy(&app, &manager, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;
    update!(theirs {
        status: TransferStatus::Failed,
        failure_code: TransferFailure::BecameBackups,
        failure: crypt::encrypt_string("cadangan di simpan/layer8")?,
        left_out: Json(vec![LeftOut {
            path: "laporan/2026.pdf".to_owned(),
            reason: LeftOutReason::Backups,
        }]),
        left_out_count: 1,
    })
    .await?;

    let seen = shown(&app, &manager, &depot).await;
    let rows = seen["transfers"].as_array().expect("a list");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], theirs.id);
    assert_eq!(
        rows[0]["failure"],
        "Sebagian salinan ini tidak lagi terbuka untuk Anda."
    );
    assert_eq!(rows[0]["detail"], Value::Null);
    assert_eq!(rows[0]["left_out"][0]["reason"], "Tidak bisa ditaruh di sana.");
    assert!(!seen.to_string().contains("layer8"));
    assert_eq!(
        shown(&app, &admin, &depot).await["transfers"].as_array().map(Vec::len),
        Some(2)
    );

    let at = format!("/storage-transfers/{}", theirs.id);
    StoragePermission::query()
        .filter(StoragePermission::backup_destination_id.eq(office.id))
        .delete()
        .await?;
    assert_eq!(shown(&app, &manager, &depot).await["transfers"], json!([]));
    app.post(format!("{at}/retry"))
        .acting_as(&manager)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn what_others_copy_is_the_same_whatever_the_backups_hold(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let read = async |folder: &str| -> laravel::Result<String> {
        let transfer = copy(&app, &manager, (&office, "arsip"), (&depot, folder), false).await?;
        let mut row = shown(&app, &manager, &depot).await["transfers"][0].clone();
        for changing in ["id", "target_folder", "created_at", "finished_at"] {
            row[changing] = Value::Null;
        }
        assert_eq!(transfer.status, TransferStatus::Succeeded);

        Ok(row.to_string())
    };
    let before = read("masuk").await?;

    fs::create_dir_all(servers.depot.path().join("lagi"))?;
    servers.write(
        "fil",
        &[
            ("arsip/layer8/layer8-2027.sqlite.gz", "cadangan baru"),
            ("arsip/layer8/lama/toko.tar", "cadangan lama"),
        ],
    );

    assert_eq!(read("lagi").await?, before);

    Ok(())
}

#[laravel::test]
async fn a_copy_tells_how_much_it_is_and_where_it_may_go(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let manager = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let admin = User::factory().create().await?;
    let stranger = given(Role::Editor, &[(&depot, StorageAbility::Manage)]).await?;
    let json = async |user: &User, url: String| -> Value {
        app.get(url)
            .acting_as(user)
            .header("accept", "application/json")
            .await
            .assert_ok()
            .json()
    };
    let folders = |found: &Value| -> Vec<String> {
        found["folders"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|folder| folder["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    };

    let size = json(&manager, format!("/backup-destinations/{}/size?path=arsip", office.id)).await;
    assert_eq!((size["files"].as_u64(), size["bytes"].as_u64()), (Some(3), Some(43)));
    let size = json(&admin, format!("/backup-destinations/{}/size?path=arsip", office.id)).await;
    assert_eq!(size["files"].as_u64(), Some(4));
    app.get(format!("/backup-destinations/{}/folders?path=simpan", depot.id))
        .acting_as(&manager)
        .header("accept", "application/json")
        .await
        .assert_not_found();
    assert_eq!(
        folders(
            &json(
                &manager,
                format!("/backup-destinations/{}/folders?path=arsip", office.id)
            )
            .await
        ),
        ["laporan"]
    );
    assert_eq!(
        folders(&json(&admin, format!("/backup-destinations/{}/folders?path=simpan", depot.id)).await),
        ["layer8"]
    );
    for url in [
        format!("/backup-destinations/{}/size?path=arsip", office.id),
        format!("/backup-destinations/{}/folders?path=", office.id),
    ] {
        app.get(url)
            .acting_as(&stranger)
            .header("accept", "application/json")
            .await
            .assert_not_found();
    }

    let page = app
        .get(format!("/backup-destinations/{}", office.id))
        .acting_as(&manager)
        .await
        .assert_inertia();
    let targets: Vec<&str> = page
        .prop("copy_targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|target| target["name"].as_str())
        .collect();
    assert_eq!(targets, ["Gudang"]);

    Ok(())
}

#[laravel::test]
async fn a_worker_for_copies_is_missed_only_once_it_ran(app: Application) -> laravel::Result<()> {
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    for process in [Process::Scheduler, Process::Worker, Process::Web] {
        Heartbeat::record(process).await?;
    }
    let long_ago = (laravel::now() - 1.hours()).timestamp();
    Heartbeat::query().update().running_since(long_ago).await?;
    create!(StorageTransfer {
        user_id: admin.id,
        source_destination_id: office.id,
        target_destination_id: depot.id,
        source_name: "Kantor",
        target_name: "Gudang",
        source_path: "arsip/catatan.txt",
        target_folder: "masuk",
        status: TransferStatus::Waiting,
        left_out: Json(Vec::<LeftOut>::new()),
        created_at: long_ago,
    })
    .await?;

    assert_eq!(Process::stopped(&Heartbeat::query().get().await?), []);
    assert_eq!(shown(&app, &admin, &depot).await["waits_for_worker"], true);

    Heartbeat::record(Process::Copier).await?;
    assert_eq!(shown(&app, &admin, &depot).await["waits_for_worker"], false);

    Heartbeat::query()
        .filter(Heartbeat::process.eq(Process::Copier))
        .update()
        .beat_at(long_ago)
        .await?;
    assert_eq!(Process::stopped(&Heartbeat::query().get().await?), [Process::Copier]);
    assert_eq!(shown(&app, &admin, &depot).await["waits_for_worker"], true);

    Ok(())
}

#[laravel::test]
async fn an_empty_folder_is_found_and_can_be_copied(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    fs::create_dir_all(servers.office.path().join("arsip/kosong"))?;
    fs::create_dir_all(servers.depot.path().join("kosong"))?;
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let into_empty = copy(&app, &admin, (&office, "arsip/catatan.txt"), (&depot, "kosong"), false).await?;
    assert_eq!(into_empty.status, TransferStatus::Succeeded);
    assert_eq!(
        servers.read("gudang", "kosong/catatan.txt").as_deref(),
        Some("catatan rapat")
    );

    let empty = copy(&app, &admin, (&office, "arsip/kosong"), (&depot, "masuk"), false).await?;
    assert_eq!(empty.status, TransferStatus::Succeeded);
    assert!(servers.depot.path().join("masuk/kosong").is_dir());

    Ok(())
}

#[laravel::test]
async fn ordinary_copies_between_storages_that_may_share_a_host_are_allowed(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write("gudang", &[("bucket/masuk/.keep", "x")]);
    let (_rclone, _) = servers.fake();
    let sftp = storage_kind(
        "SFTP Lokal",
        DestinationKind::Sftp,
        "[fil]\ntype = sftp\nhost = 127.0.0.1\nport = 2222\nuser = alice\n",
        "arsip",
        Access::AllFiles,
    )
    .await?;
    let s3 = storage_kind(
        "S3 Lokal",
        DestinationKind::S3,
        "[gudang]\ntype = s3\nprovider = Other\nendpoint = http://127.0.0.1:9000\naccess_key_id = a\nsecret_access_key = b\n",
        "bucket/masuk",
        Access::AllFiles,
    )
    .await?;
    let other = storage(
        "Server B",
        "[gudang]\ntype = sftp\nhost = depot.example\nuser = bob\n",
        "simpan",
        Access::AllFiles,
    )
    .await?;
    let drive_from = storage_kind(
        "Drive A",
        DestinationKind::Drive,
        "[fil]\ntype = drive\ntoken = {\"access_token\":\"a\"}\n",
        "",
        Access::AllFiles,
    )
    .await?;
    let drive_to = storage_kind(
        "Drive B",
        DestinationKind::Drive,
        "[gudang]\ntype = drive\ntoken = {\"access_token\":\"b\"}\n",
        "",
        Access::AllFiles,
    )
    .await?;
    let admin = User::factory().create().await?;

    let to_s3 = copy(&app, &admin, (&sftp, "arsip/catatan.txt"), (&s3, ""), false).await?;
    assert_eq!(to_s3.status, TransferStatus::Succeeded);
    let to_other = copy(&app, &admin, (&sftp, "arsip/catatan.txt"), (&other, "simpan"), false).await?;
    assert_eq!(to_other.status, TransferStatus::Succeeded);
    let between_drives = copy(&app, &admin, (&drive_from, "arsip"), (&drive_to, ""), false).await?;
    assert_eq!(between_drives.status, TransferStatus::Succeeded);

    Ok(())
}

#[laravel::test]
async fn a_hidden_folder_is_answered_like_a_missing_one(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write(
        "fil",
        &[
            ("arsip/catatan.txt", "umum"),
            ("arsip/rahasia-klien/layer8/layer8-2026.sqlite.gz", "cadangan rahasia"),
            (NAMED_LIKE_A_BACKUP, "cadangan terlupakan"),
        ],
    );
    let (_rclone, _) = servers.fake();
    let office = storage("Kantor", OFFICE, "arsip/rahasia-klien", Access::AllFiles).await?;
    let depot = depot().await?;
    let asker = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;

    for path in ["arsip/rahasia-klien", "arsip/catatan/layer8", "arsip/tidak-ada"] {
        app.get(format!("/backup-destinations/{}/size?path={path}", office.id))
            .acting_as(&asker)
            .await
            .assert_not_found();
        app.get(format!("/backup-destinations/{}/folders?path={path}", office.id))
            .acting_as(&asker)
            .header("accept", "application/json")
            .await
            .assert_not_found();
    }
    ask(&app, &asker, (&office, "arsip/rahasia-klien"), (&depot, "masuk"), false)
        .await
        .assert_invalid_messages(&[("source_path", "Ini sudah tidak ada")]);

    let transfer = copy(&app, &asker, (&office, "arsip"), (&depot, "masuk"), false).await?;
    assert_eq!(transfer.status, TransferStatus::Succeeded);
    assert!(!servers.depot.path().join("masuk/arsip/rahasia-klien").exists());
    assert!(!servers.depot.path().join("masuk/arsip/catatan/layer8").exists());
    assert_eq!(
        servers.read("gudang", "masuk/arsip/catatan.txt").as_deref(),
        Some("umum")
    );

    Ok(())
}

#[laravel::test]
async fn a_file_copy_into_the_root_leaves_unrelated_folders_alone(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    servers.write("gudang", &[("folder-lain/a.txt", "lain")]);
    let (rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let transfer = copy(&app, &admin, (&office, "arsip/catatan.txt"), (&depot, ""), false).await?;
    assert_eq!(transfer.status, TransferStatus::Succeeded);
    rclone.assert_not_ran("rclone lsjson -R --no-mimetype -- gudang:*");
    assert_eq!(servers.read("gudang", "catatan.txt").as_deref(), Some("catatan rapat"));
    assert_eq!(servers.read("gudang", "folder-lain/a.txt").as_deref(), Some("lain"));

    Ok(())
}

#[laravel::test]
async fn copying_a_tree_of_files_lets_rclone_create_their_parent_folders(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    for i in 0..10 {
        servers.write("fil", &[(&format!("arsip/pohon/cabang-{i}/dalam/berkas.txt"), "isi")]);
    }
    let (rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;

    let transfer = copy(&app, &admin, (&office, "arsip/pohon"), (&depot, "masuk"), false).await?;
    assert_eq!(transfer.status, TransferStatus::Succeeded);
    assert_eq!(transfer.files_done, 10);
    rclone.assert_not_ran("rclone mkdir *");

    Ok(())
}

#[laravel::test]
async fn leftover_cleanup_keeps_files_that_rclone_did_not_write(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    let _queue = queue::fake();
    ask(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    let suffix = partial_of(transfer.id, 1);
    let sibling = format!("masuk/lain/2026.pdf.abcd1234{suffix}");
    let bare = format!("masuk/laporan/2026.pdf{suffix}");
    let unrelated = format!("masuk/laporan/dokumen.abcd1234{suffix}");
    let backed_up = format!("masuk/laporan/layer8/2026.pdf.abcd1234{suffix}");
    let own = format!("masuk/laporan/2026.pdf.abcd1234{suffix}");
    let copied = format!("masuk/laporan/bulanan/januari.pdf.abcd1234{suffix}");
    servers.write(
        "fil",
        &[(&format!("arsip/{}", &copied["masuk/".len()..]), "berkas asli")],
    );
    servers.write(
        "gudang",
        &[
            (&sibling, "folder lain"),
            (&bare, "tanpa tanda"),
            (&unrelated, "nama lain"),
            (&backed_up, "cadangan"),
            (&own, "sisa sendiri"),
            (&copied, "sudah ada"),
        ],
    );

    app.job(CopyFiles { transfer }).await.assert_succeeded();

    assert_eq!(servers.read("gudang", &sibling).as_deref(), Some("folder lain"));
    assert_eq!(servers.read("gudang", &bare).as_deref(), Some("tanpa tanda"));
    assert_eq!(servers.read("gudang", &unrelated).as_deref(), Some("nama lain"));
    assert_eq!(servers.read("gudang", &backed_up).as_deref(), Some("cadangan"));
    assert_eq!(servers.read("gudang", &copied).as_deref(), Some("sudah ada"));
    assert_eq!(servers.read("gudang", &own), None);

    Ok(())
}

#[laravel::test]
async fn copy_history_and_retry_follow_the_person_who_asks(app: Application) -> laravel::Result<()> {
    let servers = Servers::new();
    let (_rclone, _) = servers.fake();
    let (office, mut depot) = (office().await?, depot().await?);
    let admin = User::factory().create().await?;
    let editor = given(Role::Editor, &[(&depot, StorageAbility::Manage)]).await?;
    copy(&app, &admin, (&office, "arsip/laporan"), (&depot, "masuk"), false).await?;

    let change = Change::query()
        .filter(Change::action.eq(ChangeAction::Copy))
        .first()
        .await?
        .unwrap();
    let admin_clearance = Clearance::of(&admin).await?;
    let graph = Graph::load_for(&admin_clearance).await?;
    let told = graph.told(change, &HashMap::new(), &admin_clearance);
    assert!(told.summary.contains("laporan dari Kantor"), "{}", told.summary);

    update!(depot { name: "Gudang Baru" }).await?;
    let page = app.get("/changes?kind=storage").acting_as(&editor).await;
    let changes = page.assert_inertia().prop("changes").cloned().unwrap_or_default();
    assert_eq!(changes["data"][0]["summary"], "Sebuah berkas disalin di Gudang Baru.");
    assert_eq!(changes["data"][0]["subject_name"], "Gudang Baru");

    let mut demoted = given(
        Role::Editor,
        &[(&office, StorageAbility::View), (&depot, StorageAbility::Manage)],
    )
    .await?;
    let _queue = queue::fake();
    ask(&app, &demoted, (&office, "arsip/catatan.txt"), (&depot, "masuk"), false)
        .await
        .assert_valid(&[]);
    let transfer = latest().await?;
    assert_eq!(shown(&app, &demoted, &depot).await["transfers"][0]["may_cancel"], true);
    update!(demoted { role: Role::Viewer }).await?;
    let seen = shown(&app, &demoted, &depot).await;
    assert_eq!(seen["transfers"][0]["may_cancel"], false);
    app.delete(format!("/storage-transfers/{}", transfer.id))
        .acting_as(&demoted)
        .await
        .assert_forbidden();

    app.delete(format!("/storage-transfers/{}", transfer.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    let seen = shown(&app, &demoted, &depot).await;
    assert_eq!(seen["transfers"][0]["may_retry"], false);
    app.post(format!("/storage-transfers/{}/retry", transfer.id))
        .acting_as(&demoted)
        .await
        .assert_forbidden();

    Ok(())
}
