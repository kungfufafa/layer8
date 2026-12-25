use laravel::console::{Console, command};

use crate::actions::turn_off_two_factor;
use crate::models::User;

/// Turn two-factor login off for someone, when no admin can do it from the Users page. That is
/// the way back in once APP_KEY changed and nobody's secret can be read anymore.
#[command("user:reset-two-factor")]
async fn reset_two_factor(console: &mut Console) -> laravel::Result<()> {
    let email = console.ask("Email address").required(true).await?.to_lowercase();

    let Some(user) = User::query().filter(User::email.eq(&email)).first().await? else {
        console.error("Nobody uses this email address.");

        return Ok(());
    };
    turn_off_two_factor(&user).await?;

    console.info(format!("{email} can log in with their password alone now."));

    Ok(())
}
