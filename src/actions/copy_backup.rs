//! The second copy of a backup, which goes from the storage of the backup to another one without a new dump.

use std::collections::BTreeMap;

use laravel::lang;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::actions::{alignment_of, crypt_key, known_same_host, open_storage, storage_of};
use crate::jobs::CopyBackup;
use crate::models::{
    Backup, BackupCopy, BackupDestination, BackupPlace, BackupPlan, BackupStatus, COPY_TRIES, CopyStatus, CryptKey,
    KEPT_AT_LEAST, SelfBackup,
};
use crate::support::rclone::{Alignment, Place, Storage, stored};

/// How long a failed try waits before the next one, after the first and after the second.
const RETRY_AFTER_MINUTES: [i64; 2] = [15, 60];

/// What a copy copies: the files of a backup where it's kept.
struct Original {
    destination: BackupDestination,
    key_id: Option<u64>,
    /// Inside the folder of the storage, with their sizes.
    files: Vec<(String, u64)>,
    /// Layer8's own backups lie next to their key, which the copy takes along.
    is_layer8: bool,
}

/// A backup as retention sees it.
#[derive(Clone, Debug)]
pub struct Aged {
    pub id: u64,
    /// Kept for as many days as its plan says.
    pub is_old: bool,
    pub has_succeeded: bool,
    pub copy: Option<CopyStatus>,
}

/// The backups that retention deletes, of those given the newest first: the ones kept long enough, but never one
/// of the newest that succeeded, one of the newest whose copy succeeded, or one whose copy is still on its way.
pub fn expired(newest_first: &[Aged]) -> Vec<u64> {
    let newest = |is_good: &dyn Fn(&Aged) -> bool| -> Vec<u64> {
        newest_first
            .iter()
            .filter(|aged| is_good(aged))
            .take(KEPT_AT_LEAST)
            .map(|aged| aged.id)
            .collect()
    };
    let succeeded = newest(&|aged| aged.has_succeeded);
    let copied = newest(&|aged| aged.copy == Some(CopyStatus::Succeeded));

    newest_first
        .iter()
        .filter(|aged| aged.is_old && !matches!(aged.copy, Some(CopyStatus::Waiting | CopyStatus::Running)))
        .filter(|aged| !succeeded.contains(&aged.id) && !copied.contains(&aged.id))
        .map(|aged| aged.id)
        .collect()
}

/// Copies a backup that succeeded to the second storage of its plan, unless that's where it's kept already.
pub async fn copy_after_backup(backup: &Backup, plan: &BackupPlan) -> laravel::Result<()> {
    if let Some(target) = plan
        .copy_destination_id
        .filter(|target| *target != backup.backup_destination_id)
    {
        start_copy(BackupCopy::of_backup(backup, target).await?).await?;
    }

    Ok(())
}

/// Records that a backup of Layer8 that succeeded is to be copied to the second storage of the schedule, unless
/// that's where it's kept already.
pub async fn plan_copy_of_layer8(backup: &SelfBackup, target: Option<u64>) -> laravel::Result<Option<BackupCopy>> {
    match target.filter(|target| *target != backup.backup_destination_id) {
        Some(target) => BackupCopy::of_self_backup(backup, target).await.map(Some),
        None => Ok(None),
    }
}

pub async fn start_copy(copy: BackupCopy) -> laravel::Result<()> {
    CopyBackup { copy }.dispatch().await?;

    Ok(())
}

/// Tries a waiting copy once, unless another process took it already, and records how that went.
pub async fn copy_backup(copy: BackupCopy) -> laravel::Result<BackupCopy> {
    let Some(mut copy) = BackupCopy::find(copy.id).await? else {
        return Ok(copy);
    };
    let target = BackupDestination::find_or_fail(copy.backup_destination_id).await?;
    let taken = BackupCopy::query()
        .filter(BackupCopy::id.eq(copy.id))
        .filter(BackupCopy::status.eq(CopyStatus::Waiting))
        .filter(BackupCopy::tries.eq(copy.tries))
        .update()
        .status(CopyStatus::Running)
        .tries(copy.tries + 1)
        .started_at(laravel::now().timestamp())
        .finished_at(None::<Timestamp>)
        .encryption_key_id(target.encryption_key_id)
        .await?;
    copy.refresh().await?;

    if taken == 0 {
        return Ok(copy);
    }

    let copied = match try_copy(&copy, target).await {
        Ok(copied) => copied,
        Err(error) => {
            tracing::warn!(copy = copy.id, %error, "a copy of a backup stopped");
            Err(interrupted())
        }
    };
    finish_try(&mut copy, copied).await?;

    Ok(copy)
}

/// How a copy that a command tried stands, as an error when it failed. The queue may have taken it first.
pub fn copy_told(copy: &BackupCopy, storage: &str) -> Result<String, String> {
    let storage = storage.to_owned();

    match (copy.status, copy.failure.clone()) {
        (CopyStatus::Succeeded, _) => Ok(lang::get!("A copy is kept at :storage too.", storage = storage)),
        (CopyStatus::Waiting, Some(reason)) => Err(lang::get!(
            "The copy to :storage failed and is tried again later: :reason",
            storage = storage,
            reason = reason
        )),
        (CopyStatus::Failed, Some(reason)) => Err(lang::get!(
            "The copy to :storage failed: :reason",
            storage = storage,
            reason = reason
        )),
        _ => Ok(lang::get!(
            "The queue copies the backup to :storage.",
            storage = storage
        )),
    }
}

/// Records that a try didn't get to its end, such as when its worker was stopped.
pub async fn fail_copy(copy: BackupCopy, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(copy = copy.id, %error, "a copy of a backup was interrupted");

    match BackupCopy::find(copy.id).await? {
        Some(mut copy) if copy.status == CopyStatus::Running => finish_try(&mut copy, Err(interrupted())).await,
        _ => Ok(()),
    }
}

/// Ends the tries that ran longer than their job may, which nothing finishes anymore, and starts the copies
/// whose time has come. A copy that waits in the queue already isn't queued twice.
pub async fn start_due_copies() -> laravel::Result<()> {
    let running = BackupCopy::query()
        .filter(BackupCopy::status.eq(CopyStatus::Running))
        .get()
        .await?;

    for mut copy in running.into_iter().filter(BackupCopy::should_be_finished) {
        finish_try(&mut copy, Err(interrupted())).await?;
    }

    let now = laravel::now().timestamp();
    let due = BackupCopy::query()
        .filter(BackupCopy::status.eq(CopyStatus::Waiting))
        .filter(BackupCopy::retry_at.is_null() | BackupCopy::retry_at.le(now))
        .order_by(BackupCopy::id)
        .get()
        .await?;

    for copy in due {
        start_copy(copy).await?;
    }

    Ok(())
}

/// Deletes the files of a copy, then the copy. Returns whether it's gone.
pub async fn delete_copy(copy: BackupCopy) -> laravel::Result<bool> {
    if copy.is_busy() {
        return Ok(false);
    }

    let Some(original) = Original::of(&copy).await? else {
        copy.delete().await?;
        return Ok(true);
    };
    let mut destination = BackupDestination::find_or_fail(copy.backup_destination_id).await?;
    let same_suffix = original.key_id.is_some() == copy.encryption_key_id.is_some();
    if same_suffix
        && (original.destination.id == destination.id || keep_files_alike(&original.destination, &destination).await)
    {
        copy.delete().await?;
        return Ok(true);
    }

    let has_succeeded = copy.status == CopyStatus::Succeeded;
    let source_key = if has_succeeded { None } else { original.key_id };
    let (source_key, target_key) = match (crypt_key(source_key).await?, crypt_key(copy.encryption_key_id).await?) {
        (Ok(source), Ok(target)) => (source, target),
        (Err(failure), _) | (_, Err(failure)) => {
            tracing::warn!(copy = copy.id, failure, "an expired copy couldn't be deleted");
            return Ok(false);
        }
    };
    let source_to_compare = if has_succeeded {
        None
    } else {
        match open_storage(&original.destination, source_key.as_ref()).await {
            Ok(storage) => Some(storage),
            Err(failure) => {
                tracing::warn!(copy = copy.id, failure, "an expired copy couldn't be deleted");
                return Ok(false);
            }
        }
    };
    let target = match open_storage(&destination, target_key.as_ref()).await {
        Ok(storage) => storage,
        Err(failure) => {
            tracing::warn!(copy = copy.id, failure, "an expired copy couldn't be deleted");
            return Ok(false);
        }
    };

    let mut is_deleted = true;
    for (path, size) in &original.files {
        let key = target_key.as_ref().filter(|_| original.is_layer8);
        if let Err(failure) = delete_copy_file(&target, source_to_compare.as_ref(), path, *size, key).await {
            tracing::warn!(path, failure, "an expired copy couldn't be deleted");
            is_deleted = false;
        }
    }

    destination.keep_config(&target).await?;
    if let Some(source) = source_to_compare {
        let mut first = original.destination;
        first.keep_config(&source).await?;
    }

    if is_deleted {
        copy.delete().await?;
    }

    Ok(is_deleted)
}

async fn delete_copy_file(
    target: &Storage,
    source_to_compare: Option<&Storage>,
    path: &str,
    size: u64,
    key: Option<&CryptKey>,
) -> Result<(), String> {
    let name = stored(path, target.is_encrypted());
    let owns_file = if target.has_plain_file(&name).await? {
        match source_to_compare {
            None => target.matches_size_and_key(path, size).await?,
            Some(source) => {
                source.has_plain_file(&stored(path, source.is_encrypted())).await?
                    && target.holds_same(source, path).await?
            }
        }
    } else {
        source_to_compare.is_none() && key.is_some()
    };
    if owns_file {
        target.delete(&name).await?;
        if let Some(key) = key {
            delete_own_key(target, path, key).await?;
        }
    }

    Ok(())
}

async fn delete_own_key(target: &Storage, path: &str, key: &CryptKey) -> Result<(), String> {
    let file = key_file(path);
    if target.has_plain_file(&file).await?
        && CryptKey::decrypt(target.read_plain(&file).await?.trim()).is_ok_and(|kept| kept == *key)
    {
        target.delete(&file).await?;
    }

    Ok(())
}

pub(crate) async fn delete_backup_file(
    storage: &Storage,
    path: &str,
    is_encrypted: bool,
    is_layer8: bool,
) -> Result<(), String> {
    storage.delete(&stored(path, is_encrypted)).await?;
    if is_layer8 && is_encrypted {
        storage.delete(&key_file(path)).await?;
    }

    Ok(())
}

/// Deletes what a backup keeps at a storage, with the key files of Layer8's own. Returns whether it's gone.
pub async fn delete_files_at(
    destination_id: u64,
    files: &[String],
    is_encrypted: bool,
    is_layer8: bool,
) -> laravel::Result<bool> {
    let mut destination = BackupDestination::find_or_fail(destination_id).await?;
    let storage = match storage_of(&destination) {
        Ok(storage) => storage,
        Err(failure) => {
            tracing::warn!(
                destination = destination_id,
                failure,
                "an expired backup couldn't be deleted"
            );
            return Ok(false);
        }
    };
    let mut is_deleted = true;
    for path in files {
        if let Err(failure) = delete_backup_file(&storage, path, is_encrypted, is_layer8).await {
            tracing::warn!(path, failure, "an expired backup couldn't be deleted");
            is_deleted = false;
        }
    }
    destination.keep_config(&storage).await?;

    Ok(is_deleted)
}

/// What removing a storage does to the backups kept there that succeeded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Removal {
    /// Whose copy arrived, which stay known at the storage of the copy.
    pub kept: usize,
    /// Without a copy, which Layer8 forgets, although their files stay.
    pub forgotten: usize,
}

/// What removing each storage does to the backups kept there, by storage.
pub async fn removals() -> laravel::Result<BTreeMap<u64, Removal>> {
    let copied: Vec<(Option<u64>, Option<u64>)> = BackupCopy::query()
        .filter(BackupCopy::status.eq(CopyStatus::Succeeded))
        .get()
        .await?
        .into_iter()
        .map(|copy| (copy.backup_id, copy.self_backup_id))
        .collect();
    let backups = Backup::query()
        .filter(Backup::status.eq(BackupStatus::Succeeded))
        .get()
        .await?
        .into_iter()
        .map(|backup| (backup.backup_destination_id, copied.contains(&(Some(backup.id), None))));
    let own = SelfBackup::query()
        .filter(SelfBackup::status.eq(BackupStatus::Succeeded))
        .get()
        .await?
        .into_iter()
        .map(|backup| (backup.backup_destination_id, copied.contains(&(None, Some(backup.id)))));

    let mut removals: BTreeMap<u64, Removal> = BTreeMap::new();
    for (destination, is_copied) in backups.chain(own) {
        let removal = removals.entry(destination).or_default();
        match is_copied {
            true => removal.kept += 1,
            false => removal.forgotten += 1,
        }
    }

    Ok(removals)
}

/// Before a storage is removed, each backup kept there whose copy arrived becomes a backup at the storage of
/// that copy, with its key. The copies of the others are forgotten with them, and so are the copies kept there.
/// Returns `false` while a copy from or to the storage runs, or when one started meanwhile, since it would
/// write a file that no row knows. The caller rolls back what was changed until then.
pub async fn keep_copies_of(destination: &BackupDestination) -> laravel::Result<bool> {
    let backups: Vec<u64> = Backup::query()
        .filter(Backup::backup_destination_id.eq(destination.id))
        .pluck(Backup::id)
        .await?;
    let own: Vec<u64> = SelfBackup::query()
        .filter(SelfBackup::backup_destination_id.eq(destination.id))
        .pluck(SelfBackup::id)
        .await?;
    let copies = BackupCopy::query()
        .filter(
            BackupCopy::backup_id.is_in(backups)
                | BackupCopy::self_backup_id.is_in(own)
                | BackupCopy::backup_destination_id.eq(destination.id),
        )
        .get()
        .await?;

    if copies.iter().any(|copy| copy.status == CopyStatus::Running) {
        return Ok(false);
    }

    for copy in copies {
        if copy.status == CopyStatus::Succeeded && copy.backup_destination_id != destination.id {
            match (copy.backup_id, copy.self_backup_id) {
                (Some(id), _) => {
                    Backup::query()
                        .filter(Backup::id.eq(id))
                        .update()
                        .backup_destination_id(copy.backup_destination_id)
                        .encryption_key_id(copy.encryption_key_id)
                        .await?;
                }
                (None, Some(id)) => {
                    SelfBackup::query()
                        .filter(SelfBackup::id.eq(id))
                        .update()
                        .backup_destination_id(copy.backup_destination_id)
                        .encryption_key_id(copy.encryption_key_id)
                        .await?;
                }
                (None, None) => {}
            }
        }

        let deleted = BackupCopy::query()
            .filter(BackupCopy::id.eq(copy.id))
            .filter(BackupCopy::status.eq(copy.status))
            .delete()
            .await?;

        if deleted == 0 {
            return Ok(false);
        }
    }

    Ok(true)
}

/// Where the key of one of Layer8's own backups lies, encrypted with `APP_KEY`, next to the backup.
pub fn key_file(path: &str) -> String {
    format!("{path}.key")
}

async fn try_copy(copy: &BackupCopy, mut target: BackupDestination) -> laravel::Result<Result<(), String>> {
    let Some(original) = Original::of(copy).await? else {
        return Ok(Err(lang::get!("The backup isn't there anymore.")));
    };
    if keep_files_alike(&original.destination, &target).await {
        return Ok(Err(lang::get!(
            "It keeps its files in the same folder as :first, so a copy there would be the backup itself. Choose a second storage at another place.",
            first = original.destination.name.clone()
        )));
    }
    let keys = match (
        crypt_key(original.key_id).await?,
        crypt_key(copy.encryption_key_id).await?,
    ) {
        (Ok(source), Ok(target)) => (source, target),
        (Err(failure), _) | (_, Err(failure)) => return Ok(Err(failure)),
    };
    let source = match open_storage(&original.destination, keys.0.as_ref()).await {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };
    let storage = match open_storage(&target, keys.1.as_ref()).await {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };

    // Remembered before anything is written, so that the copy stays hidden after its backup is gone...
    for (path, _) in &original.files {
        if let Some(folder) = path.split('/').next() {
            BackupPlace::remember(target.id, folder).await?;
        }
    }

    let mut copied = Ok(());
    for (path, size) in &original.files {
        let key = keys.1.as_ref().filter(|_| original.is_layer8);
        copied = copy_file(&source, &storage, path, *size, key).await;

        if copied.is_err() {
            break;
        }
    }

    if let Some((folder, _)) = original.files.first().and_then(|(path, _)| path.rsplit_once('/'))
        && let Err(failure) = storage.tidy(folder).await
    {
        tracing::warn!(folder, failure, "leftovers of copies couldn't be deleted");
    }

    let mut first = original.destination;
    first.keep_config(&source).await?;
    target.keep_config(&storage).await?;

    Ok(copied)
}

/// Copies one file, with the key that opens it beside it, and checks that it arrived whole. Nothing at the target
/// is ever replaced or deleted, as it may be the backup itself where both storages reach one folder. A try that
/// stopped after its copy got its name left that whole, so a file there that holds the backup is the copy.
async fn copy_file(
    source: &Storage,
    target: &Storage,
    path: &str,
    size: u64,
    key: Option<&CryptKey>,
) -> Result<(), String> {
    let already_copied = target.has_plain_file(&stored(path, target.is_encrypted())).await?;
    if already_copied && !target.holds_same(source, path).await? {
        return Err(lang::get!(
            "Another file of the same name is already where the copy goes, so nothing was copied or replaced."
        ));
    }

    if let Some(key) = key {
        keep_key_beside(target, path, key).await?;
    }

    if already_copied {
        return Ok(());
    }

    let (_, kept) = source.stat(path).await?;
    target
        .copy_from(source, path, |copied, made| {
            if copied != size {
                return Err(lang::get!(
                    "The copy has :copied bytes, but the backup has :size.",
                    copied = copied,
                    size = size
                ));
            }

            // What is encrypted has no checksum to compare, and its size was checked...
            let differs = kept
                .iter()
                .any(|(kind, sum)| made.get(kind).is_some_and(|other| !other.eq_ignore_ascii_case(sum)));
            match differs {
                true => Err(lang::get!("The copy differs from the backup.")),
                false => Ok(()),
            }
        })
        .await
}

/// Puts the key that opens a copy of Layer8's own backup beside it, unless that key is there already. Another
/// one there stays.
async fn keep_key_beside(target: &Storage, path: &str, key: &CryptKey) -> Result<(), String> {
    let file = key_file(path);

    if !target.has_plain_file(&file).await? {
        let encrypted = key.encrypted().map_err(|error| error.to_string())?;
        return target.write_plain(&file, &encrypted).await;
    }

    let kept = target.read_plain(&file).await?;
    match CryptKey::decrypt(kept.trim()).is_ok_and(|kept| kept == *key) {
        true => Ok(()),
        false => Err(lang::get!(
            "Another key is already where the key of the copy goes, so nothing was copied or replaced."
        )),
    }
}

/// Whether two storages keep their files in one folder, so that a copy at one would be the backup at the other.
/// Places that hide it, such as one server by two names that don't share an address, aren't known.
pub async fn keep_files_alike(one: &BackupDestination, other: &BackupDestination) -> bool {
    let place = |storage: &BackupDestination| {
        storage.decrypted().map_or_else(
            |_| Place::of("", &storage.folder),
            |config| Place::of(&config, &storage.folder),
        )
    };
    let (one, other) = (place(one), place(other));
    let start = |place: &Place| {
        place
            .through
            .as_ref()
            .map_or(&place.names, |through| &through.names)
            .clone()
    };

    known_same_host(&one, &other).await
        && alignment_of(&one, &other).await == Some(Alignment::Same)
        && one.reads_like(&other)
        && start(&one) == start(&other)
}

/// Records how a try ended, unless the copy was taken for another try meanwhile. A failed try is followed by
/// another one later, until there were enough.
async fn finish_try(copy: &mut BackupCopy, copied: Result<(), String>) -> laravel::Result<()> {
    let now = laravel::now();
    let this_try = || {
        BackupCopy::query()
            .filter(BackupCopy::id.eq(copy.id))
            .filter(BackupCopy::status.eq(CopyStatus::Running))
            .filter(BackupCopy::tries.eq(copy.tries))
    };
    let retry_after = usize::try_from(copy.tries - 1)
        .ok()
        .and_then(|done| RETRY_AFTER_MINUTES.get(done))
        .filter(|_| copy.tries < COPY_TRIES);

    match (copied, retry_after) {
        (Ok(()), _) => {
            this_try()
                .update()
                .status(CopyStatus::Succeeded)
                .failure(None::<String>)
                .retry_at(None::<Timestamp>)
                .finished_at(now.timestamp())
                .await?
        }
        (Err(failure), Some(minutes)) => {
            this_try()
                .update()
                .status(CopyStatus::Waiting)
                .failure(failure)
                .retry_at((now + minutes.minutes()).timestamp())
                .await?
        }
        (Err(failure), None) => {
            this_try()
                .update()
                .status(CopyStatus::Failed)
                .failure(failure)
                .finished_at(now.timestamp())
                .await?
        }
    };

    copy.refresh().await
}

fn interrupted() -> String {
    lang::get!("It was interrupted before it was finished.")
}

impl Original {
    /// The backup of a copy, or `None` when it's gone.
    async fn of(copy: &BackupCopy) -> laravel::Result<Option<Self>> {
        if let Some(id) = copy.backup_id {
            let Some(backup) = Backup::find(id).await? else {
                return Ok(None);
            };

            return Ok(Some(Self {
                destination: BackupDestination::find_or_fail(backup.backup_destination_id).await?,
                key_id: backup.encryption_key_id,
                files: backup
                    .files
                    .0
                    .iter()
                    .map(|file| (file.path().to_owned(), file.size()))
                    .collect(),
                is_layer8: false,
            }));
        }

        let Some(backup) = SelfBackup::find(copy.self_backup_id.unwrap_or_default()).await? else {
            return Ok(None);
        };

        Ok(Some(Self {
            destination: BackupDestination::find_or_fail(backup.backup_destination_id).await?,
            key_id: backup.encryption_key_id,
            files: backup.path.zip(backup.size).into_iter().collect(),
            is_layer8: true,
        }))
    }
}
