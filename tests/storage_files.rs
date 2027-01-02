//! The file manager of a storage. Most tests fake `rclone` with a folder of this computer, and those that
//! stream a file through it run a script in its place.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use app::models::{
    Access, Backup, BackupCopy, BackupDestination, BackupFile, BackupFiles, BackupKey, BackupPlace, BackupPlan,
    BackupSource, BackupStatus, Change, ChangeAction, ComputeCategory, ComputeNode, CryptKey, DataStore,
    DestinationKind, Engine, Frequency, Role, SelfBackup, SelfBackupPlan, StorageAbility, StoragePermission,
    SubjectType, User,
};
use app::sources::Place;
use laravel::crypt;
use laravel::db::{self, col};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = "[fil]\ntype = sftp\nhost = files.example\nuser = layer8\n";

const BACKUP: &str = "arsip/layer8/layer8-2026.sqlite.gz";

/// What Layer8 names a backup of its own, and of a database of the server Web 1.
const OWN_BACKUP: &str = "cadangan/layer8/layer8-20261227T020000Z-0123456789ab-k3x9q2.sqlite.gz";

const DUMP: &str = "cadangan/web-1/toko/toko-2026-12-27-020000.dump";

/// What someone besides the admins reads of a storage that fails, whatever it answered.
const OUT_OF_REACH: &str = "Penyimpanan ini sedang tidak bisa dihubungi. Minta admin memeriksanya.";

/// A server with the files of an office in `arsip`, which is also where Layer8 keeps its backups.
fn office() -> TempDir {
    let folder = TempDir::new().expect("a folder for the server");

    for (path, contents) in [
        ("arsip/laporan/2026.pdf", "laporan tahunan"),
        ("arsip/catatan.txt", "catatan rapat"),
        (BACKUP, "cadangan"),
    ] {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder")).expect("the folder can be made");
        fs::write(path, contents).expect("the file can be written");
    }

    folder
}

/// Answers like `rclone` for a server that keeps its files in this folder.
fn server(folder: &Path) -> ProcessFake {
    let folder = folder.to_owned();

    process::fake()
        .with("rclone *", move |process: &Invocation| rclone(&folder, process))
        .prevent_stray_processes()
}

fn rclone(folder: &Path, process: &Invocation) -> FakeResult {
    let arguments: Vec<String> = process
        .arguments()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let local = |target: &str| folder.join(target.strip_prefix("fil:").expect("a path at the server"));
    let missing = || {
        process::result()
            .exit_code(3)
            .error_output("ERROR : directory not found")
    };
    let done = |result: std::io::Result<()>| result.map_or_else(|_| missing(), |()| process::result());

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
            let target = local(target);

            // At the level that Layer8 logs at, `rclone` says that nothing is there only by its exit code...
            match target.exists() {
                true => process::result().output(told(target.parent().unwrap_or(folder), &target).to_string()),
                false => process::result().exit_code(3),
            }
        }
        ["deletefile", "--", target] => done(fs::remove_file(local(target))),
        ["purge", "--", target] => done(fs::remove_dir_all(local(target))),
        ["rmdir", "--", target] => done(fs::remove_dir(local(target))),
        _ => panic!("unexpected: {}", process.command()),
    }
}

/// What `rclone lsjson` tells of what is in a folder, and below it when `deep`.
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

fn told(folder: &Path, path: &Path) -> Value {
    let names: Vec<String> = path
        .strip_prefix(folder)
        .expect("it's in the folder")
        .components()
        .map(|name| name.as_os_str().to_string_lossy().into_owned())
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

/// Entries as `rclone` writes them while it looks deeper: one a line, with a comma after all but the last.
fn as_lines(entries: &[Value]) -> String {
    let lines: Vec<String> = entries.iter().map(Value::to_string).collect();

    format!("[\n{}\n]\n", lines.join(",\n"))
}

async fn storage(name: &str, access: Access) -> laravel::Result<BackupDestination> {
    storage_with(name, access, CONFIG).await
}

async fn storage_with(name: &str, access: Access, config: &str) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind: DestinationKind::Sftp,
        config: crypt::encrypt_string(config)?,
        folder: "arsip",
        access,
        checked_at: laravel::now().timestamp(),
    })
    .await
}

/// Someone who isn't an admin, with a storage that an admin gave them.
async fn given(storage: &BackupDestination, role: Role, ability: StorageAbility) -> laravel::Result<User> {
    let mut user = User::factory().create().await?;
    update!(user { role }).await?;
    create!(StoragePermission {
        user_id: user.id,
        backup_destination_id: storage.id,
        ability,
    })
    .await?;

    Ok(user)
}

fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn folder_at(storage: &BackupDestination, path: &str) -> String {
    format!("/backup-destinations/{}?path={}", storage.id, encoded(path))
}

fn file_at(storage: &BackupDestination, path: &str) -> String {
    format!("/backup-destinations/{}/files?path={}", storage.id, encoded(path))
}

/// What the page of a storage lists, once it was fetched after the page.
async fn listing(app: &Application, user: &User, page: &str) -> Value {
    let page = app.get(page).acting_as(user).await.assert_inertia();
    let loaded = page.load_deferred_props().await;

    loaded.prop("listing").cloned().unwrap_or_default()
}

fn names(listing: &Value) -> Vec<String> {
    listing["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn storage_names(storages: &[Value]) -> Vec<&str> {
    storages
        .iter()
        .map(|storage| storage["name"].as_str().unwrap_or_default())
        .collect()
}

#[laravel::test]
async fn someone_only_finds_the_storages_given_to_them(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let warehouse = storage("Gudang", Access::AllFiles).await?;
    let editor = given(&office, Role::Editor, StorageAbility::View).await?;

    app.get("/backup-destinations")
        .acting_as(&editor)
        .await
        .assert_inertia()
        .component("Storages/Index")
        .satisfies("storages", |storages: Vec<Value>| {
            storage_names(&storages) == ["Kantor"]
        });
    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .satisfies("storages", |storages: Vec<Value>| {
            storage_names(&storages) == ["Gudang", "Kantor"]
        });

    let listed = listing(&app, &editor, &folder_at(&office, "arsip")).await;
    assert_eq!(names(&listed), ["laporan", "catatan.txt"]);
    let listed = listing(&app, &admin, &folder_at(&office, "arsip")).await;
    assert_eq!(names(&listed), ["laporan", "layer8", "catatan.txt"]);
    assert_eq!(listed["entries"][1]["is_backup"], true);

    app.get(folder_at(&warehouse, "arsip"))
        .acting_as(&editor)
        .await
        .assert_not_found();
    app.get(file_at(&warehouse, "arsip/catatan.txt"))
        .acting_as(&editor)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_storage_for_backups_only_shows_no_files(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let admin = User::factory().create().await?;
    let backups_only = storage("Kantor", Access::BackupsOnly).await?;
    let mut unchecked = storage("Gudang", Access::AllFiles).await?;
    update!(unchecked { checked_at: None }).await?;
    let mut managers = Vec::new();
    for storage in [&backups_only, &unchecked] {
        managers.push(given(storage, Role::Editor, StorageAbility::Manage).await?);
    }

    for (storage, manager) in [&backups_only, &unchecked].into_iter().zip(&managers) {
        for user in [&admin, manager] {
            let page = app
                .get(folder_at(storage, "arsip"))
                .acting_as(user)
                .await
                .assert_inertia();
            page.equals("storage.may_browse", false);
            page.load_deferred_props().await.equals("listing", Value::Null);

            app.get(file_at(storage, "arsip/catatan.txt"))
                .acting_as(user)
                .await
                .assert_not_found();
            app.delete(file_at(storage, "arsip/catatan.txt"))
                .acting_as(user)
                .await
                .assert_not_found();
            app.post(file_at(storage, "arsip/baru.txt"))
                .acting_as(user)
                .body("isi")
                .await
                .assert_not_found();
        }
    }
    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn whoever_may_only_look_changes_nothing(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let looking = given(&office, Role::Editor, StorageAbility::View).await?;
    let viewer = given(&office, Role::Viewer, StorageAbility::Manage).await?;

    for user in [&looking, &viewer] {
        assert_eq!(
            names(&listing(&app, user, &folder_at(&office, "arsip")).await),
            ["laporan", "catatan.txt"]
        );
        let deleted = app.delete(file_at(&office, "arsip/catatan.txt")).acting_as(user).await;
        let uploaded = app
            .post(file_at(&office, "arsip/baru.txt"))
            .acting_as(user)
            .body("isi")
            .await;

        assert!([403, 404].contains(&deleted.status().as_u16()), "{}", deleted.status());
        assert!(
            [403, 404].contains(&uploaded.status().as_u16()),
            "{}",
            uploaded.status()
        );
    }
    assert!(folder.path().join("arsip/catatan.txt").is_file());
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_path_never_leads_out_of_the_storage(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;

    for path in [
        "..",
        "arsip/..",
        "arsip/../..",
        "./arsip",
        "arsip//catatan.txt",
        "/arsip",
        "arsip/",
        "arsip\\..\\..",
        "arsip/\u{7}catatan",
        "arsip/catatan\n.txt",
    ] {
        app.get(folder_at(&office, path))
            .acting_as(&admin)
            .await
            .assert_not_found();
        app.get(file_at(&office, path))
            .acting_as(&admin)
            .await
            .assert_not_found();
        app.delete(file_at(&office, path))
            .acting_as(&admin)
            .await
            .assert_not_found();
        app.post(file_at(&office, path))
            .acting_as(&admin)
            .header("accept", "application/json")
            .body("isi")
            .await
            .assert_invalid_messages(&[("path", "Nama ini tidak bisa dipakai")]);
    }
    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn backups_are_shown_to_admins_only_and_changed_by_nobody(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

    let listed = listing(&app, &admin, &folder_at(&office, "arsip/layer8")).await;
    assert_eq!(names(&listed), ["layer8-2026.sqlite.gz"]);
    assert_eq!(listed["entries"][0]["is_backup"], true);
    for path in ["arsip/layer8", BACKUP, "arsip/layer8/baru.txt"] {
        app.delete(file_at(&office, path))
            .acting_as(&admin)
            .header("accept", "application/json")
            .await
            .assert_invalid_messages(&[("path", "Di sini tersimpan backup")]);
    }
    app.post(file_at(&office, "arsip/layer8/baru.txt"))
        .acting_as(&admin)
        .header("accept", "application/json")
        .body("isi")
        .await
        .assert_invalid_messages(&[("path", "Di sini tersimpan backup")]);

    for path in ["arsip/layer8", "arsip/LAYER8", "Arsip/Layer8"] {
        let listed = listing(&app, &manager, &folder_at(&office, path)).await;
        assert_eq!(
            listed,
            json!({ "entries": [], "total": 0, "page": 1, "pages": 1, "may_upload": false })
        );
    }
    let search = |words: &str| format!("/backup-destinations/{}?search={words}", office.id);
    assert_eq!(names(&listing(&app, &manager, &search("2026")).await), ["2026.pdf"]);
    assert_eq!(
        names(&listing(&app, &manager, &search("layer8")).await),
        Vec::<String>::new()
    );
    assert_eq!(names(&listing(&app, &admin, &search("2026")).await).len(), 2);

    app.get(file_at(&office, BACKUP))
        .acting_as(&manager)
        .await
        .assert_not_found();
    for path in ["arsip/layer8", BACKUP] {
        app.delete(file_at(&office, path))
            .acting_as(&manager)
            .header("accept", "application/json")
            .await
            .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    }
    app.post(file_at(&office, "arsip/layer8/baru.txt"))
        .acting_as(&manager)
        .header("accept", "application/json")
        .body("isi")
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);

    assert_eq!(fs::read_to_string(folder.path().join(BACKUP))?, "cadangan");
    assert!(!folder.path().join("arsip/layer8/baru.txt").exists());

    Ok(())
}

#[laravel::test]
async fn the_folders_of_backed_up_servers_are_backups_too(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let server = create!(ComputeNode {
        name: "Web 1",
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "db-toko",
        kind: "postgresql"
    })
    .await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: office.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let kept = folder.path().join("arsip/web-1/db-toko/toko.sql.gz");
    fs::create_dir_all(kept.parent().expect("a file is in a folder"))?;
    fs::write(&kept, "cadangan toko")?;

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "arsip")).await),
        ["laporan", "catatan.txt"]
    );
    app.delete(file_at(&office, "arsip/web-1"))
        .acting_as(&manager)
        .header("accept", "application/json")
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    assert!(kept.is_file());

    Ok(())
}

#[laravel::test]
async fn second_copies_stay_hidden_at_the_storage_that_keeps_them(app: Application) -> laravel::Result<()> {
    let folder = office();
    let copied = "arsip/kedua/web-1/toko/toko-2026-12-27-020000.dump.bin";
    for (path, contents) in [(copied, "salinan terenkripsi"), ("arsip/kedua/catatan.txt", "catatan")] {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, contents)?;
    }
    let _rclone = server(folder.path());
    let first = with_backups_of_web_1(folder.path()).await?;
    let second = create!(BackupDestination {
        name: "Kedua",
        kind: DestinationKind::Sftp,
        config: crypt::encrypt_string(CONFIG)?,
        folder: "arsip/kedua",
        access: Access::BackupsOnly,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let mut plan = BackupPlan::query().first_or_fail().await?;
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        files: BackupFiles(vec![BackupFile::Dump {
            database: "toko".to_owned(),
            path: "web-1/toko/toko-2026-12-27-020000.dump".to_owned(),
            size: 13,
        }]),
        started_at: laravel::now().timestamp(),
    })
    .await?;
    let hidden_at_second = async || {
        assert_eq!(
            names(&listing(&app, &manager, &folder_at(&office, "arsip/kedua")).await),
            ["catatan.txt"]
        );
        app.get(file_at(&office, copied))
            .acting_as(&manager)
            .await
            .assert_not_found();
        delete_at(&app, &manager, file_at(&office, "arsip/kedua/web-1"))
            .await
            .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    };

    // While the plan copies there, and after it stopped while its copy stays...
    update!(plan {
        copy_destination_id: Some(second.id)
    })
    .await?;
    hidden_at_second().await;
    BackupCopy::of_backup(&backup, second.id).await?;
    update!(plan {
        copy_destination_id: None
    })
    .await?;
    hidden_at_second().await;

    assert_eq!(fs::read_to_string(folder.path().join(copied))?, "salinan terenkripsi");
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn archives_of_files_are_found_by_admins_only_with_their_parts_and_copies(
    app: Application,
) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let second = create!(BackupDestination {
        name: "Kedua",
        kind: DestinationKind::Sftp,
        config: crypt::encrypt_string(CONFIG)?,
        folder: "arsip/kedua",
        access: Access::BackupsOnly,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "/srv/app (vps-1)",
        kind: "files"
    })
    .await?;
    let source = BackupSource::Paths {
        paths: vec!["/srv/app".to_owned()],
        leave_out: Vec::new(),
    };
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: office.id,
        copy_destination_id: second.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let archives = format!("vps-1/srv-app-vps-1-{}", store.id);
    let kept = format!("{archives}/srv-app-vps-1-2026-12-27-020000.tar.gz");
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: office.id,
        status: BackupStatus::Succeeded,
        files: BackupFiles(vec![BackupFile::Archive {
            path: kept.clone(),
            size: 6,
            entries: 3,
            remark: None,
        }]),
        started_at: laravel::now().timestamp(),
    })
    .await?;
    BackupCopy::of_backup(&backup, second.id).await?;
    let archive = format!("arsip/{kept}");
    let on_its_way = format!("{archive}.partial");
    let copied = format!("arsip/kedua/{kept}.bin");
    // Of a plan that went before Layer8 remembered where it kept its backups, which only their names tell...
    let forgotten = "arsip/lama/srv-app-vps-1-7/srv-app-vps-1-2026-12-20-020000.tar.gz";
    let forgotten_on_its_way = format!("{forgotten}.partial");
    let hidden: [&str; 5] = [&archive, &on_its_way, &copied, forgotten, &forgotten_on_its_way];
    for path in hidden
        .into_iter()
        .chain(["arsip/kedua/catatan.txt", "arsip/lama/srv-app-vps-1-7/catatan.tar.gz"])
    {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, "arsip!")?;
    }

    for (path, shown) in [
        ("arsip/vps-1", &[][..]),
        (format!("arsip/{archives}").as_str(), &[]),
        ("arsip/kedua", &["catatan.txt"]),
        ("arsip/lama/srv-app-vps-1-7", &["catatan.tar.gz"]),
    ] {
        assert_eq!(
            names(&listing(&app, &manager, &folder_at(&office, path)).await),
            shown,
            "{path}"
        );
    }
    let search = format!("/backup-destinations/{}?search=tar.gz", office.id);
    assert_eq!(names(&listing(&app, &manager, &search).await), ["catatan.tar.gz"]);
    assert_eq!(names(&listing(&app, &admin, &search).await).len(), hidden.len() + 1);
    for path in hidden {
        app.get(file_at(&office, path))
            .acting_as(&manager)
            .await
            .assert_not_found();
        upload_at(&app, &manager, file_at(&office, path))
            .await
            .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
        delete_at(&app, &manager, file_at(&office, path))
            .await
            .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
        assert_eq!(fs::read_to_string(folder.path().join(path))?, "arsip!");
    }
    delete_at(&app, &manager, file_at(&office, "arsip/vps-1"))
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn the_backups_of_another_storage_on_the_same_login_are_backups_too(app: Application) -> laravel::Result<()> {
    let folder = office();
    let kept = folder.path().join("cadangan/layer8/layer8-2026.sqlite.gz");
    fs::create_dir_all(kept.parent().expect("a file is in a folder"))?;
    fs::write(&kept, "cadangan lain")?;
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    create!(BackupDestination {
        name: "Cadangan",
        kind: DestinationKind::Sftp,
        config: crypt::encrypt_string(CONFIG)?,
        folder: "cadangan",
        access: Access::BackupsOnly,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let admin = User::factory().create().await?;

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "")).await),
        ["arsip"]
    );
    assert_eq!(
        names(&listing(&app, &admin, &folder_at(&office, "cadangan")).await),
        ["layer8"]
    );
    let searched = listing(&app, &manager, &format!("{}&search=layer8", folder_at(&office, ""))).await;
    assert_eq!(names(&searched), Vec::<String>::new());
    app.get(file_at(&office, "cadangan/layer8/layer8-2026.sqlite.gz"))
        .acting_as(&manager)
        .await
        .assert_not_found();
    app.delete(file_at(&office, "cadangan"))
        .acting_as(&admin)
        .header("accept", "application/json")
        .await
        .assert_invalid_messages(&[("path", "Di sini tersimpan backup")]);
    assert!(kept.is_file());

    Ok(())
}

#[laravel::test]
async fn what_others_read_is_the_same_whatever_the_backups_hold(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let mut warehouse = storage("Gudang", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let mut pages: Vec<String> = ["", "arsip", "arsip/layer8", "arsip/web-1"]
        .into_iter()
        .map(|path| folder_at(&office, path))
        .collect();
    pages.extend(
        ["a", "2026", "layer8", "toko"].map(|words| format!("/backup-destinations/{}?search={words}", office.id)),
    );
    let read = async || -> Vec<String> {
        let mut read = Vec::new();
        for page in &pages {
            read.push(listing(&app, &manager, page).await.to_string());
        }
        let index = app
            .get("/backup-destinations")
            .acting_as(&manager)
            .await
            .assert_inertia();
        read.push(index.prop("storages").cloned().unwrap_or_default().to_string());

        read
    };
    let before = read().await;

    fs::write(folder.path().join(BACKUP), "cadangan yang jauh lebih besar")?;
    for path in [
        "arsip/layer8/layer8-2027.sqlite.gz",
        "arsip/layer8/lama/toko.tar",
        "arsip/web-1/toko/toko.sql.gz",
    ] {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, "cadangan lain")?;
    }
    let server = create!(ComputeNode {
        name: "Web 1",
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "toko",
        kind: "postgresql"
    })
    .await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: office.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    update!(warehouse {
        name: "Gudang rahasia",
        folder: "rahasia",
        access: Access::BackupsOnly
    })
    .await?;

    assert_eq!(read().await, before);

    Ok(())
}

#[laravel::test]
async fn deleting_a_folder_keeps_the_backups_in_it(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "")).await),
        ["arsip"]
    );
    app.delete(file_at(&office, "arsip"))
        .acting_as(&manager)
        .await
        .assert_redirect();

    assert_eq!(fs::read_to_string(folder.path().join(BACKUP))?, "cadangan");
    assert!(!folder.path().join("arsip/catatan.txt").exists());
    assert!(!folder.path().join("arsip/laporan").exists());
    // What is left only holds backups, which aren't there for them...
    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "")).await),
        Vec::<String>::new()
    );
    let listed = listing(&app, &admin, &folder_at(&office, "")).await;
    assert_eq!(names(&listed), ["arsip"]);
    assert_eq!(listed["entries"][0]["holds_backups"], true);

    Ok(())
}

#[laravel::test]
async fn what_is_changed_in_a_storage_is_written_down_by_name(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let mut manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    update!(manager {
        sees_all_clients: false
    })
    .await?;

    app.delete(file_at(&office, "arsip/catatan.txt"))
        .acting_as(&manager)
        .await
        .assert_redirect();
    app.delete(file_at(&office, "arsip/laporan"))
        .acting_as(&manager)
        .await
        .assert_redirect();

    let changes = Change::query().order_by(Change::id).get().await?;
    let told: Vec<_> = changes
        .iter()
        .map(|change| {
            (
                change.subject_type,
                change.subject_id,
                change.action,
                change.summary.as_str(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                Some(SubjectType::Storage),
                Some(office.id),
                ChangeAction::Delete,
                "arsip/catatan.txt dihapus dari Kantor."
            ),
            (
                Some(SubjectType::Storage),
                Some(office.id),
                ChangeAction::Delete,
                "Folder arsip/laporan dihapus dari Kantor."
            ),
        ]
    );
    assert!(changes.iter().all(|change| change.changed_by == manager.name));

    app.get("/changes?kind=storage")
        .acting_as(&manager)
        .await
        .assert_see("Sebuah berkas atau folder dihapus dari Kantor.")
        .assert_dont_see("arsip/catatan.txt");

    Ok(())
}

#[laravel::test]
async fn giving_a_storage_and_taking_it_away_is_written_down_at_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let editor = User::factory().editor().create().await?;
    let person = format!("/users/{}", editor.id);
    let access = format!("{person}/access");
    let giving = |abilities: &[&str]| {
        let storages: Vec<_> = abilities
            .iter()
            .map(|ability| json!({ "id": office.id, "ability": ability }))
            .collect();
        json!({ "sees_all_clients": true, "storages": storages })
    };
    let role = |role: &str| json!({ "role": role });

    for (path, body) in [
        (&access, giving(&["view"])),
        (&access, giving(&["view"])),
        (&access, giving(&["manage"])),
        (&person, role("viewer")),
        (&person, role("editor")),
        (&person, role("admin")),
        (&person, role("editor")),
        (&access, giving(&["view"])),
        (&access, giving(&[])),
        (&access, giving(&["view"])),
    ] {
        app.put(path).acting_as(&admin).json(body).await.assert_redirect();
    }
    app.delete(&person).acting_as(&admin).await.assert_redirect();

    let told: Vec<_> = Change::query()
        .order_by(Change::id)
        .get()
        .await?
        .into_iter()
        .filter(|change| change.subject_type == Some(SubjectType::Storage))
        .map(|change| (change.subject_id, change.action, change.summary, change.changed_by))
        .collect();
    let name = &editor.name;
    let at_office = |action, summary: String| (Some(office.id), action, summary, admin.name.clone());
    assert_eq!(
        told,
        [
            at_office(ChangeAction::Grant, format!("{name} boleh melihat isi Kantor.")),
            at_office(ChangeAction::Grant, format!("{name} boleh mengelola isi Kantor.")),
            at_office(ChangeAction::Grant, format!("{name} boleh melihat isi Kantor.")),
            at_office(ChangeAction::Grant, format!("{name} boleh mengelola isi Kantor.")),
            at_office(ChangeAction::Revoke, format!("{name} tidak bisa membuka Kantor lagi.")),
            at_office(ChangeAction::Grant, format!("{name} boleh melihat isi Kantor.")),
            at_office(ChangeAction::Revoke, format!("{name} tidak bisa membuka Kantor lagi.")),
            at_office(ChangeAction::Grant, format!("{name} boleh melihat isi Kantor.")),
            at_office(ChangeAction::Revoke, format!("{name} tidak bisa membuka Kantor lagi.")),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_storage_is_given_and_taken_on_its_own_page(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let warehouse = storage("Gudang", Access::AllFiles).await?;
    let editor = User::factory().editor().create().await?;
    let viewer = User::factory().viewer().create().await?;
    app.put(format!("/users/{}/access", editor.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": true, "storages": [{ "id": warehouse.id, "ability": "view" }] }))
        .await
        .assert_redirect();
    let page = format!("/backup-destinations/{}", office.id);
    let access = format!("{page}/access");
    let give = async |user: &User, who: &User, ability: Value| {
        app.put(&access)
            .acting_as(user)
            .header("accept", "application/json")
            .json(json!({ "user_id": who.id, "ability": ability }))
            .await
    };
    let people = async || -> Vec<(u64, Value)> {
        let shown = app.get(&page).acting_as(&admin).await.assert_inertia();
        let mut people: Vec<_> = shown
            .prop("people")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|person| (person["id"].as_u64().unwrap_or_default(), person["ability"].clone()))
            .collect();
        people.sort_by_key(|(id, _)| *id);

        people
    };

    assert_eq!(people().await, [(editor.id, Value::Null), (viewer.id, Value::Null)]);
    give(&admin, &editor, json!("manage")).await.assert_valid(&[]);
    give(&admin, &viewer, json!("view")).await.assert_valid(&[]);
    assert_eq!(
        people().await,
        [(editor.id, json!("manage")), (viewer.id, json!("view"))]
    );

    give(&admin, &viewer, json!("manage"))
        .await
        .assert_invalid_messages(&[("ability", "Peran Hanya melihat hanya bisa diberi akses Lihat.")]);
    give(&admin, &admin, json!("view"))
        .await
        .assert_invalid_messages(&[("ability", "adalah admin")]);
    give(&editor, &editor, json!("manage")).await.assert_forbidden();
    give(&admin, &editor, Value::Null).await.assert_valid(&[]);

    let mut given: Vec<_> = StoragePermission::query()
        .get()
        .await?
        .into_iter()
        .map(|permission| (permission.user_id, permission.backup_destination_id, permission.ability))
        .collect();
    given.sort();
    assert_eq!(
        given,
        [
            (editor.id, warehouse.id, StorageAbility::View),
            (viewer.id, office.id, StorageAbility::View)
        ]
    );
    let told: Vec<_> = Change::query()
        .order_by(Change::id)
        .get()
        .await?
        .into_iter()
        .filter(|change| change.subject_id == Some(office.id))
        .map(|change| (change.action, change.summary, change.changed_by))
        .collect();
    let by_admin = |action, summary: String| (action, summary, admin.name.clone());
    assert_eq!(
        told,
        [
            by_admin(
                ChangeAction::Grant,
                format!("{} boleh mengelola isi Kantor.", editor.name)
            ),
            by_admin(
                ChangeAction::Grant,
                format!("{} boleh melihat isi Kantor.", viewer.name)
            ),
            by_admin(
                ChangeAction::Revoke,
                format!("{} tidak bisa membuka Kantor lagi.", editor.name)
            ),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn an_odd_name_reaches_rclone_as_one_name(app: Application) -> laravel::Result<()> {
    const ODD: &str = "-r \"kutip\" 'satu' a:b *.txt 😀";
    let entry = json!({ "Path": ODD, "Name": ODD, "Size": 3, "IsDir": false });
    let processes = process::fake()
        .with("rclone *", move |process: &Invocation| {
            let arguments: Vec<String> = process
                .arguments()
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();

            match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["lsjson", "--no-mimetype", "--", "fil:arsip"] => process::result().output(json!([entry]).to_string()),
                ["lsjson", "--stat", "--no-mimetype", "--", _] => process::result().output(entry.to_string()),
                ["deletefile", "--", _] => process::result(),
                _ => panic!("unexpected: {}", process.command()),
            }
        })
        .prevent_stray_processes();
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let path = format!("arsip/{ODD}");

    let listed = listing(&app, &admin, &folder_at(&office, "arsip")).await;
    assert_eq!(names(&listed), [ODD]);
    assert_eq!(listed["entries"][0]["path"], path);
    app.delete(file_at(&office, &path))
        .acting_as(&admin)
        .await
        .assert_redirect();

    let target = format!("fil:{path}");
    processes.assert_ran_where(|process| process.arguments() == ["deletefile", "--", target.as_str()]);

    Ok(())
}

#[laravel::test]
async fn a_folder_of_ten_thousand_files_is_shown_a_page_at_a_time(app: Application) -> laravel::Result<()> {
    let files: Vec<Value> = (1..=10_050)
        .map(|number| {
            let name = format!("berkas-{number:05}.txt");
            json!({ "Path": name, "Name": name, "Size": 1, "IsDir": false })
        })
        .collect();
    let _rclone = process::fake()
        .with("rclone lsjson *", process::result().output(json!(files).to_string()))
        .prevent_stray_processes();
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let page = |query: &str| format!("/backup-destinations/{}?path=arsip&{query}", office.id);

    let second = listing(&app, &admin, &page("page=2")).await;
    assert_eq!(
        (&second["total"], &second["page"], &second["pages"]),
        (&json!(10_050), &json!(2), &json!(51))
    );
    assert_eq!(names(&second).len(), 200);
    assert_eq!(names(&second)[0], "berkas-00201.txt");

    let beyond = listing(&app, &admin, &page("page=99")).await;
    assert_eq!((&beyond["page"], names(&beyond).len()), (&json!(51), 50));

    let filtered = listing(&app, &admin, &page("filter=BERKAS-0044")).await;
    assert_eq!(filtered["total"], 10);
    assert_eq!(names(&filtered)[0], "berkas-00440.txt");

    Ok(())
}

#[laravel::test]
async fn a_search_says_when_it_stopped_before_looking_everywhere(app: Application) -> laravel::Result<()> {
    let found: Vec<Value> = (1..=250)
        .map(|number| {
            let name = format!("cocok-{number:03}.txt");
            json!({ "Path": format!("bagian-{}/{name}", number % 7), "Name": name, "Size": 1, "IsDir": false })
        })
        .collect();
    let _rclone = process::fake()
        .with(
            "rclone lsjson -R *",
            process::sequence([
                process::result().output(as_lines(&found)),
                process::result().output(as_lines(&found[..3])).timed_out(),
                process::result().output(as_lines(&found[..3])),
            ]),
        )
        .prevent_stray_processes();
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let search = format!("/backup-destinations/{}?path=arsip&search=cocok", office.id);

    let many = listing(&app, &admin, &search).await;
    assert_eq!((names(&many).len(), &many["is_complete"]), (200, &json!(false)));
    let slow = listing(&app, &admin, &search).await;
    assert_eq!((names(&slow).len(), &slow["is_complete"]), (3, &json!(false)));
    let whole = listing(&app, &admin, &search).await;
    assert_eq!((names(&whole).len(), &whole["is_complete"]), (3, &json!(true)));
    assert_eq!(whole["entries"][0]["path"], "arsip/bagian-1/cocok-001.txt");

    Ok(())
}

#[laravel::test]
async fn the_computer_that_layer8_runs_on_is_never_looked_through(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let admin = User::factory().create().await?;

    for (number, config) in [
        "[di-sini]\ntype = local\n",
        "[pintas]\ntype = alias\nremote = /etc\n",
        "[sandi]\ntype = crypt\nremote = :local:/srv\n",
        "[gabungan]\ntype = union\nupstreams = fil:arsip C:\\Users\n",
    ]
    .into_iter()
    .enumerate()
    {
        let here = storage_with(&format!("Lokal {number}"), Access::AllFiles, config).await?;
        let listed = listing(&app, &admin, &folder_at(&here, "")).await;

        assert_eq!(
            listed["failure"], "File di komputer tempat Layer8 berjalan tidak ditampilkan di sini.",
            "{config}"
        );
    }
    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn what_s3_calls_a_folder_is_one_only_when_something_is_in_it(app: Application) -> laravel::Result<()> {
    let processes = process::fake()
        .with("rclone *", |process: &Invocation| {
            let arguments: Vec<String> = process
                .arguments()
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let nameless = json!({ "Path": "", "Name": "", "Size": -1, "IsDir": true });
            let invoice = json!({ "Path": "faktur.pdf", "Name": "faktur.pdf", "Size": 6, "IsDir": false });

            match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["lsjson", "--stat", ..] => process::result().output(nameless.to_string()),
                ["lsjson", "--no-mimetype", "--", "fil:arsip/2025"] => {
                    process::result().output(json!([invoice]).to_string())
                }
                ["lsjson", "-R", "--no-mimetype", "--", "fil:arsip/2025"] => {
                    process::result().output(as_lines(&[invoice]))
                }
                ["lsjson", "--no-mimetype", "--", _] => process::result().output("[]"),
                ["purge", "--", "fil:arsip/2025"] => process::result(),
                _ => panic!("unexpected: {}", process.command()),
            }
        })
        .prevent_stray_processes();
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

    app.get(file_at(&office, "arsip/kontrak.pdf"))
        .acting_as(&manager)
        .await
        .assert_not_found();
    app.delete(file_at(&office, "arsip/kontrak.pdf"))
        .acting_as(&manager)
        .header("accept", "application/json")
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    app.delete(file_at(&office, "arsip/2025"))
        .acting_as(&manager)
        .await
        .assert_redirect();

    processes.assert_ran_where(|process| process.arguments() == ["purge", "--", "fil:arsip/2025"]);
    let told: Vec<_> = Change::query()
        .get()
        .await?
        .into_iter()
        .map(|change| change.summary)
        .collect();
    assert_eq!(told, ["Folder arsip/2025 dihapus dari Kantor."]);

    Ok(())
}

/// A second storage on the server of the office, where Layer8 keeps its own backups and those of a server.
async fn with_backups_of_web_1(folder: &Path) -> laravel::Result<BackupDestination> {
    for (path, contents) in [(OWN_BACKUP, "cadangan layer8"), (DUMP, "cadangan toko")] {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, contents)?;
    }
    let backups = create!(BackupDestination {
        name: "Cadangan",
        kind: DestinationKind::Sftp,
        config: crypt::encrypt_string(CONFIG)?,
        folder: "cadangan",
        access: Access::BackupsOnly,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    plan_of_web_1(&backups).await?;
    // The backup of Layer8 failed after its file got a name, and the file stays until it's too old...
    create!(SelfBackup {
        backup_destination_id: backups.id,
        status: BackupStatus::Failed,
        path: OWN_BACKUP.strip_prefix("cadangan/"),
        key_fingerprint: "0123456789ab",
        failure: "The connection was lost.",
        started_at: laravel::now().timestamp(),
    })
    .await?;

    Ok(backups)
}

async fn plan_of_web_1(storage: &BackupDestination) -> laravel::Result<BackupPlan> {
    let server = create!(ComputeNode {
        name: "Web 1",
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "toko",
        kind: "postgresql"
    })
    .await?;

    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: storage.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await
}

async fn upload_at(app: &Application, user: &User, url: String) -> TestResponse {
    app.post(url)
        .acting_as(user)
        .header("accept", "application/json")
        .body("palsu")
        .await
}

async fn delete_at(app: &Application, user: &User, url: String) -> TestResponse {
    app.delete(url)
        .acting_as(user)
        .header("accept", "application/json")
        .await
}

#[laravel::test]
async fn the_backups_of_a_storage_stay_hidden_however_another_one_reaches_them(
    app: Application,
) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    with_backups_of_web_1(folder.path()).await?;
    let spellings = [
        (
            DestinationKind::Sftp,
            "[fil]\ntype = sftp\nhost = FILES.example\nport = 22\nuser = layer8\n",
        ),
        (DestinationKind::Other, CONFIG),
        (
            DestinationKind::Other,
            "[fil]\ntype = alias\nremote = server:\n\n[server]\ntype = sftp\nhost = files.example\nuser = layer8\n",
        ),
    ];

    for (index, (kind, config)) in spellings.into_iter().enumerate() {
        let files = create!(BackupDestination {
            name: format!("Berkas {index}"),
            kind,
            config: crypt::encrypt_string(config)?,
            folder: "kantor",
            access: Access::AllFiles,
            checked_at: laravel::now().timestamp(),
        })
        .await?;
        let manager = given(&files, Role::Editor, StorageAbility::Manage).await?;

        assert_eq!(names(&listing(&app, &manager, &folder_at(&files, "")).await), ["arsip"]);
        for path in ["cadangan", "cadangan/layer8", "cadangan/web-1/toko"] {
            let listed = listing(&app, &manager, &folder_at(&files, path)).await;
            assert_eq!(names(&listed), Vec::<String>::new(), "{path} through {config}");
        }
        for words in ["20261227T", "toko", "cadangan"] {
            let searched = listing(
                &app,
                &manager,
                &format!("/backup-destinations/{}?search={words}", files.id),
            )
            .await;
            assert_eq!(names(&searched), Vec::<String>::new(), "{words} through {config}");
        }
        for path in [OWN_BACKUP, DUMP] {
            app.get(file_at(&files, path))
                .acting_as(&manager)
                .await
                .assert_not_found();
            for replaces in ["", "&replace=true"] {
                upload_at(&app, &manager, format!("{}{replaces}", file_at(&files, path)))
                    .await
                    .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
            }
        }
        for path in [OWN_BACKUP, DUMP, "cadangan/web-1", "cadangan"] {
            delete_at(&app, &manager, file_at(&files, path))
                .await
                .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
        }
    }

    assert_eq!(fs::read_to_string(folder.path().join(OWN_BACKUP))?, "cadangan layer8");
    assert_eq!(fs::read_to_string(folder.path().join(DUMP))?, "cadangan toko");
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

/// What rclone crypt makes of the names of backups, which nobody can tell from other names.
const SEALED: [&str; 2] = ["rahasia/p0ilq2vb/9vb3ne7k", "rahasia/m4t8xa0r/c1o5re2n/k2r9vd7q"];

/// The settings of a storage that keeps what is in a folder of the office's server encrypted, names too.
fn sealed_at(remote: &str, folder: &str) -> String {
    format!(
        "[nas]\ntype = sftp\nhost = files.example\nuser = layer8\n\n[{remote}]\ntype = crypt\nremote = nas:{folder}\npassword = sandi\n"
    )
}

#[laravel::test]
async fn backups_whose_names_crypt_changes_keep_their_whole_folder_from_others(
    app: Application,
) -> laravel::Result<()> {
    let folder = office();
    for path in SEALED {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, "tersegel")?;
    }
    let _rclone = server(folder.path());
    let sealed = create!(BackupDestination {
        name: "Cadangan tersegel",
        kind: DestinationKind::Other,
        config: crypt::encrypt_string(&sealed_at("segel", "rahasia"))?,
        folder: "",
        access: Access::BackupsOnly,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let admin = User::factory().create().await?;

    // Before anything is backed up there, its folder is the office's like any other...
    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "")).await),
        ["arsip", "rahasia"]
    );

    BackupPlace::remember(sealed.id, "layer8").await?;

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "")).await),
        ["arsip"]
    );
    for path in ["rahasia", "rahasia/p0ilq2vb", "rahasia/m4t8xa0r/c1o5re2n"] {
        assert_eq!(
            names(&listing(&app, &manager, &folder_at(&office, path)).await),
            Vec::<String>::new(),
            "{path}"
        );
    }
    for words in ["rahasia", "9vb3", "k2r9"] {
        let searched = listing(&app, &manager, &format!("{}&search={words}", folder_at(&office, ""))).await;
        assert_eq!(names(&searched), Vec::<String>::new(), "{words}");
    }
    for path in SEALED {
        app.get(file_at(&office, path))
            .acting_as(&manager)
            .await
            .assert_not_found();
        for replaces in ["", "&replace=true"] {
            upload_at(&app, &manager, format!("{}{replaces}", file_at(&office, path)))
                .await
                .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
        }
    }
    upload_at(&app, &manager, file_at(&office, "rahasia/baru.txt"))
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    for path in [SEALED[0], "rahasia/m4t8xa0r", "rahasia"] {
        delete_at(&app, &manager, file_at(&office, path))
            .await
            .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    }
    assert_eq!(
        names(&listing(&app, &admin, &folder_at(&office, "rahasia")).await),
        ["m4t8xa0r", "p0ilq2vb"]
    );
    delete_at(&app, &admin, file_at(&office, "rahasia"))
        .await
        .assert_invalid_messages(&[("path", "Di sini tersimpan backup")]);

    for path in SEALED {
        assert_eq!(fs::read_to_string(folder.path().join(path))?, "tersegel");
    }
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_storage_that_changes_names_shows_nothing_where_it_may_reach_other_backups(
    app: Application,
) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    with_backups_of_web_1(folder.path()).await?;

    for (sealed_folder, shown) in [("", Vec::<&str>::new()), ("kantor", vec!["arsip", "cadangan"])] {
        let mut sealed = storage_with(
            &format!("Tersegel {sealed_folder}"),
            Access::AllFiles,
            &sealed_at("fil", sealed_folder),
        )
        .await?;
        update!(sealed {
            kind: DestinationKind::Other
        })
        .await?;
        let manager = given(&sealed, Role::Editor, StorageAbility::Manage).await?;
        let listed = listing(&app, &manager, &folder_at(&sealed, "")).await;

        assert_eq!(names(&listed), shown, "through crypt at {sealed_folder:?}");
        assert_eq!(
            listed["may_upload"],
            json!(!shown.is_empty()),
            "through crypt at {sealed_folder:?}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn one_server_by_two_addresses_is_told_by_its_host_key(app: Application) -> laravel::Result<()> {
    const NAS: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    const ANOTHER: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKe0Vh3MGx2vDbI3jeQ0y8xYlrcEHnlU5r5jbSLQpQ6M";
    let folder = office();
    let _rclone = server(folder.path());
    let mut backups = with_backups_of_web_1(folder.path()).await?;
    let private = format!("[fil]\ntype = sftp\nhost = 192.168.1.20\nuser = layer8\nhost_keys = {NAS}\n");
    update!(backups {
        config: crypt::encrypt_string(&private)?
    })
    .await?;

    // The address that the office reaches it by from outside, with the key that it pinned there...
    for (key, is_one) in [(NAS, true), (ANOTHER, false)] {
        let public = format!("[fil]\ntype = sftp\nhost = 203.0.113.7\nuser = layer8\nhost_keys = {key}\n");
        let office = storage_with(&format!("Kantor {is_one}"), Access::AllFiles, &public).await?;
        let viewer = given(&office, Role::Viewer, StorageAbility::View).await?;
        let listed = listing(&app, &viewer, &folder_at(&office, "")).await;

        match is_one {
            true => {
                assert_eq!(names(&listed), ["arsip"]);
                app.get(file_at(&office, DUMP))
                    .acting_as(&viewer)
                    .await
                    .assert_not_found();
            }
            false => assert_eq!(names(&listed), ["arsip", "cadangan"]),
        }
    }

    Ok(())
}

#[laravel::test]
async fn backups_stay_hidden_after_their_plan_server_and_store_are_gone(app: Application) -> laravel::Result<()> {
    let folder = office();
    let forgotten = "arsip/lama/db/db-2025-12-01-020000.sql.gz";
    // Encrypted, and the key beside one of Layer8's own...
    let encrypted = "arsip/lama/db/db-2025-11-30-020000.sql.gz.bin";
    let key = "arsip/lama/layer8/layer8-20251130T020000Z-0123456789ab-a1b2c3.sqlite.gz.key";
    for (path, contents) in [
        ("arsip/web-1/toko/toko-2026-12-27-020000.dump", "cadangan toko"),
        (forgotten, "cadangan lama"),
        (encrypted, "cadangan terenkripsi"),
        (key, "kunci"),
        ("arsip/lama/catatan.txt", "catatan lama"),
    ] {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))?;
        fs::write(path, contents)?;
    }
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let plan = plan_of_web_1(&office).await?;
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: office.id,
        status: BackupStatus::Succeeded,
        files: BackupFiles(vec![BackupFile::Dump {
            database: "toko".to_owned(),
            path: "web-1/toko/toko-2026-12-27-020000.dump".to_owned(),
            size: 13,
        }]),
        started_at: laravel::now().timestamp(),
    })
    .await?;
    // As the backup that wrote it did...
    create!(BackupPlace {
        backup_destination_id: office.id,
        path: "web-1"
    })
    .await?;

    ComputeNode::find_or_fail(plan.compute_node_id).await?.delete().await?;
    assert_eq!(BackupPlan::query().count().await?, 0);
    assert_eq!(Backup::query().count().await?, 0);

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "arsip")).await),
        ["lama", "laporan", "catatan.txt"]
    );
    for path in ["arsip/lama/db", "arsip/lama/layer8"] {
        assert_eq!(
            names(&listing(&app, &manager, &folder_at(&office, path)).await),
            Vec::<String>::new()
        );
    }
    for path in [
        "arsip/web-1/toko/toko-2026-12-27-020000.dump",
        forgotten,
        encrypted,
        key,
    ] {
        app.get(file_at(&office, path))
            .acting_as(&manager)
            .await
            .assert_not_found();
    }
    delete_at(&app, &manager, file_at(&office, "arsip/web-1"))
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    delete_at(&app, &manager, file_at(&office, "arsip/lama"))
        .await
        .assert_redirect();

    assert!(
        folder
            .path()
            .join("arsip/web-1/toko/toko-2026-12-27-020000.dump")
            .is_file()
    );
    assert_eq!(fs::read_to_string(folder.path().join(forgotten))?, "cadangan lama");
    assert_eq!(
        fs::read_to_string(folder.path().join(encrypted))?,
        "cadangan terenkripsi"
    );
    assert_eq!(fs::read_to_string(folder.path().join(key))?, "kunci");
    assert!(!folder.path().join("arsip/lama/catatan.txt").exists());

    Ok(())
}

fn app_for_upgrade() -> Application {
    app::testing::on_own_database("upgrade_backup_places", env!("CARGO_TARGET_TMPDIR"))
}

#[laravel::test(app = app_for_upgrade)]
async fn the_upgrade_remembers_where_the_backups_from_before_are(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let office = storage("Kantor", Access::AllFiles).await?;
    let plan = plan_of_web_1(&office).await?;
    let backed_up = |path: &str| BackupFile::Dump {
        database: "toko".to_owned(),
        path: path.to_owned(),
        size: 13,
    };
    let second = storage("Kedua", Access::BackupsOnly).await?;
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: office.id,
        status: BackupStatus::Succeeded,
        files: BackupFiles(vec![
            backed_up("web-1/toko/toko-2026-12-27-020000.dump"),
            backed_up("web-1/toko/toko-2026-12-26-020000.dump"),
        ]),
        started_at: laravel::now().timestamp(),
    })
    .await?;
    let own = create!(SelfBackup {
        backup_destination_id: office.id,
        status: BackupStatus::Succeeded,
        path: "layer8/layer8-20261227T020000Z-0123456789ab-k3x9q2.sqlite.gz",
        size: 2048,
        key_fingerprint: "0123456789ab",
        started_at: laravel::now().timestamp(),
        finished_at: laravel::now().timestamp(),
    })
    .await?;
    create!(SelfBackup {
        backup_destination_id: office.id,
        status: BackupStatus::Failed,
        key_fingerprint: "0123456789ab",
        started_at: laravel::now().timestamp(),
    })
    .await?;
    // Their second copies, which lie at the same paths at another storage...
    BackupCopy::of_backup(&backup, second.id).await?;
    BackupCopy::of_self_backup(&own, second.id).await?;

    for _ in 0..2 {
        db::table("migrations")
            .filter(col("migration").eq("2026_12_27_100000_remember_where_backups_are_kept"))
            .delete()
            .await?;
        app.command("migrate").await.assert_successful();
    }

    let mut remembered: Vec<_> = BackupPlace::query()
        .get()
        .await?
        .into_iter()
        .map(|place| (place.backup_destination_id, place.path))
        .collect();
    remembered.sort();
    assert_eq!(
        remembered,
        [
            (office.id, "layer8".to_owned()),
            (office.id, "web-1".to_owned()),
            (second.id, "layer8".to_owned()),
            (second.id, "web-1".to_owned()),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_folder_of_backups_alone_is_never_said_to_be_deleted(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    with_backups_of_web_1(folder.path()).await?;
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let admin = User::factory().create().await?;

    delete_at(&app, &manager, file_at(&office, "cadangan"))
        .await
        .assert_invalid_messages(&[("path", "Ini sudah tidak ada")]);
    for path in ["cadangan", "cadangan/web-1", "arsip/layer8"] {
        delete_at(&app, &admin, file_at(&office, path))
            .await
            .assert_invalid_messages(&[("path", "Di sini tersimpan backup")]);
    }

    assert_eq!(Change::query().count().await?, 0);
    assert!(folder.path().join(OWN_BACKUP).is_file());
    assert!(folder.path().join(DUMP).is_file());
    assert!(folder.path().join(BACKUP).is_file());

    Ok(())
}

#[laravel::test]
async fn a_deletion_that_fails_halfway_is_written_down(app: Application) -> laravel::Result<()> {
    let folder = office();
    fs::write(folder.path().join("arsip/laporan/2025.pdf"), "laporan lama")?;
    fs::create_dir_all(folder.path().join("arsip/lain"))?;
    fs::write(folder.path().join("arsip/lain/a.txt"), "lain")?;
    let at = folder.path().to_owned();
    let _rclone = process::fake()
        .with("rclone *", move |process: &Invocation| {
            let is_purge = process.arguments().first().is_some_and(|argument| argument == "purge");
            let is_laporan = process
                .arguments()
                .last()
                .is_some_and(|argument| argument == "fil:arsip/laporan");

            match (is_purge, is_laporan) {
                // The connection drops after the first file went...
                (true, true) => {
                    fs::remove_file(at.join("arsip/laporan/2026.pdf")).expect("the file is there");
                    process::result().exit_code(1).error_output("ERROR : connection lost")
                }
                (true, false) => process::result().exit_code(1).error_output("ERROR : connection lost"),
                _ => rclone(&at, process),
            }
        })
        .prevent_stray_processes();
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

    for path in ["arsip/laporan", "arsip/lain"] {
        delete_at(&app, &manager, file_at(&office, path))
            .await
            .assert_invalid(&["path"]);
    }

    let told: Vec<_> = Change::query()
        .get()
        .await?
        .into_iter()
        .map(|change| (change.action, change.summary, change.changed_by))
        .collect();
    assert_eq!(
        told,
        [(
            ChangeAction::Delete,
            "Sebagian isi folder arsip/laporan terhapus dari Kantor sebelum gagal.".to_owned(),
            manager.name
        )]
    );
    assert!(folder.path().join("arsip/lain/a.txt").is_file());

    Ok(())
}

#[laravel::test]
async fn what_an_upload_left_behind_is_never_shown_and_cleared_after_a_day(app: Application) -> laravel::Result<()> {
    let folder = office();
    let now = laravel::now().timestamp().as_second();
    let fresh = format!(".layer8-upload-{now}-abcdefabcdef.partial");
    let old = format!(".layer8-upload-{}-abcdefabcdef.partial", now - 2 * 24 * 60 * 60);
    let older = ".layer8-upload-abcdefabcdef.partial".to_owned();
    for name in [&fresh, &old, &older] {
        fs::write(folder.path().join("arsip").join(name), "separuh")?;
    }
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

    assert_eq!(
        names(&listing(&app, &manager, &folder_at(&office, "arsip")).await),
        ["laporan", "catatan.txt"]
    );
    let searched = listing(
        &app,
        &manager,
        &format!("/backup-destinations/{}?search=partial", office.id),
    )
    .await;
    assert_eq!(names(&searched), Vec::<String>::new());

    assert!(folder.path().join("arsip").join(&fresh).is_file());
    assert!(!folder.path().join("arsip").join(&old).exists());
    assert!(!folder.path().join("arsip").join(&older).exists());

    Ok(())
}

#[laravel::test]
async fn a_search_at_a_storage_that_never_answers_is_not_an_empty_one(app: Application) -> laravel::Result<()> {
    // `rclone` writes the start of its list before it asks the place anything...
    let _rclone = process::fake()
        .with("rclone lsjson -R *", process::result().output("[\n").timed_out())
        .prevent_stray_processes();
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let admin = User::factory().create().await?;
    let search = format!("/backup-destinations/{}?search=laporan", office.id);

    assert_eq!(
        listing(&app, &admin, &search).await,
        json!({ "failure": "Terlalu lama, jadi dihentikan." })
    );
    assert_eq!(
        listing(&app, &manager, &search).await,
        json!({ "failure": OUT_OF_REACH })
    );

    Ok(())
}

#[laravel::test]
async fn who_is_not_an_admin_is_never_told_where_a_storage_is_or_how_it_failed(
    app: Application,
) -> laravel::Result<()> {
    let answer = Arc::new(Mutex::new(String::new()));
    let _rclone = process::fake()
        .with("rclone *", {
            let answer = Arc::clone(&answer);
            move |_: &Invocation| {
                let said = answer.lock().expect("the answer can be read").clone();
                process::result().exit_code(1).error_output(said)
            }
        })
        .prevent_stray_processes();
    let mut office = storage("Kantor", Access::AllFiles).await?;
    let failing_since = laravel::now().timestamp();
    let viewer = given(&office, Role::Viewer, StorageAbility::View).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let admin = User::factory().create().await?;
    let mut told = Vec::new();

    // The same storage twice, with something else in everything that only admins may know...
    for (host, port, user, folder, failure) in [
        (
            "files.example",
            22,
            "layer8",
            "arsip",
            "dial tcp files.example:22: connect: connection refused",
        ),
        (
            "10.0.0.9",
            2222,
            "cadangan",
            "rahasia/kantor",
            "ssh: handshake failed: unable to authenticate",
        ),
    ] {
        *answer.lock().expect("the answer can be changed") = format!("ERROR : {failure} ({user}@{host})");
        let config = format!("[fil]\ntype = sftp\nhost = {host}\nport = {port}\nuser = {user}\n");
        update!(office {
            config: crypt::encrypt_string(&config)?,
            settings: json!({ "host": host, "port": port, "username": user }),
            folder: folder.to_owned(),
            failure: Some(failure.to_owned()),
            failing_since,
        })
        .await?;

        told.push([
            answers(&app, &viewer, &office).await,
            answers(&app, &manager, &office).await,
            answers(&app, &admin, &office).await,
        ]);
    }

    let [
        [viewer_first, manager_first, admin_first],
        [viewer_then, manager_then, admin_then],
    ] = <[_; 2]>::try_from(told).expect("two answers");
    assert_eq!(viewer_first, viewer_then);
    assert_eq!(manager_first, manager_then);
    assert_ne!(admin_first, admin_then);
    assert!(viewer_first.contains(OUT_OF_REACH), "{viewer_first}");
    assert!(
        manager_first.contains("Kantor sedang tidak bisa dihubungi."),
        "{manager_first}"
    );
    assert!(admin_first.contains("connection refused"), "{admin_first}");

    Ok(())
}

/// What someone is told of a storage on the lists of storages and of backups, on its own page, in what it lists
/// there, and when they download, upload, delete, or ask which names are taken.
async fn answers(app: &Application, user: &User, storage: &BackupDestination) -> String {
    let index = app.get("/backup-destinations").acting_as(user).await.assert_inertia();
    let page = app.get(folder_at(storage, "")).acting_as(user).await.assert_inertia();
    let backups = app.get("/backups").acting_as(user).await.assert_inertia();
    let file = file_at(storage, "laporan.pdf");
    let names = format!("/backup-destinations/{}/names?path=&names[]=laporan.pdf", storage.id);
    let said = |response: TestResponse| json!([response.status().as_u16(), response.text()]);

    json!({
        "storages": index.prop("storages"),
        "storage": page.prop("storage"),
        "people": page.prop("people"),
        "has_new_host_key": page.prop("has_new_host_key"),
        "listing": listing(app, user, &folder_at(storage, "")).await,
        "destinations": backups.prop("destinations"),
        "download": said(app.get(&file).acting_as(user).header("accept", "application/json").await),
        "upload": said(upload_at(app, user, file.clone()).await),
        "delete": said(delete_at(app, user, file.clone()).await),
        "names": said(app.get(names).acting_as(user).header("accept", "application/json").await),
    })
    .to_string()
}

#[laravel::test]
async fn only_a_folder_that_takes_files_offers_to_upload(app: Application) -> laravel::Result<()> {
    let folder = office();
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let admin = User::factory().create().await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let viewer = given(&office, Role::Viewer, StorageAbility::View).await?;

    for (user, path, may_upload) in [
        (&admin, "arsip", true),
        (&admin, "arsip/layer8", false),
        (&manager, "", true),
        (&manager, "arsip", true),
        (&manager, "arsip/layer8", false),
        (&manager, "arsip/tidak-ada", false),
        (&viewer, "arsip", false),
    ] {
        let listed = listing(&app, user, &folder_at(&office, path)).await;
        assert_eq!(listed["may_upload"], may_upload, "{path} for {:?}", user.role);
    }

    Ok(())
}

#[laravel::test]
async fn the_names_an_upload_takes_are_known_beyond_the_page_that_is_open(app: Application) -> laravel::Result<()> {
    let folder = office();
    fs::create_dir_all(folder.path().join("arsip/banyak"))?;
    for index in 0..250 {
        fs::write(folder.path().join(format!("arsip/banyak/file-{index:03}.txt")), "isi")?;
    }
    let _rclone = server(folder.path());
    let office = storage("Kantor", Access::AllFiles).await?;
    let admin = User::factory().create().await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let viewer = given(&office, Role::Viewer, StorageAbility::View).await?;
    let asked = |path: &str, wanted: &[&str]| {
        let wanted: String = wanted
            .iter()
            .map(|name| format!("&names[]={}", encoded(name)))
            .collect();
        format!(
            "/backup-destinations/{}/names?path={}{wanted}",
            office.id,
            encoded(path)
        )
    };
    let taken = async |user: &User, path: &str, wanted: &[&str]| -> Vec<(String, bool, bool)> {
        let answer = app.get(asked(path, wanted)).acting_as(user).await.assert_ok().json();
        let mut taken: Vec<_> = answer["taken"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| {
                let name = entry["name"].as_str().unwrap_or_default().to_owned();
                (name, entry["is_folder"] == true, entry["is_backup"] == true)
            })
            .collect();
        taken.sort();

        taken
    };

    assert!(
        !names(&listing(&app, &manager, &folder_at(&office, "arsip/banyak")).await)
            .contains(&"file-249.txt".to_owned())
    );
    assert_eq!(
        taken(&manager, "arsip/banyak", &["file-249.txt", "baru.txt"]).await,
        [("file-249.txt".to_owned(), false, false)]
    );
    assert_eq!(
        taken(&manager, "arsip", &["laporan", "catatan.txt", "layer8"]).await,
        [
            ("catatan.txt".to_owned(), false, false),
            ("laporan".to_owned(), true, false)
        ]
    );
    assert_eq!(
        taken(&manager, "arsip/layer8", &["layer8-2026.sqlite.gz"]).await,
        Vec::<(String, bool, bool)>::new()
    );
    assert_eq!(
        taken(&admin, "arsip/layer8", &["layer8-2026.sqlite.gz"]).await,
        [("layer8-2026.sqlite.gz".to_owned(), false, true)]
    );
    app.get(asked("arsip", &["catatan.txt"]))
        .acting_as(&viewer)
        .await
        .assert_not_found();

    Ok(())
}

fn small_uploads() -> Application {
    app::testing::configure()
        .with_env("STORAGE_UPLOAD_LIMIT_MB", "1")
        .create()
}

#[laravel::test(app = small_uploads)]
async fn a_file_over_the_limit_is_refused_before_it_arrives(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let admin = User::factory().create().await?;
    let office = storage("Kantor", Access::AllFiles).await?;

    app.get(folder_at(&office, "arsip"))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("upload_limit", 1024 * 1024);
    app.post(file_at(&office, "arsip/besar.bin"))
        .acting_as(&admin)
        .header("accept", "application/json")
        .body(vec![0; 2 * 1024 * 1024])
        .await
        .assert_invalid_messages(&[("path", "File ini lebih besar dari 1 MB.")]);
    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test(app = small_uploads)]
async fn a_file_that_calls_itself_a_form_is_never_read_before_it_may_come(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let office = storage("Kantor", Access::AllFiles).await?;
    let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;
    let mut outsider = User::factory().create().await?;
    update!(outsider { role: Role::Editor }).await?;
    let large = vec![b'a'; 2 * 1024 * 1024];

    for kind in [
        "application/json",
        "application/x-www-form-urlencoded",
        "multipart/form-data; boundary=batas",
    ] {
        let send = |user: &User| {
            app.post(file_at(&office, "arsip/data.json"))
                .acting_as(user)
                .header("accept", "application/json")
                .header("content-type", kind)
                .body(large.clone())
        };

        send(&outsider).await.assert_not_found();
        send(&manager)
            .await
            .assert_invalid_messages(&[("path", "File ini lebih besar dari 1 MB.")]);
    }
    processes.assert_nothing_ran();

    Ok(())
}

/// What streams through `rclone`, with a script in its place that keeps files in the folder that the settings
/// of a storage name.
#[laravel::test]
async fn a_storage_shows_admins_what_uses_it_its_keys_and_what_removing_it_does(
    app: Application,
) -> laravel::Result<()> {
    let first = storage("Kantor", Access::AllFiles).await?;
    let second = storage("Kedua", Access::BackupsOnly).await?;
    let mut plan = plan_of_web_1(&first).await?;
    update!(plan {
        copy_destination_id: Some(second.id)
    })
    .await?;
    create!(SelfBackupPlan {
        backup_destination_id: second.id,
        copy_destination_id: first.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    BackupKey::keep(&first, &CryptKey::random()?).await?;
    let gone = storage("Lama", Access::BackupsOnly).await?;
    BackupKey::keep(&gone, &CryptKey::random()?).await?;
    BackupKey::outlive(&gone).await?;
    gone.delete().await?;
    let admin = User::factory().create().await?;
    let viewer = given(&first, Role::Viewer, StorageAbility::View).await?;

    // Either storage of a plan, and of Layer8's own schedule, is in use...
    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(&format!("used_by.{}", first.id), json!(["toko", "Layer8"]))
        .equals(&format!("used_by.{}", second.id), json!(["toko", "Layer8"]))
        .equals(&format!("keys.counts.{}", first.id), 1)
        .missing(&format!("keys.counts.{}", second.id))
        .equals("keys.removed", json!(["Lama"]))
        .equals("removals", json!({}))
        .equals("has_self_backup", true);
    app.get(folder_at(&first, ""))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("key_count", 1)
        .equals("has_self_backup", true);

    app.get("/backup-destinations")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("used_by", Value::Null)
        .equals("keys", Value::Null)
        .equals("removals", Value::Null)
        .equals("has_self_backup", false);
    app.get(folder_at(&first, ""))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("key_count", 0)
        .equals("has_self_backup", false);

    Ok(())
}

#[cfg(unix)]
mod streaming {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use app::actions::Files;
    use app::models::{Access, BackupDestination, Change, ChangeAction, Clearance, Role, StorageAbility, User};
    use app::support::rclone::{Failure, Storage, StoragePath};
    use laravel::axum::body::Bytes;
    use laravel::stream::{self, StreamExt};
    use laravel::testing::prelude::*;
    use tempfile::TempDir;

    use super::{file_at, given, storage_with};

    const SCRIPT: &str = r#"#!/bin/sh
root=$(sed -n 's/^root = //p' "$RCLONE_CONFIG")
command=$1
shift
keep=
while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    [ "$1" = "--ignore-existing" ] && keep=1
    shift
done
[ $# -gt 0 ] && shift
at() { printf '%s/%s' "$root" "${1#*:}"; }
case $command in
cat)
    case $1 in
    *putus*) head -c 10 "$(at "$1")"; echo 'ERROR : connection reset by peer' >&2; exit 1 ;;
    esac
    exec cat "$(at "$1")" ;;
rcat) exec cat > "$(at "$1")" ;;
moveto)
    case $2 in
    *gagal*) rm -f "$(at "$2")"; echo 'ERROR : connection reset by peer' >&2; exit 1 ;;
    esac
    # Like rclone, it leaves the file where it was when the name is taken...
    [ -n "$keep" ] && [ -e "$(at "$2")" ] && exit 0
    exec mv "$(at "$1")" "$(at "$2")" ;;
deletefile) exec rm "$(at "$1")" ;;
lsjson)
    target=$(at "$1")
    name=$(basename "$target")
    # This FTP server rejects MLSD for missing names. LIST can still fail independently.
    if grep -q '^type = ftp$' "$RCLONE_CONFIG"; then
        [ "$name" = "putus.txt" ] && exit 1
        [ -e "$target" ] || [ "$RCLONE_FTP_DISABLE_MLSD" = true ] || exit 1
    fi
    # Another upload of the same name arrives right after the second look, before the move...
    case $target in
    */bersamaan.txt)
        if [ -e "$target.dilihat" ] && [ ! -e "$target" ]; then
            rm "$target.dilihat"; printf lain > "$target"; exit 3
        fi
        [ -e "$target" ] || { touch "$target.dilihat"; exit 3; } ;;
    esac
    if [ -d "$target" ]; then
        printf '{"Path":"%s","Name":"%s","Size":-1,"IsDir":true}\n' "$name" "$name"
    elif [ -f "$target" ]; then
        printf '{"Path":"%s","Name":"%s","Size":%s,"IsDir":false}\n' "$name" "$name" "$(wc -c < "$target" | tr -d ' ')"
    else
        exit 3
    fi ;;
version) echo 'rclone v1.71.0' ;;
*) echo "ERROR : unexpected $command" >&2; exit 1 ;;
esac
"#;

    fn script() -> &'static Path {
        static WRITTEN: OnceLock<PathBuf> = OnceLock::new();

        WRITTEN.get_or_init(|| {
            let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rclone-{}", std::process::id()));
            fs::write(&path, SCRIPT).expect("the script can be written");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("the script can run");

            path
        })
    }

    fn with_script() -> Application {
        app::testing::configure()
            .with_env("RCLONE_PATH", script().display().to_string())
            .create()
    }

    fn small_uploads_with_script() -> Application {
        app::testing::configure()
            .with_env("RCLONE_PATH", script().display().to_string())
            .with_env("STORAGE_UPLOAD_LIMIT_MB", "1")
            .create()
    }

    fn settings(folder: &Path) -> String {
        format!(
            "[fil]\ntype = sftp\nhost = files.example\nroot = {}\n",
            folder.display()
        )
    }

    /// A server whose `arsip` holds a note, with a storage for it that someone may manage.
    async fn office() -> laravel::Result<(TempDir, BackupDestination, User)> {
        let folder = TempDir::new()?;
        fs::create_dir_all(folder.path().join("arsip"))?;
        fs::write(folder.path().join("arsip/catatan.txt"), "lama")?;
        let office = storage_with("Kantor", Access::AllFiles, &settings(folder.path())).await?;
        let manager = given(&office, Role::Editor, StorageAbility::Manage).await?;

        Ok((folder, office, manager))
    }

    fn left_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder.join("arsip"))
            .expect("the folder is there")
            .map(|entry| {
                entry
                    .expect("it can be read")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();

        names
    }

    #[laravel::test(app = with_script)]
    async fn an_ftp_upload_checks_a_missing_name_again_with_list(_app: Application) -> laravel::Result<()> {
        let folder = TempDir::new()?;
        fs::create_dir(folder.path().join("arsip"))?;
        let config = settings(folder.path()).replace("type = sftp", "type = ftp");
        let storage = Storage::open(&config, "")?;
        let path = StoragePath::parse("arsip/baru.txt").expect("a path");
        let upload = |text| storage.keep(&path, stream::iter([Ok::<_, ()>(Bytes::from_static(text))]), 100, false);

        assert_eq!(upload(b"baru").await.expect("stored"), 4);
        assert!(matches!(upload(b"lain").await, Err(Failure::Refused(_))));
        assert_eq!(fs::read(folder.path().join("arsip/baru.txt"))?, b"baru");
        assert_eq!(left_in(folder.path()), ["baru.txt"]);

        let unavailable = StoragePath::parse("arsip/putus.txt").expect("a path");
        assert!(matches!(storage.entry(&unavailable).await, Err(Failure::Answered(_))));

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn a_file_is_uploaded_and_downloaded_whole(app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;
        let contents: Vec<u8> = (0..300_000u32).map(|number| (number % 251) as u8).collect();

        app.post(file_at(&office, "arsip/laporan akhir.bin"))
            .acting_as(&manager)
            .header("accept", "application/json")
            .body(contents.clone())
            .await
            .assert_ok()
            .assert_json(json!({ "size": 300_000 }));
        assert_eq!(fs::read(folder.path().join("arsip/laporan akhir.bin"))?, contents);
        assert_eq!(left_in(folder.path()), ["catatan.txt", "laporan akhir.bin"]);

        let viewer = given(&office, Role::Viewer, StorageAbility::View).await?;
        let response = app
            .get(file_at(&office, "arsip/laporan akhir.bin"))
            .acting_as(&viewer)
            .await;
        response
            .assert_ok()
            .assert_download("laporan akhir.bin")
            .assert_header("content-type", "application/octet-stream")
            .assert_header("x-content-type-options", "nosniff")
            .assert_header("content-length", "300000");
        assert_eq!(response.bytes().as_ref(), contents.as_slice());

        let change = Change::query().first_or_fail().await?;
        assert_eq!(change.action, ChangeAction::Upload);
        assert_eq!(change.summary, "arsip/laporan akhir.bin diunggah ke Kantor.");

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn an_upload_only_replaces_a_file_when_asked(app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;
        let upload = |replace: bool| {
            let url = format!("{}&replace={replace}", file_at(&office, "arsip/catatan.txt"));
            app.post(url)
                .acting_as(&manager)
                .header("accept", "application/json")
                .body("baru")
        };

        upload(false)
            .await
            .assert_invalid_messages(&[("path", "Sudah ada catatan.txt di sini.")]);
        assert_eq!(fs::read_to_string(folder.path().join("arsip/catatan.txt"))?, "lama");
        assert_eq!(left_in(folder.path()), ["catatan.txt"]);

        upload(true).await.assert_ok();
        assert_eq!(fs::read_to_string(folder.path().join("arsip/catatan.txt"))?, "baru");
        assert_eq!(left_in(folder.path()), ["catatan.txt"]);

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn of_two_uploads_of_one_name_at_once_only_the_first_is_kept(app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;

        app.post(file_at(&office, "arsip/bersamaan.txt"))
            .acting_as(&manager)
            .header("accept", "application/json")
            .body("baru")
            .await
            .assert_invalid_messages(&[("path", "Sudah ada bersamaan.txt di sini.")]);

        assert_eq!(fs::read_to_string(folder.path().join("arsip/bersamaan.txt"))?, "lain");
        assert_eq!(left_in(folder.path()), ["bersamaan.txt", "catatan.txt"]);
        assert_eq!(Change::query().count().await?, 0);

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn a_replace_whose_new_file_fails_to_take_the_place_is_written_down(app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;
        fs::write(folder.path().join("arsip/gagal.txt"), "lama")?;

        app.post(format!("{}&replace=true", file_at(&office, "arsip/gagal.txt")))
            .acting_as(&manager)
            .header("accept", "application/json")
            .body("baru")
            .await
            .assert_invalid(&["path"]);

        assert_eq!(left_in(folder.path()), ["catatan.txt"]);
        let told: Vec<_> = Change::query()
            .get()
            .await?
            .into_iter()
            .map(|change| (change.action, change.summary, change.changed_by))
            .collect();
        assert_eq!(
            told,
            [(
                ChangeAction::Delete,
                "arsip/gagal.txt terhapus dari Kantor, tapi file barunya gagal menggantikannya.".to_owned(),
                manager.name
            )]
        );

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn an_upload_cut_off_as_the_app_stops_is_neither_under_its_name_nor_said_to_be_done(
        _app: Application,
    ) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;
        let access = Clearance::of(&manager).await?;
        let mut files = Files::open(office, &access).await?.map_err(laravel::Error::msg)?;
        let path = StoragePath::parse("arsip/terpotong.bin").expect("a path");
        // A browser that is still sending when the app stops waiting for it...
        let contents = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"separuh"))])
            .chain(stream::once(std::future::pending()));

        let cut = tokio::time::timeout(std::time::Duration::from_secs(2), files.upload(&path, contents, false)).await;

        assert!(cut.is_err());
        assert_eq!(Change::query().count().await?, 0);
        // What arrived waits under a name that is never listed, and is cleared after a day...
        let left = left_in(folder.path());
        assert!(!left.contains(&"terpotong.bin".to_owned()));
        assert!(
            left.iter()
                .all(|name| name == "catatan.txt" || name.starts_with(".layer8-upload-")),
            "{left:?}"
        );

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn an_upload_cancelled_before_its_last_byte_leaves_nothing(_app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;
        let access = Clearance::of(&manager).await?;
        let mut files = Files::open(office, &access).await?.map_err(laravel::Error::msg)?;
        let path = StoragePath::parse("arsip/batal.bin").expect("a path");
        let contents = stream::iter([
            Ok(Bytes::from_static(b"separuh")),
            Err(std::io::Error::other("cancelled")),
        ]);

        let uploaded = files.upload(&path, contents, false).await?;

        assert_eq!(uploaded, Err("Unggahan terputus.".to_owned()));
        assert_eq!(left_in(folder.path()), ["catatan.txt"]);
        assert_eq!(Change::query().count().await?, 0);

        Ok(())
    }

    #[laravel::test(app = small_uploads_with_script)]
    async fn an_upload_that_grows_past_the_limit_leaves_nothing(app: Application) -> laravel::Result<()> {
        let (folder, office, manager) = office().await?;

        app.post(file_at(&office, "arsip/besar.bin"))
            .acting_as(&manager)
            .header("accept", "application/json")
            // It says that it's small, and only sending it tells otherwise...
            .header("content-length", "10")
            .body(vec![0; 2 * 1024 * 1024])
            .await
            .assert_invalid_messages(&[("path", "File ini lebih besar dari 1 MB.")]);
        assert_eq!(left_in(folder.path()), ["catatan.txt"]);
        assert_eq!(Change::query().count().await?, 0);

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn an_upload_that_breaks_off_leaves_nothing(_app: Application) -> laravel::Result<()> {
        let folder = TempDir::new()?;
        fs::create_dir_all(folder.path().join("arsip"))?;
        let storage = Storage::open(&settings(folder.path()), "")?;
        let path = StoragePath::parse("arsip/putus.bin").expect("a path");
        let contents = stream::iter([Ok(Bytes::from_static(b"separuh")), Err(std::io::Error::other("gone"))]);

        let kept = storage.keep(&path, contents, 1024, false).await;

        assert!(matches!(kept, Err(Failure::Refused(reason)) if reason == "Unggahan terputus."));
        assert_eq!(left_in(folder.path()), Vec::<String>::new());

        Ok(())
    }

    #[laravel::test(app = with_script)]
    async fn a_download_that_breaks_off_never_looks_complete(_app: Application) -> laravel::Result<()> {
        let folder = TempDir::new()?;
        fs::create_dir_all(folder.path().join("arsip"))?;
        fs::write(folder.path().join("arsip/putus.bin"), vec![1; 100])?;
        fs::write(folder.path().join("arsip/berubah.bin"), vec![1; 100])?;

        for (name, size) in [("putus.bin", 100), ("berubah.bin", 200)] {
            let storage = Storage::open(&settings(folder.path()), "")?;
            let path = StoragePath::parse(&format!("arsip/{name}")).expect("a path");
            let pieces: Vec<laravel::Result<Bytes>> =
                storage.fetch(&path, Some(size)).expect("it starts").collect().await;

            assert!(pieces.last().is_some_and(Result::is_err), "{name}");
        }

        Ok(())
    }
}
