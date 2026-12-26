use app::actions::check_storages;
use app::jobs::CheckStorage;
use app::models::{Access, BackupDestination, User};
use app::support::rclone;
use laravel::auth::social::{self, Provider};
use laravel::http::client;
use laravel::process::{self, ProcessFake};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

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
