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

/// Checks linked accounts and connected servers, then applies safe differences automatically.
pub async fn refresh_inventory() -> laravel::Result<()> {
    task::try_join!(sync_accounts(), crate::actions::read_servers())?;
    Box::pin(crate::actions::apply_safe_differences()).await?;

    Ok(())
}

async fn sync_account(mut account: LinkedAccount) -> laravel::Result<()> {
    let Ok(access) = account.access() else {
        return update!(account {
            failure: SyncFailure::Unauthorized
        })
        .await;
    };

    match sources::observe(&access).await {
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
