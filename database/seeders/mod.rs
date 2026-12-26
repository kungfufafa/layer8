mod inventory;
mod master;

pub use inventory::inventory;
pub use master::master;

use laravel::db::seeder;

use crate::models::User;

/// Runs at every start of a deployed Layer8, so once someone uses it, what they renamed or deleted stays that way.
#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    if User::query().exists().await? {
        return Ok(());
    }

    master().await
}
