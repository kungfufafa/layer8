mod inventory;
mod master;

pub use inventory::inventory;
pub use master::master;

use laravel::db::seeder;

#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    master().await
}
