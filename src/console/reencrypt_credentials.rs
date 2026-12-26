use laravel::console::{Console, command};
use laravel::lang;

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

    if reencryption.unreadable.is_empty() {
        return Ok(0);
    }

    console.error(lang::get!(
        "No key opens these :count secrets, so they stay as they are:",
        count = reencryption.unreadable.len()
    ));
    console.table(
        [
            lang::get!("Table"),
            lang::get!("Column"),
            "ID".to_owned(),
            lang::get!("Name"),
        ],
        reencryption.unreadable.iter().map(|unreadable| {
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
