//! The secrets that Layer8 keeps in its own database, encrypted with `APP_KEY`.

use hmac::{Hmac, KeyInit, Mac};
use laravel::crypt::Encrypter;
use laravel::db::{self, Values, col};
use laravel::model::Model;
use sha2::Sha256;

use crate::models::{AiConnection, BackupDestination, LinkedAccount, NotificationChannel, SshKey, User};

/// A column that keeps a secret encrypted with `APP_KEY`.
pub struct EncryptedColumn {
    /// The name of the model, which is used wherever the column is encrypted.
    pub model: &'static str,
    pub table: &'static str,
    pub column: &'static str,
    /// The column that tells people which row it is.
    pub label: &'static str,
}

/// A secret that none of the keys opens.
#[derive(Debug, PartialEq)]
pub struct Unreadable {
    pub table: &'static str,
    pub column: &'static str,
    pub id: u64,
    pub label: String,
}

#[derive(Debug, Default)]
pub struct Reencryption {
    pub changed: usize,
    pub unreadable: Vec<Unreadable>,
}

/// Every column that keeps a secret encrypted with `APP_KEY`. A test fails when anything else is
/// encrypted, because a secret that isn't here is lost once its key is forgotten.
pub fn encrypted_columns() -> [EncryptedColumn; 6] {
    [
        EncryptedColumn::of::<AiConnection>("api_key", "name"),
        EncryptedColumn::of::<BackupDestination>("config", "name"),
        EncryptedColumn::of::<LinkedAccount>("token", "name"),
        EncryptedColumn::of::<NotificationChannel>("token", "name"),
        EncryptedColumn::of::<SshKey>("private_key", "name"),
        EncryptedColumn::of::<User>("two_factor_secret", "email"),
    ]
}

/// Encrypts every secret again with the current key, so that the keys in `APP_PREVIOUS_KEYS` can be
/// forgotten. What the current key encrypted stays as it is, so it can run again without harm.
pub async fn reencrypt() -> laravel::Result<Reencryption> {
    let keys = Keys::of_app()?;

    db::transaction(async |_| {
        let mut reencryption = Reencryption::default();

        for encrypted in encrypted_columns() {
            for (id, value, label) in encrypted.rows().await? {
                if keys.current.decrypt_string(&value).is_ok() {
                    continue;
                }

                let Ok(secret) = keys.all.decrypt_string(&value) else {
                    reencryption.unreadable.push(encrypted.unreadable(id, label));
                    continue;
                };
                let value = keys.current.encrypt_string(&secret)?;
                db::table(encrypted.table)
                    .filter(col("id").eq(id))
                    .update(Values::new().set(encrypted.column, value))
                    .await?;
                reencryption.changed += 1;
            }
        }

        Ok(reencryption)
    })
    .await
}

/// The secrets that none of the keys opens, such as after a backup was restored without its key.
pub async fn unreadable() -> laravel::Result<Vec<Unreadable>> {
    let keys = Keys::of_app()?;
    let mut unreadable = Vec::new();

    for encrypted in encrypted_columns() {
        for (id, value, label) in encrypted.rows().await? {
            if keys.all.decrypt_string(&value).is_err() {
                unreadable.push(encrypted.unreadable(id, label));
            }
        }
    }

    Ok(unreadable)
}

/// Tells keys apart without helping anyone to guess one, because it's the start of a keyed hash of a
/// text that everyone knows.
pub fn fingerprint(key: &[u8]) -> String {
    let mut hash = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    hash.update(b"layer8 key fingerprint");

    hash.finalize().into_bytes()[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn current_fingerprint() -> laravel::Result<String> {
    Ok(fingerprint(Keys::of_app()?.current.key()))
}

/// The fingerprint of `APP_KEY`, then those of `APP_PREVIOUS_KEYS`.
pub fn fingerprints() -> laravel::Result<Vec<String>> {
    Ok(Keys::of_app()?.all.keys().map(fingerprint).collect())
}

impl EncryptedColumn {
    fn of<M: Model>(column: &'static str, label: &'static str) -> Self {
        Self {
            model: M::META.name,
            table: M::META.table,
            column,
            label,
        }
    }

    async fn rows(&self) -> laravel::Result<Vec<(u64, String, String)>> {
        // A database of an older Layer8, such as one that was just restored, lacks the newer columns...
        let connection = db::default_connection()?;

        if !connection
            .schema()
            .has_columns(self.table, [self.column, self.label])
            .await?
        {
            return Ok(Vec::new());
        }

        db::table(self.table)
            .select(["id", self.column, self.label])
            .filter(col(self.column).is_not_null())
            .order_by("id")
            .get()
            .await
    }

    fn unreadable(&self, id: u64, label: String) -> Unreadable {
        Unreadable {
            table: self.table,
            column: self.column,
            id,
            label,
        }
    }
}

struct Keys {
    current: Encrypter,
    /// The current key, then the previous ones.
    all: Encrypter,
}

impl Keys {
    fn of_app() -> laravel::Result<Self> {
        let all = Encrypter::from_config(&laravel::config().app)?;

        Ok(Self {
            current: Encrypter::new(all.key(), all.cipher())?,
            all,
        })
    }
}
