//! Backups that a storage keeps encrypted with `rclone crypt`, and the keys that open them.

use laravel::lang;
use laravel::model::update;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::{after_checks, check_lock};
use crate::models::{BackupDestination, BackupKey, Change, ChangeAction, CryptKey, Subject, SubjectType};
use crate::support::rclone::{Storage, Visit, crypt_section};

/// What the settings of a disclosed key call the storage, which the admin names as their own `rclone` does.
const STORAGE: &str = "PENYIMPANAN";

/// A key as an admin keeps it elsewhere, which opens the backups that need it with `rclone` alone.
#[derive(Serialize)]
pub struct DisclosedKey {
    pub fingerprint: String,
    pub password: String,
    pub salt: String,
    /// Whether new backups are encrypted with it.
    pub is_current: bool,
    /// The settings of an `rclone` place that opens what the key encrypted, unless `rclone` isn't installed to
    /// write them.
    pub settings: Option<String>,
}

/// The keys of a storage, under its name.
#[derive(Serialize)]
pub struct StorageKeys {
    pub storage_name: String,
    pub keys: Vec<DisclosedKey>,
}

/// Opens a storage the way that a backup is kept there: encrypted with this key, or as it is.
pub async fn open_storage(destination: &BackupDestination, key: Option<&CryptKey>) -> Result<Storage, String> {
    let config = destination.decrypted().map_err(|_| {
        lang::get!(
            "APP_KEY doesn't open the settings of :storage.",
            storage = destination.name.clone()
        )
    })?;

    match key {
        Some(key) => Storage::open_encrypted(&config, &destination.folder, key).await,
        None => Storage::open(&config, &destination.folder).map_err(|error| error.to_string()),
    }
}

/// The key that something was encrypted with, or `None` for what is kept as it is.
pub async fn crypt_key(id: Option<u64>) -> laravel::Result<Result<Option<CryptKey>, String>> {
    let Some(id) = id else {
        return Ok(Ok(None));
    };
    let Some(key) = BackupKey::find(id).await? else {
        return Ok(Err(lang::get!("The key that it was encrypted with is gone.")));
    };

    Ok(key
        .decrypted()
        .map(Some)
        .map_err(|_| lang::get!("APP_KEY doesn't open the key that it was encrypted with.")))
}

/// Encrypts what is kept at a storage from now on with a new key, after trying it there. What was kept
/// before stays as it is, and keeps its key.
pub async fn encrypt_storage(destination: &mut BackupDestination) -> laravel::Result<()> {
    after_checks(check_lock(destination)?, || encrypt(destination)).await
}

async fn encrypt(destination: &mut BackupDestination) -> laravel::Result<()> {
    destination.refresh().await?;
    let was_encrypted = destination.encryption_key_id.is_some();
    let key = CryptKey::random()?;

    // A storage that waits for a login is tried by its first backup...
    if destination.checked_at.is_some()
        && let Err(failure) = try_out(destination, &key).await?
    {
        invalid!(destination => lang::get!("Encryption couldn't be tried there: :reason", reason = failure));
    }

    let key = BackupKey::keep(destination, &key).await?;
    update!(destination {
        encryption_key_id: key.id
    })
    .await?;
    let summary = match was_encrypted {
        true => lang::get!(
            "New backups at :name are encrypted with a new key.",
            name = destination.name
        ),
        false => lang::get!("New backups at :name are encrypted.", name = destination.name),
    };
    Change::record_about(&*destination, ChangeAction::Update, summary).await?;

    Ok(())
}

/// Keeps what is kept at a storage from now on as it is. What was encrypted stays so, and keeps its key.
pub async fn stop_encrypting(destination: &mut BackupDestination) -> laravel::Result<()> {
    after_checks(check_lock(destination)?, || async {
        destination.refresh().await?;
        update!(destination {
            encryption_key_id: None
        })
        .await?;
        let summary = lang::get!(
            "New backups at :name aren't encrypted anymore.",
            name = destination.name
        );
        Change::record_about(&*destination, ChangeAction::Update, summary).await?;

        Ok(())
    })
    .await
}

/// The keys of a storage, newest first, for an admin to keep elsewhere. That it happened is recorded.
pub async fn disclose_keys(destination: &BackupDestination) -> laravel::Result<StorageKeys> {
    let keys = BackupKey::query()
        .filter(BackupKey::backup_destination_id.eq(destination.id))
        .filter(BackupKey::storage_name.is_null())
        .latest(BackupKey::id)
        .get()
        .await?;
    let remote = format!("{STORAGE}:{}", destination.folder);
    let disclosed = disclosed(&keys, destination.encryption_key_id, &remote).await?;

    let summary = lang::get!("The encryption keys of :name were shown.", name = destination.name);
    Change::record_about(destination, ChangeAction::Grant, summary).await?;

    Ok(StorageKeys {
        storage_name: destination.name.clone(),
        keys: disclosed,
    })
}

/// The keys of the storages that were removed, under the names that they had, newest first. That it happened
/// is recorded for each.
pub async fn disclose_removed_keys() -> laravel::Result<Vec<StorageKeys>> {
    let keys = BackupKey::query()
        .filter(BackupKey::storage_name.is_not_null())
        .latest(BackupKey::id)
        .get()
        .await?;
    let mut storages: Vec<(u64, String)> = Vec::new();
    for key in &keys {
        let storage = (key.backup_destination_id, key.storage_name.clone().unwrap_or_default());
        if !storages.contains(&storage) {
            storages.push(storage);
        }
    }

    let mut removed = Vec::new();
    for (id, storage_name) in storages {
        let own: Vec<BackupKey> = keys
            .iter()
            .filter(|key| key.backup_destination_id == id)
            .cloned()
            .collect();
        let keys = disclosed(&own, None, &format!("{STORAGE}:FOLDER")).await?;
        let summary = lang::get!("The encryption keys of :name were shown.", name = storage_name.clone());
        let subject = Subject {
            subject_type: SubjectType::Storage,
            id,
            name: storage_name.clone(),
        };
        Change::record_about(subject, ChangeAction::Grant, summary).await?;
        removed.push(StorageKeys { storage_name, keys });
    }

    Ok(removed)
}

async fn disclosed(keys: &[BackupKey], current: Option<u64>, remote: &str) -> laravel::Result<Vec<DisclosedKey>> {
    let mut disclosed = Vec::new();

    for key in keys {
        let crypt = key.decrypted()?;
        let settings = crypt_section(&format!("layer8-{}", key.fingerprint), remote, &crypt)
            .await
            .ok();
        disclosed.push(DisclosedKey {
            fingerprint: key.fingerprint.clone(),
            password: crypt.password,
            salt: crypt.salt,
            is_current: Some(key.id) == current,
            settings,
        });
    }

    Ok(disclosed)
}

/// Writes, reads, and deletes something there through the encryption, and keeps the settings as `rclone`
/// left them.
async fn try_out(destination: &mut BackupDestination, key: &CryptKey) -> laravel::Result<Result<(), String>> {
    let storage = match open_storage(destination, Some(key)).await {
        Ok(storage) => storage,
        Err(failure) => return Ok(Err(failure)),
    };
    let tried = storage.inspect(Visit::Again).await.map(drop);
    destination.keep_config(&storage).await?;

    Ok(tried)
}
