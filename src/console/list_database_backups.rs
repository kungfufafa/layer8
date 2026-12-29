use laravel::console::{Console, command};
use laravel::lang;

use crate::actions::{self_backup_destination, self_backup_files, storage_of};
use crate::support::credentials;

/// List the backups of Layer8's own database at a storage, with the fingerprint of the APP_KEY that each
/// one needs.
#[command("db:backups")]
async fn list_database_backups(
    /// The name of the storage, when it isn't the one of the schedule.
    #[arg(long)]
    storage: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let mut destination = match self_backup_destination(storage.as_deref()).await? {
        Ok(destination) => destination,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };
    let storage = match storage_of(&destination) {
        Ok(storage) => storage,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };
    let listed = self_backup_files(&storage).await;
    destination.keep_config(&storage).await?;

    let files = match listed {
        Ok(files) => files,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };

    if files.is_empty() {
        console.info(lang::get!(
            "There are no backups of Layer8 at :storage yet.",
            storage = destination.name
        ));

        return Ok(0);
    }

    let fingerprints = credentials::fingerprints()?;
    let key = |fingerprint: &str| match fingerprints.iter().position(|known| known == fingerprint) {
        Some(0) => format!("{fingerprint} (APP_KEY)"),
        Some(_) => format!("{fingerprint} (APP_PREVIOUS_KEYS)"),
        None => fingerprint.to_owned(),
    };

    console.table(
        [
            lang::get!("File"),
            lang::get!("Made"),
            lang::get!("Size"),
            lang::get!("Key"),
            lang::get!("Encrypted"),
        ],
        files.iter().rev().map(|file| {
            [
                file.name.clone(),
                file.made_at_utc(),
                size(file.size),
                key(&file.key_fingerprint),
                match file.is_encrypted {
                    true => lang::get!("Yes"),
                    false => lang::get!("No"),
                },
            ]
        }),
    );

    Ok(0)
}

/// Writes a size in bytes the way that the pages do.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;

    while size >= 1000.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }

    format!("{size:.1} {}", UNITS[unit])
}
