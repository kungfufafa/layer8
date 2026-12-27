use laravel::crypt;
use laravel::model::{create, model};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Backup, BackupCopy, BackupDestination, SelfBackup};
use crate::support::credentials;

/// What `rclone crypt` encrypts the backups at a storage with. A storage gets a new one each time encryption is
/// turned on or renewed, and keeps the old ones for as long as a backup needs them.
#[model]
pub struct BackupKey {
    pub id: u64,
    pub backup_destination_id: u64,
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

    /// Deletes the keys of a storage that it doesn't encrypt with anymore and that no backup needs.
    pub async fn forget_unused(destination_id: u64) -> laravel::Result<()> {
        let current = BackupDestination::find(destination_id)
            .await?
            .and_then(|destination| destination.encryption_key_id);
        let keys = Self::query()
            .filter(Self::backup_destination_id.eq(destination_id))
            .get()
            .await?;

        for key in keys.into_iter().filter(|key| Some(key.id) != current) {
            let is_needed = Backup::query()
                .filter(Backup::encryption_key_id.eq(key.id))
                .exists()
                .await?
                || SelfBackup::query()
                    .filter(SelfBackup::encryption_key_id.eq(key.id))
                    .exists()
                    .await?
                || BackupCopy::query()
                    .filter(BackupCopy::encryption_key_id.eq(key.id))
                    .exists()
                    .await?;

            if !is_needed {
                key.delete().await?;
            }
        }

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
