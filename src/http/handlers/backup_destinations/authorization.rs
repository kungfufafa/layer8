use laravel::auth::social::{self, Provider, Token};
use laravel::config::social::Credentials;
use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::authorize_destination;
use crate::http::handlers::backups;
use crate::http::inventory::notify;
use crate::models::BackupDestination;
use crate::support::rclone;

pub const CALLBACK: &str = "/auth/google/callback";

/// Lets Layer8 only see the files that it made itself.
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

const PENDING: &str = "authorizing_destination";

/// Sends someone to Google, to let Layer8 keep files at their Drive.
pub async fn create(backup_destination: BackupDestination, session: Session) -> laravel::Result<Redirect> {
    redirect(&backup_destination, &session)
}

/// Where Google sends them back to.
pub async fn store(session: Session) -> laravel::Result<Redirect> {
    let Some(id) = session.pull::<u64>(PENDING) else {
        return Ok(redirect!(backups::index));
    };
    let mut destination = BackupDestination::find_or_fail(id).await?;
    let login = social::provider(Provider::GOOGLE)
        .client(credentials(&destination)?)
        .user()
        .await;

    match login {
        Ok(user) => {
            let config = with_token(&destination.decrypted()?, &user.token);
            authorize_destination(&mut destination, &config).await?;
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

pub fn redirect(destination: &BackupDestination, session: &Session) -> laravel::Result<Redirect> {
    session.put(PENDING, destination.id);

    social::provider(Provider::GOOGLE)
        .client(credentials(destination)?)
        .scopes([SCOPE])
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

/// Adds a login to settings, in the way that `rclone` keeps it.
fn with_token(config: &str, token: &Token) -> String {
    let token = json!({
        "access_token": token.access,
        "token_type": "Bearer",
        "refresh_token": token.refresh,
        "expiry": token.expires_at,
    });
    let settings: Vec<&str> = config.lines().filter(|line| !line.starts_with("token = ")).collect();

    format!("{}\ntoken = {token}\n", settings.join("\n").trim_end())
}
