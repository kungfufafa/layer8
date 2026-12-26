use laravel::auth::social::{self, Provider, Token};
use laravel::config::social::Credentials;
use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::authorize_destination;
use crate::http::handlers::backups;
use crate::http::inventory::notify;
use crate::models::{Access, BackupDestination};
use crate::support::rclone;

pub const CALLBACK: &str = "/auth/google/callback";

const PENDING: &str = "authorizing_destination";

const PENDING_ACCESS: &str = "authorizing_access";

/// Sends someone to Google, to let Layer8 keep files at their Drive.
pub async fn create(backup_destination: BackupDestination, session: Session) -> laravel::Result<Redirect> {
    let access = backup_destination.access;

    redirect(&backup_destination, access, &session)
}

/// Where Google sends them back to.
pub async fn store(session: Session) -> laravel::Result<Redirect> {
    let Some(id) = session.pull::<u64>(PENDING) else {
        return Ok(redirect!(backups::index));
    };
    let mut destination = BackupDestination::find_or_fail(id).await?;
    let access = session.pull::<Access>(PENDING_ACCESS).unwrap_or(destination.access);
    let login = social::provider(Provider::GOOGLE)
        .client(credentials(&destination)?)
        .user()
        .await;

    match login {
        Ok(user) => {
            let config = with_login(&destination.decrypted()?, &user.token, access);
            authorize_destination(&mut destination, access, &config).await?;
        }
        Err(social::Error::Denied) => {}
        Err(social::Error::Provider(error)) => {
            tracing::warn!(%error, "Google refused a login");
            let failure = lang::get!("Google refused the login. Check the client ID and the client secret.");
            update!(destination { failure }).await?;
        }
        Err(error) => return Err(error.into()),
    }

    if destination.checked_at.is_some() && destination.failure.is_none() {
        notify(&lang::get!(":name was added.", name = destination.name))?;
    }

    Ok(redirect!(backups::index))
}

/// Sends someone to log in for the access that the place should have from then on.
pub fn redirect(destination: &BackupDestination, access: Access, session: &Session) -> laravel::Result<Redirect> {
    session.put(PENDING, destination.id);
    session.put(PENDING_ACCESS, access);
    let scope = format!("https://www.googleapis.com/auth/{}", drive_scope(access));

    social::provider(Provider::GOOGLE)
        .client(credentials(destination)?)
        .scopes([scope])
        // Without these, Google only lets anyone in for an hour...
        .with([("access_type", "offline"), ("prompt", "consent")])
        .redirect()
}

fn credentials(destination: &BackupDestination) -> laravel::Result<Credentials> {
    let settings = rclone::sections(&destination.decrypted()?);
    let read = |key: &str| settings.values().find_map(|section| section.get(key).cloned());

    Ok(Credentials {
        client_id: read("client_id").unwrap_or_default(),
        client_secret: read("client_secret").unwrap_or_default(),
        redirect: Some(CALLBACK.to_owned()),
    })
}

/// What Layer8 may see at a Drive: only the files that it made itself, or all of them.
pub fn drive_scope(access: Access) -> &'static str {
    match access {
        Access::BackupsOnly => "drive.file",
        Access::AllFiles => "drive",
    }
}

/// Adds a login to settings, in the way that `rclone` keeps it, with the access that it was given for.
fn with_login(config: &str, token: &Token, access: Access) -> String {
    let token = json!({
        "access_token": token.access,
        "token_type": "Bearer",
        "refresh_token": token.refresh,
        "expiry": token.expires_at,
    });
    let settings: Vec<&str> = config
        .lines()
        .filter(|line| !line.starts_with("token = ") && !line.starts_with("scope = "))
        .collect();
    let scope = drive_scope(access);

    format!("{}\nscope = {scope}\ntoken = {token}\n", settings.join("\n").trim_end())
}
