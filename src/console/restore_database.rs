use std::path::Path;

use laravel::console::{Console, command};
use laravel::lang;

use crate::actions::{restore_self, restore_self_from, restore_self_from_input, self_backup_destination};

/// Restore Layer8's own database from a backup: a file on this computer, the standard input with "-", or a
/// file at a storage with --storage. Stop web, queue, and scheduler five minutes before, and start them again
/// afterwards.
#[command("db:restore")]
async fn restore_database(
    /// The path of the backup, "-" for the standard input, or with --storage the name that `db:backups` lists.
    backup: String,
    /// The name of the storage that keeps the backup, which can be the one that keeps its second copy.
    #[arg(long)]
    storage: Option<String>,
    /// The contents of the key file that lies next to an encrypted backup at its storage.
    #[arg(long)]
    key: Option<String>,
    /// Replace a database that has users in it already.
    #[arg(long)]
    force: bool,
    /// Go on although web, queue, or scheduler gave a sign of life in the last five minutes, because they're
    /// stopped anyway.
    #[arg(long)]
    ignore_heartbeats: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let restored = match storage {
        None if backup == "-" => restore_self_from_input(key.as_deref(), force, ignore_heartbeats).await?,
        None => restore_self(Path::new(&backup), key.as_deref(), force, ignore_heartbeats).await?,
        Some(storage) => match self_backup_destination(Some(&storage)).await? {
            Ok(destination) => restore_self_from(&destination, &backup, force, ignore_heartbeats).await?,
            Err(failure) => Err(failure),
        },
    };

    let restored = match restored {
        Ok(restored) => restored,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };

    console.info(lang::get!(
        "Layer8's database was restored, with :count users.",
        count = restored.users
    ));

    if let Some(previous) = &restored.previous {
        console.line(lang::get!(
            "The database as it was before is kept at :path.",
            path = previous.display().to_string()
        ));
    }

    if !restored.unreadable.credentials.is_empty() {
        console.warn(lang::get!(
            "APP_KEY doesn't open :count logins and keys in it.",
            count = restored.unreadable.credentials.len()
        ));
    }

    if restored.unreadable.history > 0 {
        console.warn(lang::get!(
            "APP_KEY doesn't open what :count changes in the history hid.",
            count = restored.unreadable.history
        ));
    }

    if !restored.unreadable.is_empty() {
        console.warn(lang::get!(
            "Put the APP_KEY that the backup was made with in APP_PREVIOUS_KEYS, then run credentials:reencrypt."
        ));

        if let Some(fingerprint) = &restored.key_fingerprint {
            console.warn(lang::get!(
                "That APP_KEY has the fingerprint :fingerprint.",
                fingerprint = fingerprint
            ));
        }
    }

    console.line(lang::get!(
        "Start web, queue, and scheduler again, which add the tables of a newer Layer8 first."
    ));

    Ok(0)
}
