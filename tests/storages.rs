use std::ffi::OsStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app::actions::{
    Checked, check_destination, check_lock, check_storages, installation_lock, place_rclone, queued_installation_lock,
    stop_rclone_installation,
};
use app::graph::{ProblemCode, Severity, storage_problems};
use app::jobs::{CheckStorage, InstallRclone};
use app::models::{Access, BackupDestination, DestinationKind, User};
use app::seeders;
use app::support::rclone;
use laravel::auth::social::{self, Provider};
use laravel::crypt;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value};

/// How `rclone` writes down a server that it was told to remember.
const PINNED: &str = "host_keys = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAaWInRmUC8VNAeWBlP7NsAoYLyWBR8z";

/// What `rclone` says when a server shows another kind of key than the one it remembers.
const ANOTHER_KEY: &str = "CRITICAL: Failed to create file system for \"layer8:layer8\": NewFs: couldn't connect SSH: \
    ssh: handshake failed: ssh: no common algorithm for host key; we offered: [\"ssh-ed25519\"], peer offered: \
    [\"rsa-sha2-256\" \"rsa-sha2-512\" \"ssh-rsa\"]";

/// How a server that was reinstalled identifies itself now.
const NEW_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHnewkeyofthereinstalledserver";

/// Answers like `rclone` for a place that keeps what it's given, and tells its space like this.
fn working_place(about: &str) -> ProcessFake {
    otherwise_working(process::fake().with("rclone about *", process::result().output(about)))
}

/// Like S3, which doesn't tell how much space it has.
fn silent_place() -> ProcessFake {
    otherwise_working(
        process::fake().with(
            "rclone about *",
            process::result()
                .exit_code(1)
                .error_output("ERROR : doesn't support about"),
        ),
    )
}

/// A place that works, after the answers that `fake` has already, which come first.
fn otherwise_working(fake: ProcessFake) -> ProcessFake {
    fake.with("rclone obscure -", process::result().output("hidden\n"))
        .with("rclone rcat *", process::result())
        .with("rclone cat *", process::result().output(".layer8-check"))
        .with("rclone deletefile *", process::result())
        .with("rclone about *", process::result().output("{}"))
        .prevent_stray_processes()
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

/// A server that was reinstalled, so that it shows `NEW_KEY`. `rclone` refuses it while it remembers another key,
/// and remembers it when it's told to remember a server that it knows nothing about.
fn reinstalled_server() -> ProcessFake {
    otherwise_working(
        process::fake()
            .with("rclone rcat *", |process: &Invocation| {
                as_reinstalled(process, process::result())
            })
            .with("rclone cat *", |process: &Invocation| {
                as_reinstalled(process, process::result().output(".layer8-check"))
            })
            .with("rclone deletefile *", |process: &Invocation| {
                as_reinstalled(process, process::result())
            })
            .with("rclone about *", |process: &Invocation| {
                as_reinstalled(process, process::result().output("{}"))
            }),
    )
}

fn as_reinstalled(process: &Invocation, answer: FakeResult) -> FakeResult {
    let file = process.env("RCLONE_CONFIG").expect("the settings");
    let config = std::fs::read_to_string(file).expect("the settings are read");

    if config.contains(NEW_KEY) {
        return answer;
    }

    if config.contains("host_keys") {
        return process::result().exit_code(1).error_output(ANOTHER_KEY);
    }

    if pins(process) {
        std::fs::write(file, format!("{config}host_keys = {NEW_KEY}\n")).expect("written");
    }

    answer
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

/// Whether `rclone` was told to remember how a server identifies itself.
fn pins(process: &Invocation) -> bool {
    process.env("RCLONE_SFTP_PIN_HOST_KEY") == Some(OsStr::new("true"))
}

/// The steps of the checks that `rclone` took.
fn checking(processes: &ProcessFake) -> Vec<Invocation> {
    processes
        .ran()
        .into_iter()
        .filter(|process| {
            ["rcat", "cat", "deletefile", "about"]
                .iter()
                .any(|step| process.command().starts_with(&format!("rclone {step} ")))
        })
        .collect()
}

/// The `rclone` that the test settings name runs, and Layer8 has no copy of its own yet.
fn without_own_rclone() -> ProcessFake {
    process::fake()
        .with("rclone version", process::result().output("rclone v1.76.1\n"))
        .with("* version", process::result().exit_code(1))
}

#[laravel::test]
async fn rclone_is_only_installed_as_it_was_published(app: Application) -> laravel::Result<()> {
    let installed = rclone::installed_path();
    let before = std::fs::read(&installed).ok();
    let _processes = without_own_rclone();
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

    let admin = User::factory().create().await?;
    app.post("/rclone-installation")
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert!(installation(&app, &admin).await?.contains("tidak ada yang dipasang"));
    app.post("/rclone-installation")
        .acting_as(&User::factory().editor().create().await?)
        .await
        .assert_forbidden();
    assert_eq!(std::fs::read(&installed).ok(), before);

    Ok(())
}

#[laravel::test]
async fn rclone_is_installed_in_the_background_while_the_page_follows(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let queue = queue::fake();

    for _ in 0..2 {
        app.post("/rclone-installation")
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
    }

    queue.assert_pushed_times::<InstallRclone>(1);
    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("rclone_installation.state", "queued");

    Ok(())
}

fn rclone_missing() -> Application {
    app::testing::configure()
        .with_env("RCLONE_PATH", "/opt/missing/rclone")
        .create()
}

#[laravel::test(app = rclone_missing)]
async fn an_rclone_path_that_runs_nothing_is_named(app: Application) -> laravel::Result<()> {
    let _processes = process::fake().with("* version", process::result().exit_code(1));
    let http = client::fake().prevent_stray_requests();

    app.command("rclone:install")
        .await
        .assert_failed()
        .assert_error_output_contains("RCLONE_PATH");
    let admin = User::factory().create().await?;
    app.post("/rclone-installation")
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let failure = installation(&app, &admin).await?;
    assert!(failure.contains("/opt/missing/rclone"), "{failure}");
    assert!(failure.contains("RCLONE_PATH"), "{failure}");
    http.assert_sent_count(0);

    Ok(())
}

/// Why the installation that an admin started failed, as the page shows it.
async fn installation(app: &Application, admin: &User) -> laravel::Result<String> {
    let page = app
        .get("/backup-destinations")
        .acting_as(admin)
        .await
        .assert_ok()
        .assert_inertia();
    assert_eq!(page.prop("rclone_installation.state"), Some(&Value::from("failed")));

    Ok(page
        .prop("rclone_installation.failure")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned())
}

#[laravel::test]
async fn an_installation_that_fails_says_what_to_do(app: Application) -> laravel::Result<()> {
    let _processes = without_own_rclone();
    let _http = client::fake().with("downloads.rclone.org/*", client::response().status(503));
    app.command("rclone:install")
        .await
        .assert_failed()
        .assert_error_output_contains("tidak bisa diunduh dari downloads.rclone.org. Pastikan");

    let folder = tempfile::tempdir()?;
    let taken = folder.path().join("rclone");
    std::fs::write(&taken, "a file where the folder should be")?;
    let failure = place_rclone(&taken.join("rclone"), b"a program").expect_err("nothing can be written there");
    assert!(failure.contains(&taken.display().to_string()), "{failure}");
    assert!(failure.contains("Pastikan"), "{failure}");
    assert!(!failure.contains("os error"), "{failure}");

    Ok(())
}

#[laravel::test]
async fn an_installation_whose_worker_stopped_can_be_tried_again(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    // The worker was killed in the middle, and the next one gives up on its job...
    assert!(queued_installation_lock().await?.acquire().await?);
    stop_rclone_installation().await?;
    assert!(installation(&app, &admin).await?.contains("bisa dicoba lagi"));

    let _processes = without_own_rclone();
    let _http = client::fake()
        .with("downloads.rclone.org/*", "a program that someone changed")
        .prevent_stray_requests();
    app.post("/rclone-installation")
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let failure = installation(&app, &admin).await?;
    assert!(failure.contains("tidak ada yang dipasang"), "{failure}");

    Ok(())
}

/// `rclone:install` on the command line holds the same lock, which a worker that gave up doesn't take from it.
#[laravel::test]
async fn a_worker_that_stopped_leaves_an_installation_on_the_command_line_alone(
    _app: Application,
) -> laravel::Result<()> {
    let command_line = installation_lock()?;
    assert!(command_line.acquire().await?);

    stop_rclone_installation().await?;

    assert!(command_line.is_owned().await?);

    Ok(())
}

#[cfg(windows)]
#[laravel::test]
async fn an_rclone_that_runs_is_named_when_it_cant_be_replaced(_app: Application) -> laravel::Result<()> {
    let folder = tempfile::tempdir()?;
    let running = folder.path().join("rclone.exe");
    let system = std::env::var_os("SystemRoot").expect("Windows tells where it is");
    std::fs::copy(std::path::Path::new(&system).join(r"System32\ping.exe"), &running)?;
    let mut program = std::process::Command::new(&running)
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()?;

    let failure = place_rclone(&running, b"a program");
    program.kill()?;
    program.wait()?;
    let failure = failure.expect_err("a program that runs can't be replaced");
    assert!(failure.contains("sedang berjalan"), "{failure}");
    assert!(failure.contains("tidak boleh menulis"), "{failure}");
    assert!(failure.contains(&folder.path().display().to_string()), "{failure}");

    Ok(())
}

#[laravel::test]
async fn a_storage_tells_how_much_space_it_has_when_it_can(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-26T01:00:00Z"));
    let working = working_place(r#"{"total":1000,"used":950,"free":50,"trashed":0}"#);
    let mut storage = added(&app, &admin, nas()).await?;
    drop(working);

    assert_eq!(usage(&storage), (Some(950), Some(50), Some(1000)));
    assert_eq!(storage.usage_read_at, Some(at("2026-12-26T01:00:00Z")));
    assert_eq!(storage.access, Access::BackupsOnly);
    assert!(!storage.may_browse());

    // The space can't be read for a moment, while everything else works...
    let silent = silent_place();
    app.travel_to(at("2026-12-26T02:00:00Z"));
    app.post(format!("/backup-destinations/{}/check", storage.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    storage.refresh().await?;
    assert_eq!(usage(&storage), (Some(950), Some(50), Some(1000)));
    assert_eq!(storage.usage_read_at, Some(at("2026-12-26T01:00:00Z")));
    assert_eq!(
        (storage.checked_at, &storage.failure),
        (Some(at("2026-12-26T02:00:00Z")), &None)
    );

    let bucket = added(
        &app,
        &admin,
        json!({ "name": "Bucket", "kind": "s3", "endpoint": "https://s3.example.com",
        "folder": "backups", "access_key_id": "key-id", "secret_access_key": "very-secret" }),
    )
    .await?;
    drop(silent);
    assert_eq!((usage(&bucket), bucket.usage_read_at), ((None, None, None), None));

    Ok(())
}

#[laravel::test]
async fn a_storage_over_its_limit_is_full(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _over = working_place(r#"{"total":1000,"used":1200,"free":-200,"trashed":0}"#);
    let storage = added(&app, &admin, nas()).await?;

    assert_eq!(usage(&storage), (Some(1200), Some(0), Some(1000)));
    let [full] = &storage_problems().await?[..] else {
        panic!("the storage is full");
    };
    assert_eq!(
        (full.code, &full.values["used_percent"]),
        (ProblemCode::StorageNearlyFull, &json!(100))
    );

    Ok(())
}

#[laravel::test]
async fn a_server_is_only_trusted_as_it_was_first_connected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let connecting = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    connecting.assert_ran_where(|process| process.command().starts_with("rclone rcat ") && pins(process));
    drop(connecting);
    let config = format!("{}{PINNED}\n", storage.decrypted()?);
    update!(storage {
        config: crypt::encrypt_string(&config)?
    })
    .await?;

    let impostor = process::fake()
        .with("rclone *", process::result().exit_code(1).error_output(ANOTHER_KEY))
        .prevent_stray_processes();
    check_storages().await?;
    assert!(
        !impostor.ran().iter().any(pins),
        "an hourly check trusted whatever answered"
    );
    storage.refresh().await?;
    assert_eq!(storage.decrypted()?, config);
    assert!(
        storage
            .failure
            .as_deref()
            .is_some_and(|failure| failure.starts_with("Kunci servernya berbeda dari sebelumnya.")),
        "{:?}",
        storage.failure
    );

    Ok(())
}

#[laravel::test]
async fn a_new_server_key_is_only_accepted_on_purpose(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    // With a password, and with Layer8's own key...
    for (name, password) in [("NAS A", Some("very-secret")), ("NAS B", None)] {
        let input = json!({ "name": name, "kind": "sftp", "host": "192.0.2.20", "port": 22, "username": "backup",
            "password": password, "folder": "layer8" });
        let connecting = working_place("{}");
        let mut storage = added(&app, &admin, input.clone()).await?;
        drop(connecting);
        let known = format!("{}{PINNED}\n", storage.decrypted()?);
        update!(storage {
            config: crypt::encrypt_string(&known)?
        })
        .await?;
        let url = format!("/backup-destinations/{}", storage.id);

        let _reinstalled = reinstalled_server();
        app.post(format!("{url}/check")).acting_as(&admin).await;
        app.put(&url).json(input).acting_as(&admin).await;
        storage.refresh().await?;
        assert_eq!(storage.decrypted()?, known, "a save believed another key");
        assert_eq!(
            storage.failure.as_deref(),
            Some("Kunci servernya berbeda dari sebelumnya.")
        );
        let page = app
            .get("/backup-destinations")
            .acting_as(&admin)
            .await
            .assert_ok()
            .assert_inertia();
        let changed = page
            .prop("new_host_keys")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert!(changed.contains(&Value::from(storage.id)), "{changed:?}");

        app.post(format!("{url}/host-key"))
            .acting_as(&User::factory().editor().create().await?)
            .await
            .assert_forbidden();
        app.post(format!("{url}/host-key"))
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
        storage.refresh().await?;
        let config = storage.decrypted()?;
        assert_eq!(storage.failure, None);
        assert!(config.contains(NEW_KEY) && !config.contains(PINNED), "{config}");
    }

    Ok(())
}

#[laravel::test]
async fn a_key_that_changed_before_the_update_can_be_accepted_too(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let connecting = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    drop(connecting);
    let failure = "Kunci servernya berbeda dari sebelumnya. (ssh: handshake failed: knownhosts: key mismatch)";
    update!(storage {
        failure: Some(failure.to_owned())
    })
    .await?;

    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("new_host_keys", json!([storage.id]));

    Ok(())
}

/// A server that nobody saw show another key yet isn't let in with whatever key it shows now.
#[laravel::test]
async fn a_server_key_is_only_accepted_while_the_server_shows_another(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let connecting = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    drop(connecting);
    let known = format!("{}{PINNED}\n", storage.decrypted()?);
    update!(storage {
        config: crypt::encrypt_string(&known)?
    })
    .await?;

    let _reinstalled = reinstalled_server();
    app.post(format!("/backup-destinations/{}/host-key", storage.id))
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("destination", "Tidak ada kunci baru")]);
    storage.refresh().await?;
    assert_eq!(storage.decrypted()?, known);

    Ok(())
}

#[laravel::test]
async fn a_new_server_key_is_not_accepted_where_nothing_answers(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let connecting = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    drop(connecting);
    let known = format!("{}{PINNED}\n", storage.decrypted()?);
    update!(storage {
        config: crypt::encrypt_string(&known)?,
        failure: Some("Kunci servernya berbeda dari sebelumnya.".to_owned())
    })
    .await?;

    let _gone = unreachable_place();
    app.post(format!("/backup-destinations/{}/host-key", storage.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["destination"]);
    storage.refresh().await?;
    assert_eq!(storage.decrypted()?, known);

    Ok(())
}

#[laravel::test]
async fn a_check_gives_up_within_half_a_minute(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let processes = working_place("{}");
    let storage = added(&app, &admin, nas()).await?;
    app.post(format!("/backup-destinations/{}/check", storage.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    let steps = checking(&processes);
    assert_eq!(steps.len(), 8);
    for step in &steps {
        let limit = step.timeout().map(|limit| *limit);
        assert!(
            limit.is_some_and(|limit| limit <= Duration::from_secs(30)),
            "{} {limit:?}",
            step.command()
        );
        assert_eq!(
            step.env("RCLONE_CONTIMEOUT"),
            Some(OsStr::new("10s")),
            "{}",
            step.command()
        );
        assert_eq!(step.env("RCLONE_RETRIES"), Some(OsStr::new("1")), "{}", step.command());
        assert_eq!(
            step.env("RCLONE_LOW_LEVEL_RETRIES"),
            Some(OsStr::new("1")),
            "{}",
            step.command()
        );
    }

    Ok(())
}

#[laravel::test]
async fn only_the_checks_own_file_skips_the_trash(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let processes = working_place("{}");
    added(&app, &admin, nas()).await?;

    for step in checking(&processes) {
        let skips_trash = step.env("RCLONE_DRIVE_USE_TRASH") == Some(OsStr::new("false"))
            && step.env("RCLONE_ONEDRIVE_HARD_DELETE") == Some(OsStr::new("true"));
        assert_eq!(
            skips_trash,
            step.command().starts_with("rclone deletefile "),
            "{}",
            step.command()
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_storage_is_checked_once_at_a_time(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let storage = added(&app, &admin, nas()).await?;
    drop(working);
    let processes = working_place("{}");

    let running = check_lock(&storage)?;
    assert!(running.acquire().await?);
    check_storages().await?;
    processes.assert_nothing_ran();

    // A click while the other check runs waits for it, and tells what it found...
    let check = format!("/backup-destinations/{}/check", storage.id);
    let (clicked, released) = tokio::join!(async { app.post(&check).acting_as(&admin).await }, async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        running.release().await
    });
    released?;
    clicked.assert_valid(&[]);
    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn saves_and_logins_wait_for_a_running_check(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let nas = added(&app, &admin, nas()).await?;
    let _social = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let started = app
        .post("/backup-destinations")
        .json(drive("backups_only"))
        .acting_as(&admin)
        .await;
    let drive = BackupDestination::query()
        .order_by(BackupDestination::id.desc())
        .first_or_fail()
        .await?;
    drop(working);

    let tried = Arc::new(Mutex::new(Vec::new()));
    let noted = tried.clone();
    let _processes = otherwise_working(process::fake().with("rclone rcat *", move |_: &Invocation| {
        noted.lock().unwrap().push(Instant::now());
        process::result()
    }));
    let save = app
        .put(format!("/backup-destinations/{}", nas.id))
        .json(self::nas())
        .acting_as(&admin);
    let login = app
        .get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&started);

    for (storage, request) in [(&nas, save), (&drive, login)] {
        let running = check_lock(storage)?;
        assert!(running.acquire().await?);
        let (answered, released) = tokio::join!(request, async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let at = Instant::now();
            running.release().await.map(|_| at)
        });
        let released = released?;
        answered.assert_valid(&[]);
        let tried = tried.lock().unwrap().drain(..).collect::<Vec<_>>();
        assert!(
            !tried.is_empty() && tried.iter().all(|at| *at >= released),
            "{} tried during a check",
            storage.name
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_check_that_began_before_a_new_login_keeps_the_new_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let login = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let started = app
        .post("/backup-destinations")
        .json(drive("all_files"))
        .acting_as(&admin)
        .await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await;
    let mut loaded_by_the_check = BackupDestination::query().first_or_fail().await?;

    let wish = json!({ "name": "Drive", "kind": "drive", "access": "backups_only", "folder": "layer8",
        "client_id": "client" });
    let asked = app
        .put(format!("/backup-destinations/{}", loaded_by_the_check.id))
        .json(wish)
        .acting_as(&admin)
        .await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&asked)
        .await;
    drop((working, login));

    // The check's `rclone` renews the login that it was given, as it does once its hour is over...
    let _renewing = otherwise_working(process::fake().with("rclone rcat *", |process: &Invocation| {
        let file = process.env("RCLONE_CONFIG").expect("the settings");
        let config = std::fs::read_to_string(file).expect("the settings are read");
        std::fs::write(
            file,
            config.replace("\"access_token\":\"", "\"access_token\":\"renewed-"),
        )
        .expect("written");

        process::result()
    }));
    let checked = check_destination(&mut loaded_by_the_check).await?;

    let storage = BackupDestination::query().first_or_fail().await?;
    let config = storage.decrypted()?;
    assert_eq!(checked, Checked::Recorded);
    assert_eq!(storage.access, Access::BackupsOnly);
    assert!(config.contains("\nscope = drive.file\n"), "{config}");
    assert!(config.contains("\"access_token\":\"renewed-"), "{config}");

    Ok(())
}

#[laravel::test]
async fn a_server_that_refuses_is_unreachable_on_any_system(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let working = working_place("{}");
    let mut storage = added(&app, &admin, nas()).await?;
    drop(working);

    for refused in [
        "connect: connection refused",
        "connectex: No connection could be made because the target machine actively refused it.",
    ] {
        let _refusing = process::fake()
            .with(
                "rclone *",
                process::result().exit_code(1).error_output(format!(
                    "CRITICAL: Failed to create file system for \"layer8:layer8\": NewFs: couldn't connect SSH: \
                     dial tcp 192.0.2.20:22: {refused}"
                )),
            )
            .prevent_stray_processes();
        check_destination(&mut storage).await?;
        let failure = storage.failure.clone().unwrap_or_default();
        assert!(failure.starts_with("Tidak bisa dihubungi."), "{failure}");
    }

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
async fn a_drive_for_all_files_is_only_browsed_once_logged_in(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _working = working_place("{}");
    let started = app
        .post("/backup-destinations")
        .json(drive("all_files"))
        .acting_as(&admin)
        .await;
    let mut storage = BackupDestination::query().first_or_fail().await?;
    assert_eq!(storage.access, Access::AllFiles);
    assert!(!storage.may_browse());

    let _login = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await;
    storage.refresh().await?;
    assert!(storage.may_browse());

    Ok(())
}

#[laravel::test]
async fn a_mode_chosen_before_the_first_login_is_kept(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _working = working_place("{}");
    let mut storage = {
        let _refused = social::fake().denied(Provider::GOOGLE);
        added(&app, &admin, drive("backups_only")).await?
    };
    let url = format!("/backup-destinations/{}", storage.id);
    let wish = json!({ "name": "Drive", "kind": "drive", "access": "all_files", "folder": "layer8",
        "client_id": "client" });
    app.put(&url).json(wish).acting_as(&admin).await;
    storage.refresh().await?;
    assert_eq!(storage.access, Access::AllFiles);

    // Google is left without logging in, and the login comes later from the row...
    let _login = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let later = app.get(format!("{url}/authorization")).acting_as(&admin).await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&later)
        .await;
    storage.refresh().await?;
    assert_eq!(storage.access, Access::AllFiles);
    assert!(storage.decrypted()?.contains("\nscope = drive\n"));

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
async fn new_settings_wait_for_google_whatever_was_typed(app: Application) -> laravel::Result<()> {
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
    drop(login);
    let mut storage = BackupDestination::query().first_or_fail().await?;
    let url = format!("/backup-destinations/{}", storage.id);
    let wish = json!({ "name": "Drive kantor", "kind": "drive", "access": "all_files", "folder": "backups",
        "client_id": "client-2", "client_secret": "another-secret" });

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
    let config = storage.decrypted()?;
    assert_eq!(
        (storage.name.as_str(), storage.access),
        ("Drive kantor", Access::BackupsOnly)
    );
    assert_eq!(storage.folder, "layer8");
    assert!(config.contains("\nscope = drive.file\n"), "{config}");
    assert!(config.contains("\nclient_id = client\n"), "{config}");
    assert!(config.contains("\ntoken = "), "{config}");
    assert!(storage.checked_at.is_some());

    let _agreed = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let asked = app.put(&url).json(wish).acting_as(&admin).await;
    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&asked)
        .await;
    storage.refresh().await?;
    let config = storage.decrypted()?;
    assert_eq!((storage.access, storage.folder.as_str()), (Access::AllFiles, "backups"));
    assert!(config.contains("\nscope = drive\n"), "{config}");
    assert!(config.contains("\nclient_id = client-2\n"), "{config}");
    assert_eq!(storage.settings["client_id"], "client-2");

    Ok(())
}

#[laravel::test]
async fn a_login_for_a_removed_storage_goes_back_quietly(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let _processes = process::fake().prevent_stray_processes();
    let _login = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let started = app
        .post("/backup-destinations")
        .json(drive("backups_only"))
        .acting_as(&admin)
        .await;
    BackupDestination::query().first_or_fail().await?.delete().await?;

    app.get("/auth/google/callback")
        .acting_as(&admin)
        .with_cookies_from(&started)
        .await
        .assert_redirect_to("/backup-destinations");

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
        .assert_redirect_to("/backup-destinations");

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
        (problem.subject.as_str(), problem.label.as_str()),
        (format!("backup_destination:{}", storage.id).as_str(), "NAS")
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
            .has_count("admin_problems", count);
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

#[laravel::test]
async fn polling_transfers_does_not_reload_the_directory(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let admin = User::factory().create().await?;
    let storage = create!(BackupDestination {
        name: "Arsip",
        kind: DestinationKind::S3,
        config: ""
    })
    .await?;
    let show = format!("/backup-destinations/{}", storage.id);

    app.get("/backup-destinations")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has("directory");
    let page = app.get(show.as_str()).acting_as(&admin).await.assert_inertia();
    page.has("directory").has("transfers");
    page.reload_only(&["transfers"])
        .await
        .has("transfers")
        .missing("directory");
    page.reload_only(&["directory"]).await.has("directory");

    Ok(())
}
