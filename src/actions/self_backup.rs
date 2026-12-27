use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Dates;
use laravel::{cache, db, lang, str};
use regex::Regex;

use crate::jobs::BackUpLayer8;
use crate::models::{
    BackupDestination, BackupPlace, BackupStatus, Heartbeat, Process, SelfBackup, SelfBackupPlan, User,
};
use crate::support::credentials::{self, Unopened};
use crate::support::own_database::{Database, Dump, Engine, close_to_others, private_folder};
use crate::support::rclone::Storage;

/// The folder of Layer8's own backups at a storage.
pub const SELF_BACKUP_FOLDER: &str = "layer8";

/// So many of the newest backups that succeeded stay whatever their age, so that a run of failures never
/// leaves none.
const KEPT_AT_LEAST: usize = 3;

/// How the names of backups say when they were made, in UTC, so that they sort in time.
const MOMENT: &str = "%Y%m%dT%H%M%SZ";

/// Says when a backup was made in UTC, and the fingerprint of the key that its secrets need. The random
/// end keeps two servers that share a folder from writing the same file.
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^layer8-(\d{8}T\d{6}Z)-([0-9a-f]{12})-[0-9a-z]{6}\.(?:sqlite|sql)\.gz$").expect("the pattern is valid")
});

/// Whether a file has the name that Layer8 gives the backups of its own database.
pub(crate) fn is_self_backup(name: &str) -> bool {
    FILE_NAME.is_match(name)
}

/// A backup of Layer8's own database at a storage.
pub struct SelfBackupFile {
    pub name: String,
    pub size: u64,
    /// When it was made, such as "20261226T020000Z".
    pub made_at: String,
    pub key_fingerprint: String,
}

/// What a restore leaves to the admin.
pub struct Restored {
    /// The database as it was before, in case the backup was the wrong one.
    pub previous: Option<PathBuf>,
    /// Of the key that the secrets in the backup need, when its name says so.
    pub key_fingerprint: Option<String>,
    pub users: u64,
    pub unreadable: Unopened,
}

/// Starts a backup in the queue, unless one is running already.
pub async fn start_self_backup(backup_destination_id: u64) -> laravel::Result<bool> {
    let Some(backup) = begin_self_backup(backup_destination_id).await? else {
        return Ok(false);
    };

    BackUpLayer8 { backup }.dispatch().await?;

    Ok(true)
}

/// Records that a backup begins, unless one is running already. Of two that begin at once, one does.
pub async fn begin_self_backup(backup_destination_id: u64) -> laravel::Result<Option<SelfBackup>> {
    let began = cache::lock("self-backup", 1.minutes())?
        .get(async || {
            SelfBackup::end_stale().await?;

            if SelfBackup::latest().await?.is_some_and(|backup| backup.is_running()) {
                return Ok(None);
            }

            let fingerprint = credentials::current_fingerprint()?;

            SelfBackup::start(backup_destination_id, &fingerprint).await.map(Some)
        })
        .await?;

    Ok(began.flatten())
}

pub async fn start_due_self_backup() -> laravel::Result<()> {
    SelfBackup::end_stale().await?;

    let Some(plan) = SelfBackupPlan::current().await? else {
        return Ok(());
    };

    if plan.is_due(SelfBackup::latest().await?.as_ref())? {
        start_self_backup(plan.backup_destination_id).await?;
    }

    Ok(())
}

pub async fn back_up_self(mut backup: SelfBackup) -> laravel::Result<SelfBackup> {
    backup.refresh().await?;

    if backup.status != BackupStatus::Running {
        return Ok(backup);
    }

    let mut destination = BackupDestination::find_or_fail(backup.backup_destination_id).await?;
    let storage = match storage_of(&destination) {
        Ok(storage) => storage,
        Err(failure) => {
            finish(&mut backup, Err(failure)).await?;

            return Ok(backup);
        }
    };
    let copied = copy(&mut backup, &storage).await;
    let is_copied = copied.is_ok();
    finish(&mut backup, copied).await?;

    let plan = SelfBackupPlan::current().await?;
    let keep_days = plan
        .filter(|plan| plan.backup_destination_id == destination.id)
        .map(|plan| plan.keep_days);

    if let Some(keep_days) = keep_days.filter(|_| is_copied) {
        delete_expired(&storage, &destination, keep_days).await?;
    }

    destination.keep_config(&storage).await?;

    Ok(backup)
}

/// Records that a backup didn't get to its end, such as when the computer was turned off.
pub async fn fail_self_backup(mut backup: SelfBackup, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(backup = backup.id, %error, "a backup of Layer8 was interrupted");
    backup.refresh().await?;

    if backup.status != BackupStatus::Running {
        return Ok(());
    }

    finish(&mut backup, Err(interrupted())).await
}

/// The storage that an admin names, or else the one of the schedule.
pub async fn self_backup_destination(name: Option<&str>) -> laravel::Result<Result<BackupDestination, String>> {
    let destinations = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;
    let names = destinations
        .iter()
        .map(|destination| destination.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    if destinations.is_empty() {
        return Ok(Err(lang::get!(
            "There's no storage yet. Add one on the Storages page first."
        )));
    }

    let chosen = match name {
        Some(name) => destinations
            .into_iter()
            .find(|destination| destination.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                lang::get!(
                    "No storage is called :name. There are: :names",
                    name = name,
                    names = names
                )
            }),
        None => {
            let planned = SelfBackupPlan::current().await?.map(|plan| plan.backup_destination_id);

            destinations
                .into_iter()
                .find(|destination| Some(destination.id) == planned)
                .ok_or_else(|| lang::get!("Choose a storage with --storage: :names", names = names))
        }
    };

    Ok(chosen)
}

/// The backups of Layer8 at a storage, from the oldest.
pub async fn self_backup_files(storage: &Storage) -> Result<Vec<SelfBackupFile>, String> {
    let mut files: Vec<SelfBackupFile> = storage
        .list(SELF_BACKUP_FOLDER)
        .await?
        .into_iter()
        .filter_map(|entry| {
            let captures = FILE_NAME.captures(&entry.name)?;

            Some(SelfBackupFile {
                made_at: captures[1].to_owned(),
                key_fingerprint: captures[2].to_owned(),
                size: entry.size,
                name: entry.name,
            })
        })
        .collect();
    files.sort_by(|one, other| one.made_at.cmp(&other.made_at));

    Ok(files)
}

/// Restores a backup that is kept at a storage.
pub async fn restore_self_from(
    destination: &BackupDestination,
    name: &str,
    force: bool,
    ignore_heartbeats: bool,
) -> laravel::Result<Result<Restored, String>> {
    if !FILE_NAME.is_match(name) {
        return Ok(Err(lang::get!("This file isn't a backup of Layer8's database.")));
    }

    let storage = match storage_of(destination) {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };
    let folder = private_folder()?;
    let file = folder.path().join(name);

    if let Err(failure) = storage.download(&format!("{SELF_BACKUP_FOLDER}/{name}"), &file).await {
        return Ok(Err(failure));
    }

    restore_self(&file, force, ignore_heartbeats).await
}

/// Replaces Layer8's database with a backup, after checking the backup. A database that it fails to
/// replace stays as it was. Only `force` replaces one with users in it, and only `ignore_heartbeats` goes on
/// while web, queue, or scheduler still beat.
pub async fn restore_self(
    file: &Path,
    force: bool,
    ignore_heartbeats: bool,
) -> laravel::Result<Result<Restored, String>> {
    let dump = match Dump::open(file) {
        Ok(dump) => dump,
        Err(failure) => return Ok(Err(failure)),
    };
    let database = match Database::current().await {
        Ok(database) if database.engine != dump.engine => {
            return Ok(Err(lang::get!(
                "This backup is of :backup, but Layer8 uses :current.",
                backup = dump.engine.name(),
                current = database.engine.name()
            )));
        }
        Ok(database) => database,
        Err(failure) => return Ok(Err(failure)),
    };

    if let Err(refusal) = dump.check_origin().await {
        return Ok(Err(refusal));
    }

    let running = still_running().await?;

    if !running.is_empty() && !ignore_heartbeats {
        return Ok(Err(lang::get!(
            "Web, queue, or scheduler still runs (:processes). Stop them first, then try again five minutes later. When they're stopped already, add --ignore-heartbeats.",
            processes = running.join(", ")
        )));
    }

    let users = count_users().await?;

    if users > 0 && !force {
        return Ok(Err(lang::get!(
            "Layer8's database already has :count users. Add --force to replace it.",
            count = users
        )));
    }

    let previous = match keep_previous(&database).await? {
        Ok(previous) => previous,
        Err(failure) => {
            return Ok(Err(lang::get!(
                "The database couldn't be copied before it was replaced, so it stays as it is: :reason",
                reason = failure
            )));
        }
    };

    if let Err(failure) = database.restore(&dump).await {
        return Ok(Err(put_back(&database, previous.as_deref(), failure).await));
    }

    let name = file.file_name().unwrap_or_default().to_string_lossy();
    adopt_copied_backups(&name, fs::metadata(file)?.len()).await?;

    Ok(Ok(Restored {
        previous,
        key_fingerprint: FILE_NAME.captures(&name).map(|captures| captures[2].to_owned()),
        users: count_users().await?,
        unreadable: credentials::unreadable().await?,
    }))
}

/// Opens a storage, or says in words why its settings can't be read.
pub fn storage_of(destination: &BackupDestination) -> Result<Storage, String> {
    let config = destination.decrypted().map_err(|_| {
        lang::get!(
            "APP_KEY doesn't open the settings of :storage.",
            storage = destination.name.clone()
        )
    })?;

    Storage::open(&config, &destination.folder).map_err(|error| error.to_string())
}

async fn copy(backup: &mut SelfBackup, storage: &Storage) -> Result<(String, u64), String> {
    let database = Database::current().await?;
    let folder = private_folder().map_err(|error| error.to_string())?;
    let name = file_name(backup, database.engine);
    let file = folder.path().join(&name);
    database.dump(&file).await?;

    BackupPlace::remember(backup.backup_destination_id, SELF_BACKUP_FOLDER)
        .await
        .map_err(|error| error.to_string())?;
    // Saved before the file gets its name, so that a backup stopped right then still has its file deleted when it
    // expires.
    let path = format!("{SELF_BACKUP_FOLDER}/{name}");
    update!(backup {
        path: Some(path.clone())
    })
    .await
    .map_err(|error| error.to_string())?;
    let size = storage.upload(&file, &path).await?;

    Ok((path, size))
}

async fn finish(backup: &mut SelfBackup, copied: Result<(String, u64), String>) -> laravel::Result<()> {
    let finished_at = laravel::now().timestamp();

    match copied {
        Ok((path, size)) => {
            update!(backup {
                status: BackupStatus::Succeeded,
                path: Some(path),
                size: Some(size),
                failure: None,
                finished_at,
            })
            .await
        }
        Err(failure) => {
            update!(backup {
                status: BackupStatus::Failed,
                failure: Some(failure),
                finished_at,
            })
            .await
        }
    }
}

/// Deletes the backups at a storage that this Layer8 made and kept long enough, with their history, but
/// never the newest ones that succeeded. Another Layer8 may share the folder, so its files stay.
async fn delete_expired(storage: &Storage, destination: &BackupDestination, keep_days: i64) -> laravel::Result<()> {
    let expiry = (laravel::now() - keep_days.days()).timestamp();
    let own = SelfBackup::query()
        .filter(SelfBackup::backup_destination_id.eq(destination.id))
        .filter(SelfBackup::is_inherited.eq(false))
        .filter(SelfBackup::status.ne(BackupStatus::Running))
        .latest(SelfBackup::started_at)
        .get()
        .await?;
    let newest: Vec<u64> = own
        .iter()
        .filter(|backup| backup.status == BackupStatus::Succeeded)
        .take(KEPT_AT_LEAST)
        .map(|backup| backup.id)
        .collect();
    let expired = own
        .into_iter()
        .filter(|backup| backup.started_at < expiry && !newest.contains(&backup.id));

    for backup in expired {
        if let Some(path) = &backup.path
            && let Err(failure) = storage.delete(path).await
        {
            tracing::warn!(path, failure, "an expired backup of Layer8 couldn't be deleted");
            continue;
        }

        backup.delete().await?;
    }

    if let Err(failure) = storage.tidy(SELF_BACKUP_FOLDER).await {
        tracing::warn!(failure, "leftovers of backups of Layer8 couldn't be deleted");
    }

    Ok(())
}

/// The backup that made a copy was still running in it, and is over, because the copy is here. When it ended
/// isn't in the copy. What was made before belongs to the Layer8 that made it. The copy of an older Layer8
/// is read only as far as it has what the newer one reads.
async fn adopt_copied_backups(name: &str, size: u64) -> laravel::Result<()> {
    if !db::default_connection()?.schema().has_table("self_backups").await? {
        return Ok(());
    }

    let path = FILE_NAME.is_match(name).then(|| format!("{SELF_BACKUP_FOLDER}/{name}"));
    SelfBackup::query()
        .filter(SelfBackup::status.eq(BackupStatus::Running))
        .update()
        .status(BackupStatus::Succeeded)
        .size(path.as_ref().map(|_| size))
        .path(path)
        .await?;
    SelfBackup::query().update().is_inherited(true).await?;

    Ok(())
}

/// Copies the database before it's replaced, unless there's nothing in it yet.
async fn keep_previous(database: &Database) -> laravel::Result<Result<Option<PathBuf>, String>> {
    if !db::default_connection()?.schema().has_table("migrations").await? {
        return Ok(Ok(None));
    }

    let config = &laravel::config().app;
    let folder = config.storage_path("app/restore");
    fs::create_dir_all(&folder)?;
    close_to_others(&folder)?;
    let moment = laravel::now().format(MOMENT);
    let file = folder.join(format!(
        "layer8-before-restore-{moment}.{}",
        database.engine.extension()
    ));

    Ok(database.dump(&file).await.map(|()| Some(file)))
}

/// Puts the previous database back where a failed restore left only a part of the backup, which happens on
/// MySQL and MariaDB because they can't take tables back.
async fn put_back(database: &Database, previous: Option<&Path>, reason: String) -> String {
    if matches!(database.engine, Engine::Sqlite | Engine::Postgres) {
        return lang::get!(
            "The backup couldn't be restored, so the database stays as it was: :reason",
            reason = reason
        );
    }

    let Some(previous) = previous else {
        return lang::get!("The backup couldn't be restored: :reason", reason = reason);
    };

    let put_back = match Dump::open(previous) {
        Ok(dump) => database.restore(&dump).await,
        Err(failure) => Err(failure),
    };

    match put_back {
        Ok(()) => lang::get!(
            "The backup couldn't be restored, so the database was put back as it was: :reason",
            reason = reason
        ),
        Err(again) => lang::get!(
            "The backup couldn't be restored (:reason), and putting the database back failed too (:again). Restore :file yourself.",
            reason = reason,
            again = again,
            file = previous.display().to_string()
        ),
    }
}

/// What still gave a sign of life lately, by the names that Docker Compose and systemd give them. What they
/// write meanwhile would be lost or end up in the restored database.
async fn still_running() -> laravel::Result<Vec<&'static str>> {
    if !db::default_connection()?.schema().has_table("heartbeats").await? {
        return Ok(Vec::new());
    }

    let heartbeats = Heartbeat::query().get().await?;
    let is_running = |process: Process| {
        heartbeats
            .iter()
            .any(|heartbeat| heartbeat.process == process && heartbeat.is_recent())
    };

    Ok([
        (Process::Web, "web"),
        (Process::Worker, "queue"),
        (Process::Scheduler, "scheduler"),
    ]
    .into_iter()
    .filter(|(process, _)| is_running(*process))
    .map(|(_, name)| name)
    .collect())
}

async fn count_users() -> laravel::Result<u64> {
    if !db::default_connection()?.schema().has_table("users").await? {
        return Ok(0);
    }

    User::query().count().await
}

fn file_name(backup: &SelfBackup, engine: Engine) -> String {
    format!(
        "layer8-{}-{}-{}.{}",
        backup.started_at.format(MOMENT),
        backup.key_fingerprint,
        str::random(6).to_lowercase(),
        engine.extension()
    )
}

fn interrupted() -> String {
    lang::get!("It was interrupted before it was finished.")
}

impl SelfBackupFile {
    /// When it was made, for people, such as "2026-12-26 02:00 UTC".
    pub fn made_at_utc(&self) -> String {
        let at = &self.made_at;

        format!(
            "{}-{}-{} {}:{} UTC",
            &at[0..4],
            &at[4..6],
            &at[6..8],
            &at[9..11],
            &at[11..13]
        )
    }
}
