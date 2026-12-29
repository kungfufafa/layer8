use laravel::crypt;
use laravel::model::{create, model};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::BackupDestination;
use crate::support::credentials;

/// What `rclone crypt` encrypts the backups at a storage with. A storage gets a new one each time encryption is
/// turned on or renewed. None is ever deleted, since files that Layer8 doesn't know of may still need it.
#[model]
pub struct BackupKey {
    pub id: u64,
    pub backup_destination_id: u64,
    /// The name of its storage once that was removed.
    pub storage_name: Option<String>,
    /// A [`CryptKey`], encrypted with `APP_KEY`.
    #[serde(skip)]
    pub secret: String,
    /// Tells keys apart without helping anyone to guess one.
    pub fingerprint: String,
    pub created_at: Timestamp,
}

/// The password and the salt of `rclone crypt`, which open the backups that were encrypted with them, also
/// without Layer8.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CryptKey {
    pub password: String,
    pub salt: String,
}

impl BackupKey {
    /// Keeps a key for a storage.
    pub async fn keep(destination: &BackupDestination, key: &CryptKey) -> laravel::Result<Self> {
        create!(Self {
            backup_destination_id: destination.id,
            secret: key.encrypted()?,
            fingerprint: credentials::fingerprint(key.password.as_bytes()),
            created_at: laravel::now().timestamp(),
        })
        .await
    }

    pub fn decrypted(&self) -> laravel::Result<CryptKey> {
        CryptKey::decrypt(&self.secret)
    }

    /// Keeps the keys of a storage that is removed, under the name that it had. Keys of an earlier storage
    /// that had the same id keep their own name.
    pub async fn outlive(destination: &BackupDestination) -> laravel::Result<()> {
        Self::query()
            .filter(Self::backup_destination_id.eq(destination.id))
            .filter(Self::storage_name.is_null())
            .update()
            .storage_name(destination.name.clone())
            .await?;

        Ok(())
    }
}

impl CryptKey {
    pub fn random() -> laravel::Result<Self> {
        Ok(Self {
            password: random_text()?,
            salt: random_text()?,
        })
    }

    /// As it's kept in the database and next to Layer8's own backups.
    pub fn encrypted(&self) -> laravel::Result<String> {
        let secret = serde_json::to_string(self)?;

        crypt::encrypt_string(&secret)
    }

    pub fn decrypt(encrypted: &str) -> laravel::Result<Self> {
        Ok(serde_json::from_str(&crypt::decrypt_string(encrypted)?)?)
    }
}

/// 32 random bytes, written in letters and digits that every settings file takes.
fn random_text() -> laravel::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
