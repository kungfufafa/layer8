//! The file manager of a storage. Most tests fake `rclone` with a folder of this computer, and those that
//! stream a file through it run a script in its place.

use std::fs;
use std::path::Path;

use app::models::{
    Access, BackupDestination, BackupPlan, Change, ChangeAction, ComputeCategory, ComputeNode, DataStore,
    DestinationKind, Engine, Frequency, Role, StorageAbility, StoragePermission, SubjectType, User,
};
use laravel::crypt;
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

const CONFIG: &str = "[fil]\ntype = sftp\nhost = files.example\nuser = layer8\n";

const BACKUP: &str = "arsip/layer8/layer8-2026.sqlite.gz";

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
        assert_eq!(listed, json!({ "entries": [], "total": 0, "page": 1, "pages": 1 }));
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
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: office.id,
        engine: Engine::Postgres,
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
        .await
        .assert_redirect();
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
    create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: office.id,
        engine: Engine::Postgres,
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
            let invoice = json!([{ "Path": "faktur.pdf", "Name": "faktur.pdf", "Size": 6, "IsDir": false }]);

            match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["lsjson", "--stat", ..] => process::result().output(nameless.to_string()),
                ["lsjson", "--no-mimetype", "--", "fil:arsip/2025"] => process::result().output(invoice.to_string()),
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

/// What streams through `rclone`, with a script in its place that keeps files in the folder that the settings
/// of a storage name.
#[cfg(unix)]
mod streaming {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use app::models::{Access, BackupDestination, Change, ChangeAction, Role, StorageAbility, User};
    use app::support::rclone::{Storage, StoragePath};
    use laravel::axum::body::Bytes;
    use laravel::stream::{self, StreamExt};
    use laravel::testing::prelude::*;
    use tempfile::TempDir;

    use super::{file_at, given, storage_with};

    const SCRIPT: &str = r#"#!/bin/sh
root=$(sed -n 's/^root = //p' "$RCLONE_CONFIG")
command=$1
shift
while [ $# -gt 0 ] && [ "$1" != "--" ]; do shift; done
[ $# -gt 0 ] && shift
at() { printf '%s/%s' "$root" "${1#*:}"; }
case $command in
cat)
    case $1 in
    *putus*) head -c 10 "$(at "$1")"; echo 'ERROR : connection reset by peer' >&2; exit 1 ;;
    esac
    exec cat "$(at "$1")" ;;
rcat) exec cat > "$(at "$1")" ;;
moveto) exec mv "$(at "$1")" "$(at "$2")" ;;
deletefile) exec rm "$(at "$1")" ;;
lsjson)
    target=$(at "$1")
    name=$(basename "$target")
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

        assert_eq!(kept, Err("Unggahan terputus.".to_owned()));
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
