use std::sync::LazyLock;

use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use regex::Regex;

use crate::actions::backup_plans::describe_plan;
use crate::actions::{
    Aged, copy_after_backup, crypt_key, delete_copy, delete_files_at, end_stale_restores, expired, open_storage,
};
use crate::jobs::{BackUp, TestBackup};
use crate::models::{
    Backup, BackupCopy, BackupDestination, BackupFile, BackupFiles, BackupPlace, BackupPlan, BackupSource,
    BackupStatus, Change, ChangeAction, ComputeNode, CopyStatus, DataResource, DataStore, Engine, FileRestore,
    ServerConnection, SshKey,
};
use crate::sources::{
    COUNT_SCRIPT, FoundDatabase, Place, archive_failure, as_root, dump_script, entries, find_databases,
    nothing_to_archive, paths_archive_script, remark, restore_script, tar_failure, volume_archive_script,
};
use crate::support::rclone::{Storage, explain, stored};
use crate::support::ssh::{Login, Session, quote};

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

/// The name that an archive of files or of a volume gets in its folder: its data store and when it began.
static ARCHIVE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+)-\d{4}-\d{2}-\d{2}-\d{6}\.tar\.gz$").expect("the pattern is valid"));

/// What it takes to copy between a server and a destination.
struct Route {
    plan: BackupPlan,
    store: DataStore,
    destination: BackupDestination,
    storage: Storage,
    session: Session,
    /// The name of the server.
    server: String,
    /// The databases that are there right now, for a plan that backs up databases.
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

/// Starts the backups whose time has come, and ends the restores that nothing finishes anymore.
pub async fn start_due_backups() -> laravel::Result<()> {
    for plan in BackupPlan::query().order_by(BackupPlan::id).get().await? {
        if plan.is_due(plan.latest_backup().await?.as_ref())? {
            start_backup(&plan).await?;
        }
    }

    end_stale_restores().await
}

pub async fn back_up(mut backup: Backup) -> laravel::Result<()> {
    let route = match open(&backup, Side::First).await? {
        Ok(route) => route,
        Err(failure) => return finish(&mut backup, Some(failure)).await,
    };
    let failure = match &route.plan.source {
        BackupSource::Database(place) => route.dump(&mut backup, place).await?,
        BackupSource::Paths { paths, leave_out } => {
            route
                .archive(&mut backup, &paths_archive_script(paths, leave_out))
                .await?
        }
        BackupSource::Volume { name } => route.archive(&mut backup, &volume_archive_script(name)).await?,
    };

    record_databases(&route).await?;
    let is_complete = failure.is_none();
    finish(&mut backup, failure).await?;

    if is_complete {
        copy_after_backup(&backup, &route.plan).await?;
        delete_expired(&route).await?;

        if route.plan.tests_restores && is_test_due(&route.plan).await? {
            start_test(backup, Side::First).await?;
        }
    }

    route.keep_config().await
}

/// Where a backup is read from: its own storage, or the storage of its second copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    First,
    Copy,
}

/// Tries a backup out, unless that's happening already.
pub async fn start_test(mut backup: Backup, side: Side) -> laravel::Result<()> {
    if backup.is_testing {
        return Ok(());
    }

    update!(backup { is_testing: true }).await?;
    TestBackup { backup, side }.dispatch().await?;

    Ok(())
}

/// Tries out every file of a backup: a database is restored into a temporary one next to the real one, and an
/// archive is read back whole.
pub async fn test_backup(mut backup: Backup, side: Side) -> laravel::Result<()> {
    let plan = BackupPlan::find_or_fail(backup.backup_plan_id).await?;
    let failures = match &plan.source {
        BackupSource::Database(place) => try_out_dumps(&backup, side, place).await?,
        BackupSource::Paths { .. } | BackupSource::Volume { .. } => read_back(&backup, side).await?,
    };
    let has_passed = failures.is_empty();
    let failure = (!has_passed).then(|| match side {
        Side::First => failures.join("\n"),
        Side::Copy => lang::get!("From the second copy: :failure", failure = failures.join("\n")),
    });
    finish_test(&mut backup, failure).await?;

    if has_passed {
        let mut store = DataStore::find_or_fail(plan.data_store_id).await?;
        let today = laravel::now().in_tz(&plan.timezone)?.date();
        update!(store {
            last_restore_test: today
        })
        .await?;
    }

    Ok(())
}

async fn try_out_dumps(backup: &Backup, side: Side, place: &Place) -> laravel::Result<Vec<String>> {
    let route = match open(backup, side).await? {
        Ok(route) => route,
        Err(failure) => return Ok(vec![failure]),
    };
    let mut failures = Vec::new();

    for file in &backup.files.0 {
        if let BackupFile::Dump { database, path, .. } = file
            && let Err(failure) = route.try_out(place, database, path).await
        {
            failures.push(format!("{database}: {failure}"));
        }
    }
    route.keep_config().await?;

    Ok(failures)
}

/// Reads every archive of a backup back from its storage, on this computer, and counts what it holds against
/// what the backup counted. That needs nothing of the server.
async fn read_back(backup: &Backup, side: Side) -> laravel::Result<Vec<String>> {
    let (mut destination, storage) = match kept_at(backup, side).await? {
        Ok(kept) => kept,
        Err(failure) => return Ok(vec![failure]),
    };
    let mut failures = Vec::new();

    for file in &backup.files.0 {
        if let BackupFile::Archive { path, entries, .. } = file
            && let Err(failure) = count(&storage, path, *entries).await
        {
            failures.push(failure);
        }
    }
    destination.keep_config(&storage).await?;

    Ok(failures)
}

async fn count(storage: &Storage, path: &str, counted: u64) -> Result<(), String> {
    let command = ["sh", "-c", COUNT_SCRIPT].map(str::to_owned).to_vec();
    let read = storage.send(path, command, |_, said| tar_failure(said)).await?;

    match read.trim().parse::<u64>() {
        Ok(read) if read == counted => Ok(()),
        Ok(read) => Err(lang::get!(
            "The archive holds :read entries, but the backup counted :counted.",
            read = read,
            counted = counted
        )),
        Err(_) => Err(lang::get!("The archive couldn't be read.")),
    }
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

async fn open(backup: &Backup, side: Side) -> laravel::Result<Result<Route, String>> {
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
    let databases = match plan.place() {
        Some(place) => match databases_at(&login, &private_key, place, &server.name).await {
            Ok(databases) => databases,
            Err(failure) => return Ok(Err(failure)),
        },
        None => Vec::new(),
    };
    let (destination, storage) = match kept_at(backup, side).await? {
        Ok(kept) => kept,
        Err(failure) => return Ok(Err(failure)),
    };
    let store = DataStore::find_or_fail(plan.data_store_id).await?;
    // Names of files and volumes can look alike once they're names of folders, which the id of the store keeps
    // apart. Dumps keep the folders that they always had...
    let folder = match plan.place() {
        Some(_) => format!("{}/{}", file_name(&server.name), file_name(&store.name)),
        None => format!("{}/{}-{}", file_name(&server.name), file_name(&store.name), store.id),
    };

    Ok(Ok(Route {
        storage,
        session: Session::open(&login, &private_key)?,
        server: server.name.clone(),
        databases,
        folder,
        plan,
        store,
        destination,
    }))
}

/// The databases at a place on a server right now.
async fn databases_at(
    login: &Login,
    private_key: &str,
    place: &Place,
    server: &str,
) -> Result<Vec<FoundDatabase>, String> {
    let found = find_databases(login, private_key)
        .await
        .map_err(|failure| failure.explain_server(server))?;
    let Some(found) = found.into_iter().find(|store| store.place == *place) else {
        return Err(lang::get!(
            ":engine wasn't found on :server.",
            engine = place.engine.name(),
            server = server
        ));
    };

    if found.version.is_none() {
        return Err(lang::get!(
            ":engine didn't let Layer8 in on :server.",
            engine = place.engine.name(),
            server = server
        ));
    }

    Ok(found.databases)
}

impl Route {
    /// Copies every database into a file of its own, and says why those that failed did.
    async fn dump(&self, backup: &mut Backup, place: &Place) -> laravel::Result<Option<String>> {
        let mut failures = Vec::new();

        if self.databases.is_empty() {
            failures.push(lang::get!("There are no databases to back up."));
        } else {
            self.remember_folder().await?;
        }

        for database in &self.databases {
            match self.copy(backup, place, database).await {
                Ok(file) => {
                    let mut files = backup.files.clone();
                    files.0.push(file);
                    update!(backup { files }).await?;
                }
                Err(failure) => failures.push(format!("{}: {failure}", database.name)),
            }
        }

        Ok((!failures.is_empty()).then(|| failures.join("\n")))
    }

    /// Keeps one archive of the files that the plan backs up, which a script prints on the server.
    async fn archive(&self, backup: &mut Backup, script: &str) -> laravel::Result<Option<String>> {
        let path = format!(
            "{}/{}-{}.tar.gz",
            self.folder,
            file_name(&self.store.name),
            self.moment(backup)?
        );
        let command = self.command(&as_root(script));
        self.remember_folder().await?;
        let received = self
            .storage
            .receive(command, &path, |status, said| {
                archive_failure(status, said, &self.server)
            })
            .await;

        let received = match received {
            Ok(received) => received,
            Err(failure) => return Ok(Some(failure)),
        };

        let entries = match entries(&received.said) {
            Some(entries) if entries > 0 && received.size > 0 => entries,
            counted => {
                let _ = self
                    .storage
                    .delete(&stored(&path, backup.encryption_key_id.is_some()))
                    .await;

                return Ok(Some(match counted {
                    Some(_) => nothing_to_archive(&self.server),
                    None => lang::get!(
                        "Layer8 couldn't tell what tar on :server put into the archive, so it wasn't kept. Layer8 needs GNU tar there (on Alpine: apk add tar).",
                        server = self.server
                    ),
                }));
            }
        };
        let files = BackupFiles(vec![BackupFile::Archive {
            path,
            size: received.size,
            entries,
            remark: remark(&received.said),
        }]);
        update!(backup { files }).await?;

        Ok(None)
    }

    /// Remembers the folder of the server at the storage, which is about to hold a backup.
    async fn remember_folder(&self) -> laravel::Result<()> {
        match self.folder.split('/').next() {
            Some(server) => BackupPlace::remember(self.destination.id, server).await,
            None => Ok(()),
        }
    }

    /// When a backup started, as its files are named.
    fn moment(&self, backup: &Backup) -> laravel::Result<String> {
        Ok(backup
            .started_at
            .in_tz(&self.plan.timezone)?
            .strftime("%Y-%m-%d-%H%M%S")
            .to_string())
    }

    async fn copy(&self, backup: &Backup, place: &Place, database: &FoundDatabase) -> Result<BackupFile, String> {
        let moment = self.moment(backup).map_err(|error| error.to_string())?;
        let name = file_name(&database.name);
        let stem = format!("{}/{name}/{name}-{moment}", self.folder);
        let extension = place.engine.extension();
        let mut path = format!("{stem}.{extension}");

        // Names that are only different in case or punctuation would replace each other...
        for number in 2.. {
            if !backup
                .files
                .0
                .iter()
                .any(|file| file.path().eq_ignore_ascii_case(&path))
            {
                break;
            }

            path = format!("{stem}-{number}.{extension}");
        }

        let script = dump_script(place, &database.name);
        let received = self
            .storage
            .receive(self.command(&script), &path, |_, said| explain(said))
            .await?;

        Ok(BackupFile::Dump {
            database: database.name.clone(),
            path,
            size: received.size,
        })
    }

    async fn try_out(&self, place: &Place, database: &str, path: &str) -> Result<(), String> {
        let script = restore_script(place, database);
        let tables = self
            .storage
            .send(path, self.command(&script), |_, said| explain(said))
            .await?;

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

/// The storage that keeps a backup or its second copy, opened the way that it's kept there.
pub async fn kept_at(backup: &Backup, side: Side) -> laravel::Result<Result<(BackupDestination, Storage), String>> {
    let (destination_id, key_id) = match side {
        Side::First => (backup.backup_destination_id, backup.encryption_key_id),
        Side::Copy => {
            let Some(copy) = BackupCopy::arrived_of(backup).await? else {
                return Ok(Err(lang::get!("This backup has no second copy.")));
            };

            (copy.backup_destination_id, copy.encryption_key_id)
        }
    };
    let destination = BackupDestination::find_or_fail(destination_id).await?;
    let key = match crypt_key(key_id).await? {
        Ok(key) => key,
        Err(failure) => return Ok(Err(failure)),
    };

    Ok(open_storage(&destination, key.as_ref())
        .await
        .map(|storage| (destination, storage)))
}

/// Deletes the backups of the plan at its storages that were kept long enough, with their copies, as [`expired`]
/// says. A backup without a copy at the second storage, such as one whose own storage was removed, counts as a
/// copy there. What a plan kept at a storage that it doesn't use anymore stays there.
async fn delete_expired(route: &Route) -> laravel::Result<()> {
    let expiry = (laravel::now() - route.plan.keep_days.days()).timestamp();
    let storages: Vec<u64> = [Some(route.destination.id), route.plan.copy_destination_id]
        .into_iter()
        .flatten()
        .collect();
    let mut copies = BackupCopy::query()
        .filter(BackupCopy::backup_plan_id.eq(route.plan.id))
        .get()
        .await?;
    let copy_of =
        |backup: &Backup, copies: &[BackupCopy]| copies.iter().position(|copy| copy.backup_id == Some(backup.id));
    let is_first = |backup: &Backup| backup.backup_destination_id == route.destination.id;
    let backups: Vec<Backup> = Backup::query()
        .filter(Backup::backup_plan_id.eq(route.plan.id))
        .filter(Backup::backup_destination_id.is_in(storages))
        .filter(Backup::status.ne(BackupStatus::Running))
        .latest(Backup::started_at)
        .latest(Backup::id)
        .get()
        .await?
        .into_iter()
        .filter(|backup| is_first(backup) || copy_of(backup, &copies).is_none())
        .collect();
    let aged: Vec<Aged> = backups
        .iter()
        .map(|backup| match is_first(backup) {
            true => Aged {
                id: backup.id,
                is_old: backup.started_at < expiry,
                has_succeeded: backup.status == BackupStatus::Succeeded,
                copy: copy_of(backup, &copies).map(|at| copies[at].status),
            },
            false => Aged {
                id: backup.id,
                is_old: backup.started_at < expiry,
                has_succeeded: false,
                copy: (backup.status == BackupStatus::Succeeded).then_some(CopyStatus::Succeeded),
            },
        })
        .collect();
    let expired = expired(&aged);
    let restoring: Vec<u64> = FileRestore::query()
        .filter(FileRestore::status.eq(BackupStatus::Running))
        .pluck(FileRestore::backup_id)
        .await?;
    // What is being read right now goes the next time...
    let is_idle = |backup: &Backup| !backup.is_testing && !restoring.contains(&backup.id);

    for backup in backups
        .into_iter()
        .filter(|backup| expired.contains(&backup.id) && is_idle(backup))
    {
        let files: Vec<String> = backup.files.0.iter().map(|file| file.path().to_owned()).collect();
        let is_encrypted = backup.encryption_key_id.is_some();

        if !is_first(&backup) {
            if delete_files_at(backup.backup_destination_id, &files, is_encrypted, false).await? {
                backup.delete().await?;
            }
            continue;
        }

        if let Some(at) = copy_of(&backup, &copies)
            && !delete_copy(copies.remove(at), &files, false).await?
        {
            continue;
        }

        let mut is_deleted = true;

        for path in &files {
            if let Err(failure) = route.storage.delete(&stored(path, is_encrypted)).await {
                tracing::warn!(path, failure, "an expired backup couldn't be deleted");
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

/// Whether a file has the name that an archive of files or of a volume gets, in the folder of its data store,
/// which ends in the store's number.
pub(crate) fn is_archive(folder: &str, name: &str) -> bool {
    ARCHIVE_NAME.captures(name).is_some_and(|found| {
        folder
            .rsplit_once('-')
            .is_some_and(|(store, id)| store.eq_ignore_ascii_case(&found[1]) && id.parse::<u64>().is_ok())
    })
}

/// Makes a name safe to use as a file's, at every kind of destination.
pub(crate) fn file_name(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|character: char| !character.is_alphanumeric() && !matches!(character, '_' | '.'))
        .filter(|word| !word.is_empty())
        .collect();

    words.join("-").trim_matches('.').to_owned()
}
