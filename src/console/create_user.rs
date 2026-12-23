use laravel::console::{Console, command};
use laravel::model::create;

use crate::models::User;

/// Create someone who can log in...
#[command("user:create")]
async fn create_user(console: &mut Console) -> laravel::Result<()> {
    let name = console.ask("Name").required(true).await?;
    let email = console.ask("Email address").required(true).await?.to_lowercase();
    let password = console.password("Password").required(true).await?;

    if User::query().filter(User::email.eq(&email)).exists().await? {
        console.error("Someone already uses this email address.");

        return Ok(());
    }

    create!(User {
        name,
        email: &email,
        password: &password,
    })
    .await?;

    console.info(format!("{email} can log in now."));

    Ok(())
}
