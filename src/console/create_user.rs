use laravel::console::{Choice, Console, command};
use laravel::model::create;

use crate::models::{Role, User};

/// Create someone who can log in...
#[command("user:create")]
async fn create_user(console: &mut Console) -> laravel::Result<()> {
    let name = console.ask("Name").required(true).await?;
    let email = console.ask("Email address").required(true).await?.to_lowercase();
    let password = console.password("Password").required(true).await?;
    let role = console
        .choice(
            "Role",
            [
                Choice::new(Role::Admin, "Admin").hint("Everything, also logins and changes at providers"),
                Choice::new(Role::Editor, "Editor").hint("Keeps the inventory up to date"),
                Choice::new(Role::Viewer, "Viewer").hint("Only looks"),
            ],
        )
        .default(Role::Viewer)
        .await?;

    if User::query().filter(User::email.eq(&email)).exists().await? {
        console.error("Someone already uses this email address.");

        return Ok(());
    }

    create!(User {
        name,
        email: &email,
        password: &password,
        role,
    })
    .await?;

    console.info(format!("{email} can log in now."));

    Ok(())
}
