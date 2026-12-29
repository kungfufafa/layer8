//! The secrets that Layer8 keeps in its own database, encrypted with `APP_KEY`.

use hmac::{Hmac, KeyInit, Mac};
use laravel::crypt::Encrypter;
use laravel::db::{self, Values, col};
use laravel::model::Model;
use sha2::Sha256;

use crate::models::{
    AiConnection, AlertSending, BackupDestination, BackupKey, Change, ImportDraft, LinkedAccount, NotificationChannel,
    SshKey, StorageTransfer, User,
};

/// How many rows are read at once, because the change history can be long.
const CHUNK: u64 = 500;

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

/// What none of the keys opens: logins and keys by name, and changes in the history by their number, because
/// the history can be long and holds no login.
#[derive(Debug, Default)]
pub struct Unopened {
    pub credentials: Vec<Unreadable>,
    pub history: usize,
}

/// What became of a secret that was to be encrypted again.
enum Outcome {
    Kept,
    Changed,
    Unreadable,
}

#[derive(Debug, Default)]
pub struct Reencryption {
    /// Logins and keys.
    pub changed: usize,
    /// Changes in the history whose hidden values were encrypted again.
    pub changed_history: usize,
    pub unreadable: Unopened,
}

/// Every column that keeps a secret encrypted with `APP_KEY`. A test fails when anything else is
/// encrypted, because a secret that isn't here is lost once its key is forgotten.
pub fn encrypted_columns() -> [EncryptedColumn; 12] {
    [
        EncryptedColumn::of::<AiConnection>("api_key", "name"),
        EncryptedColumn::of::<AlertSending>("payload", "state"),
        EncryptedColumn::of::<BackupDestination>("config", "name"),
        EncryptedColumn::of::<BackupKey>("secret", "fingerprint"),
        EncryptedColumn::of::<Change>("secret_diff", "summary"),
        EncryptedColumn::of::<ImportDraft>("sheet", "file_name"),
        EncryptedColumn::of::<LinkedAccount>("token", "name"),
        EncryptedColumn::of::<NotificationChannel>("token", "name"),
        EncryptedColumn::of::<NotificationChannel>("settings", "name"),
        EncryptedColumn::of::<SshKey>("private_key", "name"),
        EncryptedColumn::of::<StorageTransfer>("failure", "source_name"),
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
            let mut after = 0;

            while let Some(rows) = encrypted.rows_after(after).await? {
                after = rows.last().map_or(after, |row| row.0);

                for (id, value, label) in rows {
                    match encrypted.reencrypt(&keys, id, value).await? {
                        Outcome::Kept => {}
                        Outcome::Unreadable => reencryption.unreadable.add(&encrypted, id, label),
                        Outcome::Changed if encrypted.is_history() => reencryption.changed_history += 1,
                        Outcome::Changed => reencryption.changed += 1,
                    }
                }
            }
        }

        Ok(reencryption)
    })
    .await
}

/// The secrets that none of the keys opens, such as after a backup was restored without its key.
pub async fn unreadable() -> laravel::Result<Unopened> {
    let keys = Keys::of_app()?;
    let mut unopened = Unopened::default();

    for encrypted in encrypted_columns() {
        let mut after = 0;

        while let Some(rows) = encrypted.rows_after(after).await? {
            after = rows.last().map_or(after, |row| row.0);

            for (id, value, label) in rows {
                if keys.all.decrypt_string(&value).is_err() {
                    unopened.add(&encrypted, id, label);
                }
            }
        }
    }

    Ok(unopened)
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

    /// The next rows after `after` that keep a secret, or `None` after the last.
    async fn rows_after(&self, after: u64) -> laravel::Result<Option<Vec<(u64, String, String)>>> {
        // A database of an older Layer8, such as one that was just restored, lacks the newer columns...
        let connection = db::default_connection()?;

        if !connection
            .schema()
            .has_columns(self.table, [self.column, self.label])
            .await?
        {
            return Ok(None);
        }

        let rows: Vec<(u64, String, String)> = db::table(self.table)
            .select(["id", self.column, self.label])
            .filter(col(self.column).is_not_null() & col("id").gt(after))
            .order_by("id")
            .limit(CHUNK)
            .get()
            .await?;

        Ok((!rows.is_empty()).then_some(rows))
    }

    /// Encrypts a secret again only where its row still holds the value that was read, and otherwise reads the
    /// row again, so that a login that the running Layer8 renewed meanwhile isn't overwritten with the old one.
    async fn reencrypt(&self, keys: &Keys, id: u64, mut value: String) -> laravel::Result<Outcome> {
        let row = db::table(self.table).filter(col("id").eq(id));

        loop {
            if keys.current.decrypt_string(&value).is_ok() {
                return Ok(Outcome::Kept);
            }
            let Ok(secret) = keys.all.decrypt_string(&value) else {
                return Ok(Outcome::Unreadable);
            };
            let updated = row
                .clone()
                .filter(col(self.column).eq(value))
                .update(Values::new().set(self.column, keys.current.encrypt_string(&secret)?))
                .await?;

            if updated > 0 {
                return Ok(Outcome::Changed);
            }
            // Locked, because MySQL would read the row as this transaction first saw it.
            let Some(renewed) = row.clone().lock_for_update().value(self.column).await? else {
                return Ok(Outcome::Kept);
            };
            value = renewed;
        }
    }

    fn is_history(&self) -> bool {
        self.table == Change::META.table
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

impl Unopened {
    pub fn is_empty(&self) -> bool {
        self.credentials.is_empty() && self.history == 0
    }

    fn add(&mut self, encrypted: &EncryptedColumn, id: u64, label: String) {
        if encrypted.is_history() {
            self.history += 1;
        } else {
            self.credentials.push(encrypted.unreadable(id, label));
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
