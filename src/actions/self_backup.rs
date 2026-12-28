use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Dates;
use laravel::{cache, db, lang, str};
use regex::Regex;
use tempfile::TempDir;

use crate::actions::{
    Aged, crypt_key, delete_copy, delete_files_at, expired, key_file, open_storage, plan_copy_of_layer8,
};
use crate::jobs::BackUpLayer8;
use crate::models::{
    BackupCopy, BackupDestination, BackupPlace, BackupStatus, CopyStatus, CryptKey, Heartbeat, Process, SelfBackup,
    SelfBackupPlan, User,
};
use crate::support::credentials::{self, Unopened};
use crate::support::own_database::{Database, Dump, Engine, close_to_others, private_folder};
use crate::support::rclone::{ENCRYPTED_SUFFIX, Entry, Storage, is_missing, section, stored};
use crate::support::ssh::quote;

/// The folder of Layer8's own backups at a storage.
pub const SELF_BACKUP_FOLDER: &str = "layer8";

/// How a file that `rclone crypt` encrypted starts.
const ENCRYPTED_HEADER: &[u8] = b"RCLONE\0\0";

/// How the names of backups say when they were made, in UTC, so that they sort in time.
const MOMENT: &str = "%Y%m%dT%H%M%SZ";

/// Says when a backup was made in UTC, and the fingerprint of the key that its secrets need. The random
/// end keeps two servers that share a folder from writing the same file. An encrypted one ends in
/// [`ENCRYPTED_SUFFIX`] where it's kept.
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^layer8-(\d{8}T\d{6}Z)-([0-9a-f]{12})-[0-9a-z]{6}\.(?:sqlite|sql)\.gz(\.bin)?$")
        .expect("the pattern is valid")
});

/// Whether a file has the name that Layer8 gives the backups of its own database.
pub(crate) fn is_self_backup(name: &str) -> bool {
    FILE_NAME.is_match(name)
}

/// A backup of Layer8's own database at a storage.
pub struct SelfBackupFile {
    /// As it lies at the storage.
    pub name: String,
    pub size: u64,
    pub is_encrypted: bool,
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

            let destination = BackupDestination::find_or_fail(backup_destination_id).await?;
            let fingerprint = credentials::current_fingerprint()?;

            SelfBackup::start(&destination, &fingerprint).await.map(Some)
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

/// Backs Layer8 up, and returns the copy that is to go to the second storage of the schedule, if there is one.
pub async fn back_up_self(mut backup: SelfBackup) -> laravel::Result<(SelfBackup, Option<BackupCopy>)> {
    backup.refresh().await?;

    if backup.status != BackupStatus::Running {
        return Ok((backup, None));
    }

    let mut destination = BackupDestination::find_or_fail(backup.backup_destination_id).await?;
    let opened = match crypt_key(backup.encryption_key_id).await? {
        Ok(key) => open_storage(&destination, key.as_ref())
            .await
            .map(|storage| (storage, key)),
        Err(failure) => Err(failure),
    };
    let (storage, key) = match opened {
        Ok(opened) => opened,
        Err(failure) => {
            finish(&mut backup, Err(failure)).await?;

            return Ok((backup, None));
        }
    };
    let uploaded = upload_dump(&mut backup, &storage, key.as_ref()).await;
    let is_uploaded = uploaded.is_ok();
    finish(&mut backup, uploaded).await?;

    let plan = SelfBackupPlan::current().await?.filter(|_| is_uploaded);
    let copy = match &plan {
        Some(plan) => plan_copy_of_layer8(&backup, plan.copy_destination_id).await?,
        None => None,
    };

    if let Some(plan) = plan.filter(|plan| plan.backup_destination_id == destination.id) {
        delete_expired(&storage, &destination, &plan).await?;
    }

    destination.keep_config(&storage).await?;

    Ok((backup, copy))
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
        .map(|destination| argument(&destination.name))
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
                is_encrypted: captures.get(3).is_some(),
                size: entry.size,
                name: entry.name,
            })
        })
        .collect();
    files.sort_by(|one, other| one.made_at.cmp(&other.made_at));

    Ok(files)
}

/// Restores a backup that is kept at a storage, by the name that `db:backups` lists. An encrypted one is
/// opened with the key that lies next to it.
pub async fn restore_self_from(
    destination: &BackupDestination,
    name: &str,
    force: bool,
    ignore_heartbeats: bool,
) -> laravel::Result<Result<Restored, String>> {
    let Some(captures) = FILE_NAME.captures(name) else {
        return Ok(Err(lang::get!("This file isn't a backup of Layer8's database.")));
    };
    let kept = match storage_of(destination) {
        Ok(storage) => storage.list(SELF_BACKUP_FOLDER).await.map(|kept| (storage, kept)),
        Err(failure) => Err(failure),
    };
    let (plain, kept) = match kept {
        Ok(kept) => kept,
        Err(failure) => return Ok(Err(failure)),
    };
    if !kept.iter().any(|entry| entry.name == name) {
        return Ok(Err(lang::get!(
            "The backup :name isn't at :storage. db:backups --storage=:argument lists the backups that are there.",
            name = name,
            storage = destination.name.clone(),
            argument = argument(&destination.name)
        )));
    }
    let name = name
        .strip_suffix(ENCRYPTED_SUFFIX)
        .filter(|_| captures.get(3).is_some());
    let (name, is_encrypted) = name.map_or((captures[0].to_owned(), false), |name| (name.to_owned(), true));
    let path = format!("{SELF_BACKUP_FOLDER}/{name}");

    let key = match is_encrypted {
        true => match key_beside_at(destination, &plain, &path, &kept).await {
            Ok(key) => Some(key),
            Err(failure) => return Ok(Err(failure)),
        },
        false => None,
    };
    let storage = match open_storage(destination, key.as_ref()).await {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };
    let folder = private_folder()?;
    let file = folder.path().join(&name);

    if let Err(failure) = storage.download(&path, &file).await {
        return Ok(Err(undecryptable(failure)));
    }

    restore_self(&file, None, force, ignore_heartbeats).await
}

/// Restores a backup that arrives on the standard input, which keeps the file closed to everyone but whoever
/// sends it.
pub async fn restore_self_from_input(
    key: Option<&str>,
    force: bool,
    ignore_heartbeats: bool,
) -> laravel::Result<Result<Restored, String>> {
    let folder = private_folder()?;
    let file = folder.path().join("layer8-input");
    let read = {
        let file = file.clone();
        laravel::task::spawn_blocking(move || io::copy(&mut io::stdin().lock(), &mut File::create(file)?)).await?
    };

    if let Err(error) = read {
        return Ok(Err(lang::get!(
            "The backup couldn't be read: :reason",
            reason = error.to_string()
        )));
    }

    restore_self(&file, key, force, ignore_heartbeats).await
}

/// Replaces Layer8's database with a backup, after checking the backup. An encrypted backup is opened with
/// `key`, the contents of the key file that lies next to it at the storage, or else with that file beside it. A
/// database that it fails to replace stays as it was. Only `force` replaces one with users in it, and only
/// `ignore_heartbeats` goes on while web, queue, or scheduler still beat.
pub async fn restore_self(
    file: &Path,
    key: Option<&str>,
    force: bool,
    ignore_heartbeats: bool,
) -> laravel::Result<Result<Restored, String>> {
    let decrypted = match is_encrypted(file) {
        Ok(true) => match decrypt(file, key).await? {
            Ok(decrypted) => Some(decrypted),
            Err(failure) => return Ok(Err(failure)),
        },
        Ok(false) => None,
        Err(failure) => return Ok(Err(failure)),
    };
    let file = decrypted.as_ref().map_or(file, |(_, file)| file.as_path());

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

/// Writes the key files next to this Layer8's own encrypted backups and their copies again, with the current
/// `APP_KEY`. Returns how many were written, and the storages where that failed with why.
pub async fn rewrite_key_files() -> laravel::Result<(usize, Vec<(String, String)>)> {
    let backups = SelfBackup::query()
        .filter(SelfBackup::is_inherited.eq(false))
        .filter(SelfBackup::status.eq(BackupStatus::Succeeded))
        .get()
        .await?;
    let mut kept = Vec::new();

    for backup in backups {
        let Some(path) = backup.path.clone() else {
            continue;
        };
        kept.push((backup.backup_destination_id, backup.encryption_key_id, path.clone()));

        let copy = BackupCopy::query()
            .filter(BackupCopy::self_backup_id.eq(backup.id))
            .filter(BackupCopy::status.eq(CopyStatus::Succeeded))
            .first()
            .await?;
        if let Some(copy) = copy {
            kept.push((copy.backup_destination_id, copy.encryption_key_id, path));
        }
    }

    let (mut written, mut failed) = (0, Vec::new());
    for (destination_id, key_id, path) in kept {
        let Some(key_id) = key_id else {
            continue;
        };
        let mut destination = BackupDestination::find_or_fail(destination_id).await?;
        let rewritten = match (crypt_key(Some(key_id)).await?, storage_of(&destination)) {
            (Ok(Some(key)), Ok(storage)) => {
                let done = storage.write_plain(&key_file(&path), &key.encrypted()?).await;
                destination.keep_config(&storage).await?;
                done
            }
            (Err(failure), _) | (_, Err(failure)) => Err(failure),
            (Ok(None), _) => Ok(()),
        };

        match rewritten {
            Ok(()) => written += 1,
            Err(failure) => failed.push((destination.name, failure)),
        }
    }
    failed.dedup();

    Ok((written, failed))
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

/// Dumps the database and keeps it at the storage. The key of an encrypted backup lies there first, so that
/// the backup is never there without it.
async fn upload_dump(
    backup: &mut SelfBackup,
    storage: &Storage,
    key: Option<&CryptKey>,
) -> Result<(String, u64), String> {
    let database = Database::current().await?;
    let folder = private_folder().map_err(|error| error.to_string())?;
    let name = file_name(backup, database.engine);
    let file = folder.path().join(&name);
    database.dump(&file).await?;

    BackupPlace::remember(backup.backup_destination_id, SELF_BACKUP_FOLDER)
        .await
        .map_err(|error| error.to_string())?;
    // Saved before the file gets its name, so that a backup stopped right then still has its file deleted when it
    // expires. An encrypted one keeps the same path, from which its `.bin` and its `.key` are found.
    let path = format!("{SELF_BACKUP_FOLDER}/{name}");
    update!(backup {
        path: Some(path.clone())
    })
    .await
    .map_err(|error| error.to_string())?;

    if let Some(key) = key {
        let encrypted = key.encrypted().map_err(|error| error.to_string())?;
        storage.write_plain(&key_file(&path), &encrypted).await?;
    }

    match storage.upload(&file, &path).await {
        Ok(size) => Ok((path, size)),
        Err(failure) => {
            if key.is_some() {
                let _ = storage.delete(&key_file(&path)).await;
            }

            Err(failure)
        }
    }
}

/// The key that lies next to a backup at a storage, among what is `kept` in Layer8's folder there.
async fn key_beside_at(
    destination: &BackupDestination,
    storage: &Storage,
    path: &str,
    kept: &[Entry],
) -> Result<CryptKey, String> {
    let file = key_file(path);
    let name = file.rsplit('/').next().unwrap_or_default();
    let missing = || {
        lang::get!(
            "The key file :name isn't next to the backup at :storage, or it's empty. Copy it there from where the backup came from, or give its contents with --key.",
            name = name,
            storage = destination.name.clone()
        )
    };

    if !kept.iter().any(|entry| entry.name == name && entry.size > 0) {
        return Err(missing());
    }

    match storage.read_plain(&file).await {
        Ok(encrypted) if !encrypted.trim().is_empty() => open_key(&encrypted),
        Ok(_) => Err(missing()),
        // Some S3 servers answer a file that was deleted meanwhile by ending what they send too soon...
        Err(failure) if is_missing(&failure) || failure.contains("unexpected EOF") => Err(missing()),
        Err(failure) => Err(lang::get!(
            "The key that lies next to the backup couldn't be read: :reason",
            reason = failure
        )),
    }
}

/// A name the way a shell takes it as one argument, in quotes where it needs them.
fn argument(name: &str) -> String {
    let is_plain = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_.:/@+".contains(character));

    if is_plain { name.to_owned() } else { quote(name) }
}

/// What `rclone crypt` says of a file that a key doesn't open, or that ends too soon, in the words of a person.
fn undecryptable(failure: String) -> String {
    const SIGNS: [&str; 3] = [
        "failed to authenticate decrypted block",
        "file is too short to be encrypted",
        "not an encrypted file",
    ];

    match SIGNS.iter().any(|sign| failure.contains(sign)) {
        true => lang::get!("Its key doesn't open this backup, or the file is cut short."),
        false => failure,
    }
}

fn open_key(encrypted: &str) -> Result<CryptKey, String> {
    CryptKey::decrypt(encrypted.trim()).map_err(|_| {
        lang::get!("APP_KEY doesn't open the key of this backup. Use the APP_KEY whose fingerprint is in its name.")
    })
}

/// Whether a file is one that `rclone crypt` encrypted.
fn is_encrypted(file: &Path) -> Result<bool, String> {
    let mut head = Vec::with_capacity(ENCRYPTED_HEADER.len());
    let opened = File::open(file).and_then(|file| file.take(ENCRYPTED_HEADER.len() as u64).read_to_end(&mut head));

    match opened {
        Ok(_) => Ok(head == ENCRYPTED_HEADER),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(lang::get!(
            "There's no file at :path.",
            path = file.display().to_string()
        )),
        Err(error) => Err(lang::get!(
            "The backup couldn't be read: :reason",
            reason = error.to_string()
        )),
    }
}

/// Decrypts a backup with `rclone` into a folder that only Layer8 may open, with the key given, or else with
/// the key file beside it.
async fn decrypt(file: &Path, key: Option<&str>) -> laravel::Result<Result<(TempDir, PathBuf), String>> {
    let encrypted = match key {
        Some(key) if key.trim().is_empty() => {
            return Ok(Err(lang::get!(
                "The key given with --key is empty. Give the contents of the .key file that lies next to the backup at the storage."
            )));
        }
        Some(key) => key.to_owned(),
        None => match fs::read_to_string(key_beside(file)) {
            Ok(encrypted) if !encrypted.trim().is_empty() => encrypted,
            _ => {
                return Ok(Err(lang::get!(
                    "This backup is encrypted. Its key lies next to it at the storage, in the file with the same name and .key at the end. Put that file next to it, or give its contents with --key."
                )));
            }
        },
    };
    let key = match open_key(&encrypted) {
        Ok(key) => key,
        Err(failure) => return Ok(Err(failure)),
    };

    let folder = private_folder()?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name
        .strip_suffix(ENCRYPTED_SUFFIX)
        .unwrap_or("layer8-backup")
        .to_owned();
    fs::copy(file, folder.path().join(stored(&name, true)))?;

    let config = section("here", &[("type", "local")]);
    let storage = match Storage::open_encrypted(&config, &folder.path().display().to_string(), &key).await {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };
    let target = folder.path().join(&name);

    Ok(storage
        .download(&name, &target)
        .await
        .map(|()| (folder, target))
        .map_err(|failure| {
            lang::get!(
                "The backup couldn't be decrypted: :reason",
                reason = undecryptable(failure)
            )
        }))
}

/// Where the key of a downloaded backup lies when it was downloaded with it.
fn key_beside(file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_suffix(ENCRYPTED_SUFFIX).unwrap_or(&name);

    file.with_file_name(key_file(name))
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

/// Deletes the backups at the storages of the schedule that this Layer8 made and kept long enough, with their
/// copies and their history, as [`expired`] says. A backup without a copy at the second storage, such as one
/// whose own storage was removed, counts as a copy there. Another Layer8 may share the folder, so its files stay.
async fn delete_expired(
    storage: &Storage,
    destination: &BackupDestination,
    plan: &SelfBackupPlan,
) -> laravel::Result<()> {
    let expiry = (laravel::now() - plan.keep_days.days()).timestamp();
    let storages: Vec<u64> = [Some(destination.id), plan.copy_destination_id]
        .into_iter()
        .flatten()
        .collect();
    let own = SelfBackup::query()
        .filter(SelfBackup::backup_destination_id.is_in(storages))
        .filter(SelfBackup::is_inherited.eq(false))
        .filter(SelfBackup::status.ne(BackupStatus::Running))
        .latest(SelfBackup::started_at)
        .latest(SelfBackup::id)
        .get()
        .await?;
    let ids: Vec<u64> = own.iter().map(|backup| backup.id).collect();
    let mut copies = BackupCopy::query()
        .filter(BackupCopy::self_backup_id.is_in(ids))
        .get()
        .await?;
    let copy_of = |backup: &SelfBackup, copies: &[BackupCopy]| {
        copies.iter().position(|copy| copy.self_backup_id == Some(backup.id))
    };
    let is_first = |backup: &SelfBackup| backup.backup_destination_id == destination.id;
    let own: Vec<SelfBackup> = own
        .into_iter()
        .filter(|backup| is_first(backup) || copy_of(backup, &copies).is_none())
        .collect();
    let aged: Vec<Aged> = own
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

    for backup in own.into_iter().filter(|backup| expired.contains(&backup.id)) {
        let files: Vec<String> = backup.path.iter().cloned().collect();
        let is_encrypted = backup.encryption_key_id.is_some();

        if !is_first(&backup) {
            if delete_files_at(backup.backup_destination_id, &files, is_encrypted, true).await? {
                backup.delete().await?;
            }
            continue;
        }

        if let Some(at) = copy_of(&backup, &copies)
            && !delete_copy(copies.remove(at), &files, true).await?
        {
            continue;
        }

        let mut paths: Vec<String> = files.iter().map(|path| stored(path, is_encrypted)).collect();
        if is_encrypted {
            paths.extend(files.iter().map(|path| key_file(path)));
        }

        let mut is_deleted = true;
        for path in &paths {
            if let Err(failure) = storage.delete(path).await {
                tracing::warn!(path, failure, "an expired backup of Layer8 couldn't be deleted");
                is_deleted = false;
            }
        }

        if is_deleted {
            backup.delete().await?;
        }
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
