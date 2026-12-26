use laravel::console::{Console, command};

use crate::actions::install_rclone;
use crate::support::rclone::{installed_path, program};

/// Install the rclone that Layer8 keeps files with into its own storage folder, unless it's there already.
#[command("rclone:install")]
async fn install(console: &mut Console) -> laravel::Result<u8> {
    let version = match install_rclone().await? {
        Ok(version) => version,
        Err(failure) => {
            console.error(failure);

            return Ok(1);
        }
    };
    console.info(format!("{version} is installed at {}.", installed_path().display()));

    if program() != installed_path().display().to_string() {
        console.line(format!("Layer8 runs {} instead, which comes first.", program()));
    }

    Ok(0)
}
