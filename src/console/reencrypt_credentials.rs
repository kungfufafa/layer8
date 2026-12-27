use laravel::console::{Console, command};
use laravel::lang;

use crate::actions::rewrite_key_files;
use crate::support::credentials;

/// Encrypt every stored login and key again with APP_KEY, after APP_KEY was changed and the old one was
/// put in APP_PREVIOUS_KEYS. Remove the old key only after this found nothing left that no key opens.
#[command("credentials:reencrypt")]
async fn reencrypt_credentials(console: &mut Console) -> laravel::Result<u8> {
    let reencryption = credentials::reencrypt().await?;

    console.info(lang::get!(
        ":count secrets were encrypted again with the current key.",
        count = reencryption.changed
    ));

    if reencryption.changed_history > 0 {
        console.info(lang::get!(
            "What :count changes in the history hid was encrypted again too.",
            count = reencryption.changed_history
        ));
    }

    let (written, failed) = rewrite_key_files().await?;

    if written > 0 {
        console.info(lang::get!(
            ":count key files next to encrypted backups of Layer8 were written again.",
            count = written
        ));
    }

    for (storage, reason) in &failed {
        console.error(lang::get!(
            "A key file at :storage couldn't be written again: :reason",
            storage = storage.clone(),
            reason = reason.clone()
        ));
    }

    let unopened = &reencryption.unreadable;

    if unopened.history > 0 {
        console.error(lang::get!(
            "No key opens what :count changes in the history hid, so it stays as it is.",
            count = unopened.history
        ));
    }

    if unopened.credentials.is_empty() {
        return Ok(u8::from(unopened.history > 0 || !failed.is_empty()));
    }

    console.error(lang::get!(
        "No key opens these :count secrets, so they stay as they are:",
        count = unopened.credentials.len()
    ));
    console.table(
        [
            lang::get!("Table"),
            lang::get!("Column"),
            "ID".to_owned(),
            lang::get!("Name"),
        ],
        unopened.credentials.iter().map(|unreadable| {
            [
                unreadable.table.to_owned(),
                unreadable.column.to_owned(),
                unreadable.id.to_string(),
                unreadable.label.clone(),
            ]
        }),
    );

    Ok(1)
}
