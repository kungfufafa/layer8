use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use app::actions::start_due_backups;
use app::graph::{Graph, ProblemCode};
use app::models::{
    Backup, BackupDestination, BackupPlace, BackupPlan, BackupStatus, ComputeCategory, ComputeNode, DataResource,
    DataStore, DnsRecord, ServerConnection, Subdomain, User,
};
use app::sources::Specs;
use laravel::auth::social::{self, Provider};
use laravel::model::{create, update};
use laravel::process::{self, FakeResult, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const FOUND: &str = "store\tpostgres\t17.2
database\t1000\tshop
database\t2000\tOld Shop
container\tblog
store\tmysql\t11.4.2-MariaDB
database\t3000\tblog
container\tclosed
locked\tmysql
";

/// The files at a place for backups, by their path.
type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

fn arguments(process: &Invocation) -> Vec<String> {
    let arguments = process.arguments().iter();

    arguments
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

/// Copies between a server and a place for backups, and restores whatever is a copy.
fn copy(files: &Files, process: &Invocation) -> FakeResult {
    let arguments = arguments(process);
    let [_, script, _, _, target, notes, command @ ..] = &arguments[..] else {
        panic!("unexpected: {}", process.command());
    };
    assert_eq!(command[0], "ssh");
    std::fs::write(format!("{notes}/status"), "0\n").expect("the notes can be written");
    let mut files = files.lock().unwrap();

    if script.contains(" rcat ") {
        files.insert(target.clone(), b"copy".to_vec());
        process::result()
    } else if files[target] == b"copy" {
        process::result().output("2\n")
    } else {
        process::result().exit_code(1).error_output("the file is damaged")
    }
}

fn servers_and_files(files: &Files) -> ProcessFake {
    servers_and_files_at(files, "rclone")
}

/// Copies with the `rclone` at this path.
fn servers_and_files_at(files: &Files, program: &str) -> ProcessFake {
    let (copied, kept) = (files.clone(), files.clone());

    process::fake()
        .with("ssh *", FOUND)
        .with("sh *", move |process: &Invocation| copy(&copied, process))
        .with(&format!("{program} *"), move |process: &Invocation| {
            rclone(&kept, process)
        })
        .prevent_stray_processes()
}

fn rclone_elsewhere() -> Application {
    app::testing::configure()
        .with_env("RCLONE_PATH", "/opt/rclone/bin/rclone")
        .create()
}

fn bucket() -> Value {
    json!({ "name": "R2", "kind": "s3", "endpoint": "https://account.r2.cloudflarestorage.com", "folder": "backups/layer8/",
        "access_key_id": "key-id", "secret_access_key": "very-secret" })
}

fn schedule(destination: u64) -> Value {
    json!({ "backup_destination_id": destination, "frequency": "daily", "hour": 2, "timezone": "Asia/Jakarta",
        "keep_days": 7, "tests_restores": true })
}

async fn connected_server() -> laravel::Result<ComputeNode> {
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

    Ok(server)
}

async fn destination(app: &Application, user: &User) -> laravel::Result<BackupDestination> {
    app.post("/backup-destinations")
        .json(bucket())
        .acting_as(user)
        .await
        .assert_valid(&[]);

    BackupDestination::query().first_or_fail().await
}

/// Backs up the PostgreSQL databases of a server, for the first time.
async fn plan(app: &Application, user: &User) -> laravel::Result<BackupPlan> {
    let server = connected_server().await?;
    let destination = destination(app, user).await?;

    app.post("/backup-plans")
        .json(json!({
            "stores": [{ "compute_node_id": server.id, "engine": "postgres", "container": null, "kind": "postgresql" }],
            "schedule": schedule(destination.id),
        }))
        .acting_as(user)
        .await
        .assert_valid(&[]);

    BackupPlan::query().first_or_fail().await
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

#[laravel::test]
async fn a_destination_must_work_and_keeps_its_secrets(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    {
        let _refusing = process::fake().with(
            "rclone *",
            process::result()
                .exit_code(1)
                .error_output("2026/12/23 ERROR : .layer8-check: StatusCode: 403, api error SignatureDoesNotMatch: No"),
        );
        app.post("/backup-destinations")
            .json(bucket())
            .acting_as(&user)
            .await
            .assert_invalid(&["destination"]);
        assert_eq!(BackupDestination::query().count().await?, 0);
    }

    let files = Files::default();
    let _processes = servers_and_files(&files);
    let mut destination = destination(&app, &user).await?;
    assert!(destination.checked_at.is_some());
    assert!(!destination.config.contains("very-secret"));
    assert!(destination.decrypted()?.contains("secret_access_key = very-secret"));
    assert!(destination.decrypted()?.contains("provider = Cloudflare"));
    assert!(files.lock().unwrap().is_empty());

    for page in ["/backups", "/backup-destinations"] {
        let page = app.get(page).acting_as(&user).await;
        page.assert_ok();
        assert!(!page.text().contains("very-secret"));
    }

    // A new name doesn't need the secret again, but another address does...
    let mut change = bucket();
    change["secret_access_key"] = Value::Null;
    change["name"] = json!("Cloudflare");
    let url = format!("/backup-destinations/{}", destination.id);
    app.put(&url)
        .json(change.clone())
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    destination.refresh().await?;
    assert_eq!(destination.name, "Cloudflare");

    change["endpoint"] = json!("https://example.com");
    app.put(&url)
        .json(change)
        .acting_as(&user)
        .await
        .assert_invalid(&["secret_access_key"]);

    Ok(())
}

#[laravel::test]
async fn anything_else_that_rclone_knows_works_unless_it_runs_programs(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let processes = servers_and_files(&Files::default());
    let input = |config: &str| json!({ "name": "Other", "kind": "other", "folder": "layer8", "config": config });

    for config in [
        "type = dropbox",
        "[one]\ntype = dropbox\n[two]\ntype = dropbox",
        "[server]\ntype = sftp\nssh = touch /tmp/harm",
        "[server]\ntype = webdav\nBearer_Token_Command = touch /tmp/harm",
        "[server]\ntype = local\nglobal.metadata_mapper = touch /tmp/harm",
        "[server]\ntype = alias\nremote = :sftp,host=h,ssh='touch /tmp/harm':x",
    ] {
        app.post("/backup-destinations")
            .json(input(config))
            .acting_as(&user)
            .await
            .assert_invalid(&["config"]);
    }

    app.post("/backup-destinations")
        .json(input(
            "[box]\ntype = dropbox\ntoken = {}\n\n[encrypted]\ntype = crypt\nremote = box:backups",
        ))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    processes.assert_ran("rclone rcat encrypted:layer8/.layer8-check");

    Ok(())
}

#[laravel::test]
async fn settings_name_every_place_that_they_lead_to(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let processes = servers_and_files(&Files::default());
    let input = |config: &str| json!({ "name": "Tersegel", "kind": "other", "folder": "", "config": config });

    for config in [
        "[layer8]\ntype = crypt\nremote = :sftp,host=nas.example,user=cadangan:arsip\npassword = x",
        "[n]\ntype = sftp\nhost = nas.example\n\n[layer8]\ntype = crypt\nremote = n:arsip\npassword = x",
        "[nas]\ntype = sftp\nhost = nas.example\n\n[layer8]\ntype = union\nupstreams = nas:a :sftp,host=nas.example:b",
        "[layer8]\ntype = combine\nupstreams = arsip=:s3,provider=AWS:ember",
    ] {
        app.post("/backup-destinations")
            .json(input(config))
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[(
                "config",
                "Tulis tempat yang dituju remote atau upstreams sebagai bagian tersendiri",
            )]);
    }
    assert_eq!(BackupDestination::query().count().await?, 0);

    app.post("/backup-destinations")
        .json(input(
            "[nas]\ntype = sftp\nhost = nas.example\n\n[layer8]\ntype = crypt\nremote = nas:arsip\npassword = x",
        ))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    processes.assert_ran("rclone rcat layer8:.layer8-check");

    Ok(())
}

#[laravel::test]
async fn databases_are_found_on_connected_servers(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    plan(&app, &user).await?;

    app.get("/backups")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("Backups/Index")
        .missing("found")
        .reload_only(&["found"])
        .await
        .has_count("found.0.stores", 3)
        .equals("found.0.stores.0.databases.1.name", "Old Shop")
        .equals("found.0.stores.0.is_planned", true)
        .equals("found.0.stores.1.container", "blog")
        .equals("found.0.stores.1.kind", "mariadb")
        .equals("found.0.stores.1.is_planned", false)
        .equals("found.0.stores.2.version", Value::Null);

    Ok(())
}

#[laravel::test(app = rclone_elsewhere)]
async fn the_rclone_that_is_set_up_does_everything(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let processes = servers_and_files_at(&Files::default(), "/opt/rclone/bin/rclone");

    plan(&app, &user).await?;

    processes.assert_ran("/opt/rclone/bin/rclone rcat layer8:backups/layer8/.layer8-check");
    processes.assert_ran_where(|process: &Invocation| {
        process.program() == "sh" && arguments(process)[3] == "/opt/rclone/bin/rclone"
    });
    assert_eq!(Backup::query().first_or_fail().await?.status, BackupStatus::Succeeded);

    Ok(())
}

#[laravel::test]
async fn databases_are_backed_up_and_the_backup_is_tried_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let files = Files::default();
    let processes = servers_and_files(&files);
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let plan = plan(&app, &user).await?;
    // Backups keep their own patience, which is longer than a check's...
    processes.assert_ran_where(|process| {
        process.command().starts_with("sh ")
            && process.timeout().is_none()
            && process.env("RCLONE_RETRIES") == Some(std::ffi::OsStr::new("2"))
            && process.env("RCLONE_CONTIMEOUT") == Some(std::ffi::OsStr::new("20s"))
    });

    let paths = [
        "vps-1/PostgreSQL-vps-1/shop/shop-2026-12-23-100000.dump",
        "vps-1/PostgreSQL-vps-1/Old-Shop/Old-Shop-2026-12-23-100000.dump",
    ];
    let backup = Backup::query().first_or_fail().await?;
    assert_eq!(backup.status, BackupStatus::Succeeded);
    assert!(backup.files.0.iter().map(|file| file.path()).eq(paths));
    assert!(backup.files.0.iter().all(|file| file.size() == 4));
    assert!(backup.tested_at.is_some() && backup.test_failure.is_none() && !backup.is_testing);
    let kept: Vec<_> = files.lock().unwrap().keys().cloned().collect();
    assert_eq!(
        kept,
        [paths[1], paths[0]].map(|path| format!("layer8:backups/layer8/{path}"))
    );

    let store = DataStore::find_or_fail(plan.data_store_id).await?;
    assert_eq!(store.name, "PostgreSQL (vps-1)");
    assert_eq!(store.backup_target.as_deref(), Some("R2"));
    assert_eq!(store.last_restore_test, Some("2026-12-23".parse()?));
    assert_eq!(DataResource::query().count().await?, 2);

    let download = app
        .get(format!("/backups/{}/files/1", backup.id))
        .acting_as(&user)
        .await;
    download.assert_ok().assert_download("Old-Shop-2026-12-23-100000.dump");
    assert_eq!(download.text().trim_end(), "copy");
    app.get(format!("/backups/{}/files/2", backup.id))
        .acting_as(&user)
        .await
        .assert_not_found();

    // The files stay when it's no longer backed up, and so does where they are...
    app.delete(format!("/backup-plans/{}", plan.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(files.lock().unwrap().len(), 2);
    let remembered: Vec<_> = BackupPlace::query()
        .get()
        .await?
        .into_iter()
        .map(|place| (place.backup_destination_id, place.path))
        .collect();
    assert_eq!(remembered, [(plan.backup_destination_id, "vps-1".to_owned())]);
    assert_eq!(DataStore::find_or_fail(store.id).await?.backup_target, None);

    Ok(())
}

#[laravel::test]
async fn a_backup_that_fails_is_a_problem_until_it_works_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let files = Files::default();
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let plan = {
        let _processes = servers_and_files(&files);
        plan(&app, &user).await?
    };
    let store = plan.data_store_id;

    app.travel_to(at("2026-12-23T19:00:00Z"));
    {
        let _refusing = process::fake().with(
            "ssh *",
            process::result()
                .exit_code(255)
                .error_output("Permission denied (publickey)."),
        );
        start_due_backups().await?;
        assert!(problems(store).await?.contains(&ProblemCode::BackupFailed));

        app.travel(30.minutes());
        start_due_backups().await?;
        assert_eq!(Backup::query().count().await?, 2);
    }

    let _processes = servers_and_files(&files);
    app.travel(30.minutes());
    start_due_backups().await?;
    assert_eq!(Backup::query().count().await?, 3);
    assert!(!problems(store).await?.contains(&ProblemCode::BackupFailed));

    // A copy can also turn out to be damaged when it's tried out...
    for contents in files.lock().unwrap().values_mut() {
        contents.clear();
    }
    let latest = plan.latest_backup().await?.expect("there's a backup");
    app.post(format!("/backups/{}/test", latest.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert!(problems(store).await?.contains(&ProblemCode::RestoreFailed));

    Ok(())
}

#[laravel::test]
async fn backups_follow_their_schedule(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    // This is a Wednesday, at ten in the morning in Jakarta...
    app.travel_to(at("2026-12-23T03:00:00Z"));
    let mut plan = plan(&app, &user).await?;
    let latest = plan.latest_backup().await?;

    for (frequency, not_yet, due) in [
        ("hourly", "2026-12-23T03:59:59Z", "2026-12-23T04:00:00Z"),
        ("daily", "2026-12-23T18:59:59Z", "2026-12-23T19:00:00Z"),
        ("weekly", "2026-12-26T18:59:59Z", "2026-12-26T19:00:00Z"),
        // It's caught up on when nothing was running at the time...
        ("daily", "2026-12-23T18:00:00Z", "2026-12-25T12:34:56Z"),
    ] {
        let mut input = schedule(plan.backup_destination_id);
        input["frequency"] = json!(frequency);
        app.travel_to(at("2026-12-23T03:00:00Z"));
        app.put(format!("/backup-plans/{}", plan.id))
            .json(input)
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        plan.refresh().await?;

        app.travel_to(at(not_yet));
        assert!(!plan.is_due(latest.as_ref())?, "{frequency} at {not_yet}");
        app.travel_to(at(due));
        assert!(plan.is_due(latest.as_ref())?, "{frequency} at {due}");
    }

    Ok(())
}

#[laravel::test]
async fn old_backups_are_deleted_once_three_newer_ones_succeeded(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let files = Files::default();
    app.travel_to(at("2026-12-01T03:00:00Z"));
    let first = {
        let _processes = servers_and_files(&files);
        plan(&app, &user)
            .await?
            .latest_backup()
            .await?
            .expect("there's a backup")
    };

    app.travel_to(at("2026-12-20T03:00:00Z"));
    {
        let _refusing = process::fake().with("ssh *", process::result().exit_code(255));
        start_due_backups().await?;
        assert_eq!(files.lock().unwrap().len(), 2);
    }

    let processes = servers_and_files(&files);
    for moment in ["2026-12-20T05:00:00Z", "2026-12-21T03:00:00Z"] {
        app.travel_to(at(moment));
        start_due_backups().await?;
        assert!(Backup::find(first.id).await?.is_some(), "at {moment}");
    }

    app.travel_to(at("2026-12-22T03:00:00Z"));
    start_due_backups().await?;
    assert!(Backup::find(first.id).await?.is_none());
    // Only the file of a check skips the trash of a Drive or a OneDrive, never a backup...
    assert!(!processes.ran().iter().any(|process| {
        process.env("RCLONE_DRIVE_USE_TRASH").is_some() || process.env("RCLONE_ONEDRIVE_HARD_DELETE").is_some()
    }));
    assert_eq!(Backup::query().count().await?, 4);
    let files = files.lock().unwrap();
    assert_eq!(files.len(), 6);
    assert!(files.keys().all(|path| !path.contains("2026-12-01")));

    Ok(())
}

#[laravel::test]
async fn google_drive_is_ready_after_logging_in(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    let input = json!({ "name": "Drive", "kind": "drive", "folder": "layer8", "client_id": "client",
        "client_secret": "very-secret" });

    {
        let social = social::fake().denied(Provider::GOOGLE);
        let started = app.post("/backup-destinations").json(input).acting_as(&user).await;
        social.assert_redirected(Provider::GOOGLE);
        app.get("/auth/google/callback")
            .acting_as(&user)
            .with_cookies_from(&started)
            .await
            .assert_redirect_to("/backup-destinations");
    }
    let mut destination = BackupDestination::query().first_or_fail().await?;
    assert_eq!(destination.checked_at, None);

    let _social = social::fake().with(Provider::GOOGLE, social::User::fake("google-123"));
    let again = app
        .get(format!("/backup-destinations/{}/authorization", destination.id))
        .acting_as(&user)
        .await;
    app.get("/auth/google/callback")
        .acting_as(&user)
        .with_cookies_from(&again)
        .await
        .assert_redirect_to("/backup-destinations");
    destination.refresh().await?;
    assert!(destination.checked_at.is_some());
    assert!(destination.decrypted()?.contains("\ntoken = {\"access_token\":"));

    Ok(())
}

#[laravel::test]
async fn a_destination_stays_while_it_is_used(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    let plan = plan(&app, &user).await?;
    let url = format!("/backup-destinations/{}", plan.backup_destination_id);

    app.delete(&url).acting_as(&user).await.assert_invalid(&["destination"]);

    app.delete(format!("/backup-plans/{}", plan.id)).acting_as(&user).await;
    app.delete(&url).acting_as(&user).await.assert_valid(&[]);
    assert_eq!(BackupDestination::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn an_interrupted_backup_is_not_left_running(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    let plan = plan(&app, &user).await?;
    let mut backup = plan.latest_backup().await?.expect("there's a backup");
    update!(backup {
        status: BackupStatus::Running,
        is_testing: true
    })
    .await?;

    app.post("/backups")
        .json(json!({ "backup_plan_id": plan.id }))
        .acting_as(&user)
        .await
        .assert_invalid(&["backup_plan_id"]);

    let error = laravel::Error::msg("the computer was turned off");
    app::actions::fail_backup(backup.clone(), &error).await?;
    app::actions::fail_test(backup.clone(), &error).await?;
    backup.refresh().await?;
    assert_eq!(backup.status, BackupStatus::Failed);
    assert!(!backup.is_testing);

    Ok(())
}

#[laravel::test]
async fn a_backup_that_stays_on_the_server_is_a_problem(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _processes = servers_and_files(&Files::default());
    let plan = plan(&app, &user).await?;
    assert!(
        !problems(plan.data_store_id)
            .await?
            .contains(&ProblemCode::BackupSameServer)
    );

    let subdomain = create!(Subdomain::factory() { hostname: "files.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let mut destination = BackupDestination::query().first_or_fail().await?;

    for (settings, is_reported) in [
        (json!({ "host": "192.0.2.10", "port": 22 }), true),
        (json!({ "host": "192.0.2.99", "port": 22 }), false),
        (json!({ "endpoint": "https://files.example.com:9000" }), true),
        (json!({ "endpoint": "https://192.0.2.10:9000/minio" }), true),
        (json!({ "type": "dropbox" }), false),
    ] {
        update!(destination { settings: &settings }).await?;

        assert_eq!(
            problems(plan.data_store_id)
                .await?
                .contains(&ProblemCode::BackupSameServer),
            is_reported,
            "{settings}"
        );
    }

    // What a person adds to the destination of the plan counts too...
    update!(destination {
        settings: json!({ "host": "192.0.2.10", "port": 22 })
    })
    .await?;
    let mut store = DataStore::find_or_fail(plan.data_store_id).await?;
    let target = store.backup_target.clone().expect("a plan writes its destination down");

    for (target, is_reported) in [
        (target.clone(), true),
        ("lokal".to_owned(), true),
        (format!("{target}, disalin ke Google Drive"), false),
    ] {
        update!(store { backup_target: &target }).await?;

        assert_eq!(
            problems(plan.data_store_id)
                .await?
                .contains(&ProblemCode::BackupSameServer),
            is_reported,
            "{target}"
        );
    }

    // A server in a cloud doesn't know the public address that its own name leads to...
    update!(store { backup_target: &target }).await?;
    let specs = Specs {
        addresses: vec!["10.0.0.10".to_owned()],
        ..Specs::default()
    };
    let mut connection = ServerConnection::query().first_or_fail().await?;
    update!(connection {
        host: "db.example.com",
        port: 22u16,
        specs
    })
    .await?;
    let name = create!(Subdomain::factory() {
        hostname: "db.example.com"
    })
    .await?;
    create!(DnsRecord {
        subdomain: &name,
        record_type: "A",
        target: "203.0.113.30"
    })
    .await?;
    update!(destination {
        settings: json!({ "host": "db.example.com" })
    })
    .await?;
    assert!(
        problems(plan.data_store_id)
            .await?
            .contains(&ProblemCode::BackupSameServer)
    );

    Ok(())
}
