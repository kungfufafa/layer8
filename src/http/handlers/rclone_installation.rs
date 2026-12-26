use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::install_rclone;
use crate::http::inventory::toast;

/// Installs the `rclone` that storages are reached with, for an admin who doesn't want to do it on the server.
pub async fn store() -> laravel::Result<Redirect> {
    match install_rclone().await? {
        Ok(version) => toast(&lang::get!(":version was installed.", version = version)),
        Err(failure) => invalid!(rclone => failure),
    }
}
