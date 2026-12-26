use laravel::console::{Console, command};
use laravel::lang;

use crate::actions::{back_up_self, begin_self_backup, self_backup_destination};
use crate::models::BackupStatus;

/// Back up Layer8's own database to a storage now. The backup doesn't hold APP_KEY, which the logins and
/// keys in it need, so keep APP_KEY somewhere else too.
#[command("db:backup")]
async fn back_up_database(
    /// The name of the storage, when it isn't the one of the schedule.
    #[arg(long)]
    storage: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let destination = match self_backup_destination(storage.as_deref()).await? {
        Ok(destination) => destination,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };

    let Some(backup) = begin_self_backup(destination.id).await? else {
        console.error(lang::get!("A backup of Layer8 is running already."));

        return Ok(1);
    };

    let backup = console
        .spin(lang::get!("Backing up Layer8's database..."), async move || {
            back_up_self(backup).await
        })
        .await?;

    if backup.status != BackupStatus::Succeeded {
        let failure = backup.failure.unwrap_or_default();
        console.error(lang::get!("The backup failed: :reason", reason = failure));

        return Ok(1);
    }

    console.info(lang::get!(
        "Layer8's database is kept at :storage as :path.",
        storage = destination.name,
        path = backup.path.unwrap_or_default()
    ));
    console.line(lang::get!(
        "It needs the APP_KEY whose fingerprint is :fingerprint, which isn't in it.",
        fingerprint = backup.key_fingerprint
    ));

    Ok(0)
}
