use laravel::model::update;
use laravel::task;

use crate::models::{LinkedAccount, SyncFailure};
use crate::sources;

/// Asks every linked account what it knows. The inventory itself isn't changed.
pub async fn sync_accounts() -> laravel::Result<()> {
    let accounts = LinkedAccount::query().order_by(LinkedAccount::id).get().await?;

    task::map(accounts, 4, sync_account).await?;

    Ok(())
}

async fn sync_account(mut account: LinkedAccount) -> laravel::Result<()> {
    let Ok(token) = account.decrypted_token() else {
        return update!(account {
            failure: SyncFailure::Unauthorized
        })
        .await;
    };

    match sources::observe(account.source, &token).await {
        Ok(observation) => {
            update!(account {
                observation,
                synced_at: laravel::now().timestamp(),
                failure: None,
            })
            .await
        }
        Err(error) => {
            tracing::warn!(account = account.name, %error, "a linked account couldn't be read");

            update!(account {
                failure: SyncFailure::from(&error)
            })
            .await
        }
    }
}
