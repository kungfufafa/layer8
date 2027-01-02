use laravel::lang;
use laravel::prelude::*;

use crate::actions::{apply_safe_differences, check_zones_at};
use crate::http::inventory::toast;
use crate::models::LinkedAccount;

/// Records what the linked accounts hold, once someone said that they're the right ones.
pub async fn store() -> laravel::Result<Redirect> {
    Box::pin(apply_safe_differences()).await?;

    for account in LinkedAccount::query().get().await? {
        check_zones_at(&account).await?;
    }

    toast(&lang::get!("Everything was recorded."))
}
