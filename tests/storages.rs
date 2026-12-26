use app::actions::check_storages;
use app::graph::{ProblemCode, Severity, storage_problems};
use app::jobs::CheckStorage;
use app::models::{Access, BackupDestination, User};
use app::support::rclone;
use laravel::auth::social::{self, Provider};
use laravel::http::client;
use laravel::process::{self, ProcessFake};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value};

/// Answers like `rclone` for a place that keeps what it's given, and tells its space like this.
fn working_place(about: &str) -> ProcessFake {
    process::fake()
        .with("rclone obscure -", process::result().output("hidden\n"))
        .with("rclone rcat *", process::result())
        .with("rclone cat *", process::result().output(".layer8-check"))
        .with("rclone deletefile *", process::result())
        .with("rclone about *", process::result().output(about))
        .prevent_stray_processes()
}

/// Like S3, which doesn't tell how much space it has.
fn silent_place() -> ProcessFake {
    working_place("").with(
        "rclone about *",
        process::result()
            .exit_code(1)
            .error_output("ERROR : doesn't support about"),
    )
}

fn unreachable_place() -> ProcessFake {
    process::fake()
        .with(
            "rclone *",
            process::result()
                .exit_code(1)
                .error_output("ERROR : connection refused"),
        )
        .prevent_stray_processes()
}

fn nas() -> Value {
    json!({ "name": "NAS", "kind": "sftp", "host": "192.0.2.20", "port": 22, "username": "backup",
        "password": "very-secret", "folder": "layer8" })
}

fn drive(access: &str) -> Value {
    json!({ "name": "Drive", "kind": "drive", "access": access, "folder": "layer8", "client_id": "client",
        "client_secret": "very-secret" })
}

fn onedrive(access: &str) -> Value {
    json!({ "name": "OneDrive", "kind": "onedrive", "access": access, "folder": "Layer8", "client_id": "client",
        "client_secret": "very-secret" })
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("a time")
}

async fn added(app: &Application, admin: &User, input: Value) -> laravel::Result<BackupDestination> {
    app.post("/backup-destinations").json(input).acting_as(admin).await;

    BackupDestination::query()
        .order_by(BackupDestination::id.desc())
        .first_or_fail()
        .await
}

/// What storages are wrong about their space after a check that tells this.
async fn space(about: &str) -> laravel::Result<Vec<Map<String, Value>>> {
    let _place = working_place(about);
    check_storages().await?;

    Ok(storage_problems()
        .await?
        .into_iter()
        .map(|problem| problem.values)
        .collect())
}

fn usage(storage: &BackupDestination) -> (Option<u64>, Option<u64>, Option<u64>) {
    (storage.used_bytes, storage.free_bytes, storage.total_bytes)
}

#[laravel::test]
async fn rclone_is_only_installed_as_it_was_published(app: Application) -> laravel::Result<()> {
    let installed = rclone::installed_path();
    let before = std::fs::read(&installed).ok();
    let _processes = process::fake().with("* version", process::result().exit_code(1));
    let http = client::fake()
        .with("downloads.rclone.org/*", "a program that someone changed")
        .prevent_stray_requests();

    app.command("rclone:install")
        .await
        .assert_failed()
        .assert_error_output_contains("tidak ada yang dipasang");
    http.assert_sent(|request| {
        request
            .url()
            .starts_with("https://downloads.rclone.org/v1.76.1/rclone-v1.76.1-")
    });
    assert_eq!(std::fs::read(&installed).ok(), before);

    app.post("/rclone-installation")
        .acting_as(&User::factory().create().await?)
        .await
        .assert_invalid(&["rclone"]);
    app.post("/rclone-installation")
        .acting_as(&User::factory().editor().create().await?)
        .await
        .assert_forbidden();
    assert_eq!(std::fs::read(&installed).ok(), before);

    Ok(())
}

#[laravel::test]
async fn a_storage_tells_how_much_space_it_has_when_it_can(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place(r#"{"total":1000,"used":950,"free":50,"trashed":0}"#);
    let mut storage = added(&app, &admin, nas()).await?;
    drop(working);

    assert_eq!(usage(&storage), (Some(950), Some(50), Some(1000)));
    assert_eq!(storage.access, Access::BackupsOnly);
    assert!(!storage.may_browse());

    let _silent = silent_place();
    app.post(format!("/backup-destinations/{}/check", storage.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    storage.refresh().await?;
    assert_eq!(usage(&storage), (None, None, None));
    assert_eq!(storage.failure, None);

    Ok(())
}

#[laravel::test]
async fn a_failing_storage_is_remembered_from_its_first_failure(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-26T01:00:00Z"));
    let working = working_place(r#"{"used":10}"#);
    let mut storage = added(&app, &admin, nas()).await?;
    drop(working);

    let unreachable = unreachable_place();
    app.travel_to(at("2026-12-26T02:00:00Z"));
    check_storages().await?;
    app.travel_to(at("2026-12-26T03:00:00Z"));
    check_storages().await?;
    storage.refresh().await?;
    assert!(
        storage
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("connection refused"))
    );
    assert_eq!(storage.failing_since, Some(at("2026-12-26T02:00:00Z")));
    assert_eq!(storage.checked_at, Some(at("2026-12-26T03:00:00Z")));
    assert_eq!(usage(&storage), (Some(10), None, None));
    drop(unreachable);

    let _working = working_place(r#"{"used":20}"#);
    app.travel_to(at("2026-12-26T04:00:00Z"));
    check_storages().await?;
    storage.refresh().await?;
    assert_eq!((&storage.failure, storage.failing_since), (&None, None));
    assert_eq!(usage(&storage), (Some(20), None, None));

    Ok(())
}

#[laravel::test]
async fn checks_wait_for_a_login_and_dont_pile_up(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let storage = added(&app, &admin, nas()).await?;
    let _social = social::fake().denied(Provider::GOOGLE);
    let waiting = added(&app, &admin, drive("backups_only")).await?;
    assert_eq!(waiting.checked_at, None);
    drop(working);

    let queue = queue::fake();
    check_storages().await?;
    check_storages().await?;
    queue.assert_pushed_times::<CheckStorage>(1);
    queue.assert_pushed_where::<CheckStorage>(|job| job.destination.id == storage.id);

    app.post(format!("/backup-destinations/{}/check", waiting.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["destination"]);

    Ok(())
}

#[laravel::test]
async fn only_admins_check_a_storage(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let storage = added(&app, &admin, nas()).await?;
    drop(working);
    let processes = unreachable_place();
    let check = format!("/backup-destinations/{}/check", storage.id);

    for user in [
        User::factory().editor().create().await?,
        User::factory().viewer().create().await?,
    ] {
        app.post(&check).acting_as(&user).await.assert_forbidden();
    }
    processes.assert_nothing_ran();

    app.post(&check)
        .acting_as(&admin)
        .await
        .assert_invalid(&["destination"]);
    let storage = BackupDestination::find_or_fail(storage.id).await?;
    assert!(storage.failure.is_some());
    assert!(!format!("{:?}", storage.failure).contains("very-secret"));

    Ok(())
}

#[laravel::test]
async fn google_drive_only_sees_more_once_google_agrees(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = working_place("{}");
    let login = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let started = app
        .post("/backup-destinations")
        .json(drive("backups_only"))
        .acting_as(&admin)
        .await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await;
    let mut storage = BackupDestination::query().first_or_fail().await?;
    assert!(storage.decrypted()?.contains("\nscope = drive.file\n"));
    drop(login);

    let wish = json!({ "name": "Drive", "kind": "drive", "access": "all_files", "folder": "layer8",
        "client_id": "client" });
    let url = format!("/backup-destinations/{}", storage.id);
    {
        let refused = social::fake().denied(Provider::GOOGLE);
        let asked = app.put(&url).json(wish.clone()).acting_as(&admin).await;
        refused.assert_redirected(Provider::GOOGLE);
        app.get("/auth/google/callback")
            .acting_as(&admin)
            .with_cookies_from(&asked)
            .await;
    }
    storage.refresh().await?;
    assert_eq!(storage.access, Access::BackupsOnly);
    assert!(storage.decrypted()?.contains("\nscope = drive.file\n"));
    assert!(storage.checked_at.is_some());

    let _agreed = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let asked = app.put(&url).json(wish).acting_as(&admin).await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&asked)
        .await;
    storage.refresh().await?;
    assert_eq!(storage.access, Access::AllFiles);
    assert!(storage.may_browse());
    assert!(storage.decrypted()?.contains("\nscope = drive\n"));

    Ok(())
}

#[laravel::test]
async fn google_is_asked_for_the_access_that_is_chosen(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = process::fake().prevent_stray_processes();

    for (access, sees_everything) in [("backups_only", false), ("all_files", true)] {
        let asked = app
            .post("/backup-destinations")
            .json(drive(access))
            .acting_as(&admin)
            .await;
        let location = asked.header("location").unwrap_or_default().to_owned();
        assert!(location.starts_with("https://accounts.google.com/"), "{location}");
        assert!(location.contains("googleapis.com"), "{location}");
        assert_eq!(location.contains("drive.file"), !sees_everything, "{location}");
        BackupDestination::query().first_or_fail().await?.delete().await?;
    }

    Ok(())
}

#[laravel::test]
async fn other_storages_change_their_access_without_a_login(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    drop(working);
    let processes = process::fake().prevent_stray_processes();

    let wish = json!({ "name": "NAS", "kind": "sftp", "access": "all_files", "host": "192.0.2.20", "port": 22,
        "username": "backup", "folder": "layer8" });
    app.put(format!("/backup-destinations/{}", storage.id))
        .json(wish)
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    processes.assert_nothing_ran();
    storage.refresh().await?;
    assert_eq!(storage.access, Access::AllFiles);

    Ok(())
}

#[laravel::test]
async fn onedrive_keeps_the_drive_that_microsoft_tells(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = working_place(r#"{"total":5000,"used":1000,"free":4000}"#);
    let graph = client::fake()
        .with(
            "graph.microsoft.com/*",
            json!({ "id": "b!drive-123", "driveType": "business" }),
        )
        .prevent_stray_requests();
    let social = social::fake().with(Provider::MICROSOFT, social::User::fake("microsoft-123"));

    let started = app
        .post("/backup-destinations")
        .json(onedrive("backups_only"))
        .acting_as(&admin)
        .await;
    social.assert_redirected(Provider::MICROSOFT);
    app.get("/auth/microsoft/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await
        .assert_redirect_to("/backups");

    graph.assert_sent(|request| request.url().starts_with("https://graph.microsoft.com/v1.0/me/drive"));
    let storage = BackupDestination::query().first_or_fail().await?;
    let config = storage.decrypted()?;
    assert!(config.contains("\ntype = onedrive\n"), "{config}");
    assert!(config.contains("\ndrive_id = b!drive-123\n"), "{config}");
    assert!(config.contains("\ndrive_type = business\n"), "{config}");
    assert!(
        config.contains("\naccess_scopes = Files.ReadWrite offline_access\n"),
        "{config}"
    );
    assert!(config.contains("\ntoken = {\"access_token\":"), "{config}");
    assert_eq!((storage.failure, storage.free_bytes), (None, Some(4000)));
    assert!(storage.checked_at.is_some());

    Ok(())
}

#[laravel::test]
async fn onedrive_asks_microsoft_again_for_all_files(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = working_place("{}");
    let _graph = client::fake().with(
        "graph.microsoft.com/*",
        json!({ "id": "drive-1", "driveType": "personal" }),
    );
    let social = social::fake().with(Provider::MICROSOFT, social::User::fake("microsoft-123"));
    let started = app
        .post("/backup-destinations")
        .json(onedrive("backups_only"))
        .acting_as(&admin)
        .await;
    app.get("/auth/microsoft/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await;
    let mut storage = BackupDestination::query().first_or_fail().await?;

    let wish = json!({ "name": "OneDrive", "kind": "onedrive", "access": "all_files", "folder": "Layer8",
        "client_id": "client" });
    let asked = app
        .put(format!("/backup-destinations/{}", storage.id))
        .json(wish)
        .acting_as(&admin)
        .await;
    social.assert_redirected(Provider::MICROSOFT);
    storage.refresh().await?;
    assert_eq!(storage.access, Access::BackupsOnly);

    app.get("/auth/microsoft/callback")
        .acting_as(&admin)
        .with_cookies_from(&asked)
        .await;
    storage.refresh().await?;
    assert_eq!(storage.access, Access::AllFiles);
    let config = storage.decrypted()?;
    assert!(
        config.contains(
            "\naccess_scopes = Files.Read Files.ReadWrite Files.Read.All Files.ReadWrite.All offline_access\n"
        )
    );
    assert_eq!(config.matches("drive_id = ").count(), 1, "{config}");

    Ok(())
}

#[laravel::test]
async fn an_account_without_onedrive_is_told_so(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let processes = process::fake().prevent_stray_processes();
    let _graph = client::fake().with("graph.microsoft.com/*", client::response().status(404));
    let _social = social::fake().with(Provider::MICROSOFT, social::User::fake("microsoft-123"));

    let started = app
        .post("/backup-destinations")
        .json(onedrive("backups_only"))
        .acting_as(&admin)
        .await;
    app.get("/auth/microsoft/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await;

    processes.assert_nothing_ran();
    let storage = BackupDestination::query().first_or_fail().await?;
    assert_eq!(storage.checked_at, None);
    assert!(
        storage
            .failure
            .as_deref()
            .is_some_and(|failure| failure.contains("OneDrive"))
    );
    assert!(!storage.decrypted()?.contains("token = "));

    Ok(())
}

#[laravel::test]
async fn microsoft_is_asked_for_the_access_that_is_chosen(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = process::fake().prevent_stray_processes();

    for (access, sees_everything) in [("backups_only", false), ("all_files", true)] {
        let asked = app
            .post("/backup-destinations")
            .json(onedrive(access))
            .acting_as(&admin)
            .await;
        let location = asked.header("location").unwrap_or_default().to_owned();
        assert!(location.starts_with("https://login.microsoftonline.com/"), "{location}");
        assert!(
            location.contains("Files.ReadWrite") && location.contains("offline_access"),
            "{location}"
        );
        assert_eq!(location.contains("Files.ReadWrite.All"), sees_everything, "{location}");
        assert!(location.contains("auth%2Fmicrosoft%2Fcallback"), "{location}");
        BackupDestination::query().first_or_fail().await?.delete().await?;
    }

    Ok(())
}

#[laravel::test]
async fn a_login_storage_needs_its_client_id(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for mut input in [drive("backups_only"), onedrive("backups_only")] {
        input["client_id"] = json!("");
        app.post("/backup-destinations")
            .json(input)
            .acting_as(&admin)
            .await
            .assert_invalid(&["client_id"]);
    }
    assert_eq!(BackupDestination::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_storage_is_only_unreachable_after_hours_of_failing(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-26T01:00:00Z"));
    let working = working_place("{}");
    let storage = added(&app, &admin, nas()).await?;
    drop(working);

    let unreachable = unreachable_place();
    for time in ["2026-12-26T02:00:00Z", "2026-12-26T03:00:00Z", "2026-12-26T04:00:00Z"] {
        app.travel_to(at(time));
        check_storages().await?;
        assert_eq!(storage_problems().await?, [], "{time}");
    }

    app.travel_to(at("2026-12-26T05:00:00Z"));
    check_storages().await?;
    let [problem] = &storage_problems().await?[..] else {
        panic!("the storage is unreachable");
    };
    assert_eq!(
        (problem.code, problem.severity),
        (ProblemCode::StorageUnreachable, Severity::Error)
    );
    assert_eq!(
        (problem.backup_destination_id, problem.label.as_str()),
        (storage.id, "NAS")
    );
    assert_eq!(problem.values["since"], json!(at("2026-12-26T02:00:00Z")));

    let editor = User::factory().editor().create().await?;
    let viewer = User::factory().viewer().create().await?;
    for (user, count) in [(&admin, 1), (&editor, 0), (&viewer, 0)] {
        app.get("/problems")
            .acting_as(user)
            .await
            .assert_inertia()
            .component("Problems/Index")
            .has_count("storage_problems", count);
    }
    drop(unreachable);

    let _working = working_place("{}");
    app.travel_to(at("2026-12-26T06:00:00Z"));
    check_storages().await?;
    assert_eq!(storage_problems().await?, []);

    Ok(())
}

#[laravel::test]
async fn a_storage_is_nearly_full_from_ninety_percent(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place(r#"{"total":1000,"used":900,"free":100}"#);
    added(&app, &admin, nas()).await?;
    drop(working);

    let [full] = &space(r#"{"total":1000,"used":900,"free":100}"#).await?[..] else {
        panic!("the storage is nearly full");
    };
    assert_eq!(full["used_percent"], 90);
    assert_eq!(full["free"], 100);
    for about in [
        r#"{"total":1000,"used":899,"free":101}"#,
        r#"{"used":990}"#,
        r#"{"total":0,"free":0}"#,
    ] {
        assert_eq!(space(about).await?, Vec::<Map<String, Value>>::new(), "{about}");
    }

    Ok(())
}
