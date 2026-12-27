use std::sync::LazyLock;

use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use regex::Regex;

use crate::actions::backup_plans::describe_plan;
use crate::jobs::{BackUp, TestBackup};
use crate::models::{
    Backup, BackupDestination, BackupFile, BackupPlace, BackupPlan, BackupStatus, Change, ChangeAction, ComputeNode,
    DataResource, DataStore, Engine, ServerConnection, SshKey,
};
use crate::sources::{FoundDatabase, dump_script, find_databases, restore_script};
use crate::support::rclone::Storage;
use crate::support::ssh::{Session, quote};

/// How often a plan's backups are tried out.
const TEST_EVERY_DAYS: i64 = 30;

/// The name that a backup of a database gets in its folder: the database, when it began, and a number when two
/// names would be one, as [`Route::copy`] writes it.
static DUMP_NAME: LazyLock<Regex> = LazyLock::new(|| {
    let extensions = [Engine::Postgres, Engine::Mysql].map(|engine| regex::escape(engine.extension()));

    Regex::new(&format!(
        r"(?i)^(.+)-\d{{4}}-\d{{2}}-\d{{2}}-\d{{6}}(?:-\d+)?\.(?:{})$",
        extensions.join("|")
    ))
    .expect("the pattern is valid")
});

/// What it takes to copy between a server and a destination.
struct Route {
    plan: BackupPlan,
    store: DataStore,
    destination: BackupDestination,
    storage: Storage,
    session: Session,
    /// The databases that are there right now.
    databases: Vec<FoundDatabase>,
    /// The folder of the server in the destination.
    folder: String,
}

/// Starts a backup, unless one of this plan is already running.
pub async fn start_backup(plan: &BackupPlan) -> laravel::Result<bool> {
    let latest = plan.latest_backup().await?;

    if latest.is_some_and(|backup| backup.status == BackupStatus::Running) {
        return Ok(false);
    }

    let backup = Backup::start(plan).await?;
    BackUp { backup }.dispatch().await?;

    Ok(true)
}

pub async fn start_due_backups() -> laravel::Result<()> {
    for plan in BackupPlan::query().order_by(BackupPlan::id).get().await? {
        if plan.is_due(plan.latest_backup().await?.as_ref())? {
            start_backup(&plan).await?;
        }
    }

    Ok(())
}

pub async fn back_up(mut backup: Backup) -> laravel::Result<()> {
    let route = match open(&backup).await? {
        Ok(route) => route,
        Err(failure) => return finish(&mut backup, Some(failure)).await,
    };
    let mut failures = Vec::new();

    if route.databases.is_empty() {
        failures.push(lang::get!("There are no databases to back up."));
    } else if let Some(server) = route.folder.split('/').next() {
        BackupPlace::remember(route.destination.id, server).await?;
    }

    for database in &route.databases {
        match route.copy(&backup, database).await {
            Ok(file) => {
                let mut files = backup.files.clone();
                files.0.push(file);
                update!(backup { files }).await?;
            }
            Err(failure) => failures.push(format!("{}: {failure}", database.name)),
        }
    }

    record_databases(&route).await?;
    let is_complete = failures.is_empty();
    finish(&mut backup, (!is_complete).then(|| failures.join("\n"))).await?;

    if is_complete {
        delete_expired(&route, &backup).await?;

        if route.plan.tests_restores && is_test_due(&route.plan).await? {
            start_test(backup).await?;
        }
    }

    route.keep_config().await
}

/// Tries a backup out, unless that's happening already.
pub async fn start_test(mut backup: Backup) -> laravel::Result<()> {
    if backup.is_testing {
        return Ok(());
    }

    update!(backup { is_testing: true }).await?;
    TestBackup { backup }.dispatch().await?;

    Ok(())
}

/// Restores every file of a backup, each into a temporary database next to the real one.
pub async fn test_backup(mut backup: Backup) -> laravel::Result<()> {
    let failures = match open(&backup).await? {
        Err(failure) => vec![failure],
        Ok(route) => {
            let mut failures = Vec::new();

            for file in &backup.files.0 {
                if let Err(failure) = route.try_out(file).await {
                    failures.push(format!("{}: {failure}", file.database));
                }
            }
            route.keep_config().await?;

            failures
        }
    };
    let has_passed = failures.is_empty();
    finish_test(&mut backup, (!has_passed).then(|| failures.join("\n"))).await?;

    if has_passed {
        let plan = BackupPlan::find_or_fail(backup.backup_plan_id).await?;
        let mut store = DataStore::find_or_fail(plan.data_store_id).await?;
        let today = laravel::now().in_tz(&plan.timezone)?.date();
        update!(store {
            last_restore_test: today
        })
        .await?;
    }

    Ok(())
}

/// Records that a backup didn't get to its end, such as when the computer was turned off.
pub async fn fail_backup(mut backup: Backup, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(backup = backup.id, %error, "a backup was interrupted");

    finish(
        &mut backup,
        Some(lang::get!("It was interrupted before it was finished.")),
    )
    .await
}

pub async fn fail_test(mut backup: Backup, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(backup = backup.id, %error, "trying out a backup was interrupted");

    finish_test(
        &mut backup,
        Some(lang::get!("It was interrupted before it was finished.")),
    )
    .await
}

async fn finish_test(backup: &mut Backup, failure: Option<String>) -> laravel::Result<()> {
    update!(backup {
        is_testing: false,
        tested_at: laravel::now().timestamp(),
        test_failure: failure,
    })
    .await
}

async fn finish(backup: &mut Backup, failure: Option<String>) -> laravel::Result<()> {
    update!(backup {
        status: if failure.is_none() {
            BackupStatus::Succeeded
        } else {
            BackupStatus::Failed
        },
        failure,
        finished_at: laravel::now().timestamp(),
    })
    .await
}

async fn open(backup: &Backup) -> laravel::Result<Result<Route, String>> {
    let plan = BackupPlan::find_or_fail(backup.backup_plan_id).await?;
    let server = ComputeNode::find_or_fail(plan.compute_node_id).await?;
    let connection = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .first()
        .await?;
    let Some(connection) = connection else {
        return Ok(Err(lang::get!(":name isn't connected over SSH.", name = server.name)));
    };

    let login = connection.login();
    let private_key = SshKey::current().await?.decrypted()?;
    let found = match find_databases(&login, &private_key).await {
        Ok(found) => found,
        Err(failure) => return Ok(Err(failure.explain_server(&server.name))),
    };

    let place = plan.place();
    let Some(found) = found.into_iter().find(|store| store.place == place) else {
        return Ok(Err(lang::get!(
            ":engine wasn't found on :server.",
            engine = plan.engine.name(),
            server = server.name
        )));
    };

    if found.version.is_none() {
        return Ok(Err(lang::get!(
            ":engine didn't let Layer8 in on :server.",
            engine = plan.engine.name(),
            server = server.name
        )));
    }

    let destination = BackupDestination::find_or_fail(backup.backup_destination_id).await?;
    let store = DataStore::find_or_fail(plan.data_store_id).await?;

    Ok(Ok(Route {
        storage: Storage::open(&destination.decrypted()?, &destination.folder)?,
        session: Session::open(&login, &private_key)?,
        databases: found.databases,
        folder: format!("{}/{}", file_name(&server.name), file_name(&store.name)),
        plan,
        store,
        destination,
    }))
}

impl Route {
    async fn copy(&self, backup: &Backup, database: &FoundDatabase) -> Result<BackupFile, String> {
        let started_at = backup
            .started_at
            .in_tz(&self.plan.timezone)
            .map_err(|error| error.to_string())?;
        let name = file_name(&database.name);
        let stem = format!(
            "{}/{name}/{name}-{}",
            self.folder,
            started_at.strftime("%Y-%m-%d-%H%M%S")
        );
        let extension = self.plan.engine.extension();
        let mut path = format!("{stem}.{extension}");

        // Names that are only different in case or punctuation would replace each other...
        for number in 2.. {
            if !backup.files.0.iter().any(|file| file.path.eq_ignore_ascii_case(&path)) {
                break;
            }

            path = format!("{stem}-{number}.{extension}");
        }

        let script = dump_script(&self.plan.place(), &database.name);
        let size = self.storage.receive(self.command(&script), &path).await?;

        Ok(BackupFile {
            database: database.name.clone(),
            path,
            size,
        })
    }

    async fn try_out(&self, file: &BackupFile) -> Result<(), String> {
        let script = restore_script(&self.plan.place(), &file.database);
        let tables = self.storage.send(&file.path, self.command(&script)).await?;

        match tables.trim().parse::<u64>() {
            Ok(_) => Ok(()),
            Err(_) => Err(lang::get!("The restored database couldn't be read.")),
        }
    }

    fn command(&self, script: &str) -> Vec<String> {
        self.session.command(&format!("sh -c {}", quote(script)))
    }

    /// Keeps what `rclone` changed in its settings, such as a renewed login.
    async fn keep_config(self) -> laravel::Result<()> {
        let mut destination = self.destination;

        destination.keep_config(&self.storage).await
    }
}

/// Adds databases to the inventory that weren't there yet.
async fn record_databases(route: &Route) -> laravel::Result<()> {
    let known: Vec<String> = DataResource::query()
        .filter(DataResource::store_id.eq(route.store.id))
        .pluck(DataResource::name)
        .await?;

    for database in route
        .databases
        .iter()
        .filter(|database| !known.contains(&database.name))
    {
        let resource = create!(DataResource {
            store_id: route.store.id,
            name: &database.name,
            kind: "database",
        })
        .await?;
        let summary = lang::get!(
            ":name was added from :source.",
            name = database.name,
            source = route.store.name
        );
        Change::record(&resource, ChangeAction::Create, summary).await?;
    }

    describe_plan(&route.plan).await
}

/// Deletes backups that were kept long enough, but never the one that was just made.
async fn delete_expired(route: &Route, latest: &Backup) -> laravel::Result<()> {
    let expiry = (laravel::now() - route.plan.keep_days.days()).timestamp();
    let expired = Backup::query()
        .filter(Backup::backup_plan_id.eq(route.plan.id))
        .filter(Backup::backup_destination_id.eq(route.destination.id))
        .filter(Backup::started_at.lt(expiry))
        .filter(Backup::id.ne(latest.id))
        .get()
        .await?;

    for backup in expired {
        let mut is_deleted = true;

        for file in &backup.files.0 {
            if let Err(failure) = route.storage.delete(&file.path).await {
                tracing::warn!(path = file.path, failure, "an expired backup couldn't be deleted");
                is_deleted = false;
            }
        }

        if is_deleted {
            backup.delete().await?;
        }
    }

    if let Err(failure) = route.storage.tidy(&route.folder).await {
        tracing::warn!(folder = route.folder, failure, "leftovers couldn't be deleted");
    }

    Ok(())
}

async fn is_test_due(plan: &BackupPlan) -> laravel::Result<bool> {
    let recently = (laravel::now() - TEST_EVERY_DAYS.days()).timestamp();
    let was_tested = Backup::query()
        .filter(Backup::backup_plan_id.eq(plan.id))
        .filter(Backup::tested_at.gt(recently))
        .filter(Backup::test_failure.is_null())
        .exists()
        .await?;

    Ok(!was_tested)
}

/// Whether a file has the name that a backup of a database gets, in the folder of that database. It tells a
/// backup that Layer8 forgot about, such as of a plan that was removed before Layer8 remembered its folders.
pub(crate) fn is_dump(folder: &str, name: &str) -> bool {
    DUMP_NAME
        .captures(name)
        .is_some_and(|found| found[1].eq_ignore_ascii_case(folder))
}

/// Makes a name safe to use as a file's, at every kind of destination.
pub(crate) fn file_name(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|character: char| !character.is_alphanumeric() && !matches!(character, '_' | '.'))
        .filter(|word| !word.is_empty())
        .collect();

    words.join("-").trim_matches('.').to_owned()
}
