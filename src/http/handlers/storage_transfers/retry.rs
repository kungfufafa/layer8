use laravel::auth::Auth;
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use super::seen;
use crate::actions::retry_transfer;
use crate::http::inventory::toast;
use crate::models::{Clearance, StorageTransfer, User};

/// Copies again what a copy that failed or was stopped left out. Files that came along already are skipped.
pub async fn store(auth: Auth<User>, mut storage_transfer: StorageTransfer) -> laravel::Result<Redirect> {
    let user = seen(&auth, &storage_transfer).await?;

    match retry_transfer(&Clearance::current()?, &user, &mut storage_transfer).await? {
        Ok(()) => toast(&lang::get!("The copy goes on where it stopped.")),
        Err(told) => invalid!(storage_transfer => told),
    }
}
