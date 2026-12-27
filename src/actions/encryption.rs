//! Backups that a storage keeps encrypted with `rclone crypt`, and the keys that open them.

use laravel::lang;
use laravel::model::update;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::{after_checks, check_lock};
use crate::models::{BackupDestination, BackupKey, Change, ChangeAction, CryptKey};
use crate::support::rclone::{Storage, Visit};

/// A key as an admin keeps it elsewhere, which opens the backups that need it with `rclone` alone.
#[derive(Serialize)]
pub struct DisclosedKey {
    pub fingerprint: String,
    pub password: String,
    pub salt: String,
    /// Whether new backups are encrypted with it.
    pub is_current: bool,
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

    BackupKey::forget_unused(destination.id).await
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

        BackupKey::forget_unused(destination.id).await
    })
    .await
}

/// The keys of a storage, newest first, for an admin to keep elsewhere. That it happened is recorded.
pub async fn disclose_keys(destination: &BackupDestination) -> laravel::Result<Vec<DisclosedKey>> {
    let keys = BackupKey::query()
        .filter(BackupKey::backup_destination_id.eq(destination.id))
        .latest(BackupKey::id)
        .get()
        .await?;
    let disclosed = keys
        .iter()
        .map(|key| {
            let CryptKey { password, salt } = key.decrypted()?;

            Ok(DisclosedKey {
                fingerprint: key.fingerprint.clone(),
                password,
                salt,
                is_current: Some(key.id) == destination.encryption_key_id,
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;

    let summary = lang::get!("The encryption keys of :name were shown.", name = destination.name);
    Change::record_about(destination, ChangeAction::Grant, summary).await?;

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
