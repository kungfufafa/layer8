use laravel::prelude::*;

use crate::actions::start_rclone_installation;

/// Installs the `rclone` that storages are reached with, for an admin who doesn't want to do it on the server. The
/// page follows it until it is done.
pub async fn store() -> laravel::Result<Redirect> {
    start_rclone_installation().await?;

    Ok(Redirect::back())
}
