use laravel::console::{Console, command};

use crate::actions::{RESET_LINK_MINUTES, make_reset_link};
use crate::models::User;

/// Print a link for someone to choose a new password, for an admin who can't log in anymore.
#[command("user:reset-password")]
async fn reset_password(
    /// The email address that they log in with.
    email: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    let email = email.to_lowercase();

    let Some(user) = User::query().filter(User::email.eq(&email)).first().await? else {
        console.error("Nobody uses this email address.");

        return Ok(1);
    };
    let link = make_reset_link(&user).await?;

    console.line(&link.url);
    console.info(format!(
        "{email} can choose a new password at this link in the next {RESET_LINK_MINUTES} minutes. It works once."
    ));

    Ok(0)
}
