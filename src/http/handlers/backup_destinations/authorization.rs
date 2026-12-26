use laravel::auth::social::{self, Provider, Token};
use laravel::config::social::Credentials;
use laravel::http::client;
use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::actions::authorize_destination;
use crate::http::handlers::backups;
use crate::http::inventory::notify;
use crate::models::{Access, BackupDestination, DestinationKind};
use crate::support::rclone;

pub const GOOGLE_CALLBACK: &str = "/auth/google/callback";

pub const MICROSOFT_CALLBACK: &str = "/auth/microsoft/callback";

const PENDING: &str = "authorizing_destination";

const PENDING_ACCESS: &str = "authorizing_access";

/// The drive that a Microsoft account keeps its files at.
#[derive(Deserialize)]
struct Drive {
    id: String,
    #[serde(rename = "driveType")]
    kind: String,
}

/// Sends someone to Google or Microsoft, to let Layer8 keep files there.
pub async fn create(backup_destination: BackupDestination, session: Session) -> laravel::Result<Redirect> {
    let access = backup_destination.access;

    redirect(&backup_destination, access, &session)
}

/// Where Google or Microsoft sends them back to.
pub async fn store(session: Session) -> laravel::Result<Redirect> {
    let Some(id) = session.pull::<u64>(PENDING) else {
        return Ok(redirect!(backups::index));
    };
    let mut destination = BackupDestination::find_or_fail(id).await?;
    let access = session.pull::<Access>(PENDING_ACCESS).unwrap_or(destination.access);
    let login = social::provider(provider(destination.kind))
        .client(credentials(&destination)?)
        .user()
        .await;

    match login {
        Ok(user) => match logged_in(&destination, &user.token, access).await? {
            Ok(config) => authorize_destination(&mut destination, access, &config).await?,
            Err(failure) => update!(destination { failure }).await?,
        },
        Err(social::Error::Denied) => {}
        Err(social::Error::Provider(error)) => {
            tracing::warn!(%error, kind = ?destination.kind, "a login was refused");
            let failure = match destination.kind {
                DestinationKind::Onedrive => {
                    lang::get!("Microsoft refused the login. Check the client ID and the client secret.")
                }
                _ => lang::get!("Google refused the login. Check the client ID and the client secret."),
            };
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
    let login = social::provider(provider(destination.kind)).client(credentials(destination)?);

    match destination.kind {
        DestinationKind::Onedrive => login
            .scopes(onedrive_scopes(access).split(' '))
            .with([("prompt", "select_account")])
            .redirect(),
        _ => login
            .scopes([format!("https://www.googleapis.com/auth/{}", drive_scope(access))])
            // Without these, Google only lets anyone in for an hour...
            .with([("access_type", "offline"), ("prompt", "consent")])
            .redirect(),
    }
}

/// What Layer8 may see at a Drive: only the files that it made itself, or all of them.
pub fn drive_scope(access: Access) -> &'static str {
    match access {
        Access::BackupsOnly => "drive.file",
        Access::AllFiles => "drive",
    }
}

/// What Layer8 may see at a OneDrive. Microsoft has no way to keep a program to its own folder that works
/// for every account, so even backups need the whole OneDrive of the account.
pub fn onedrive_scopes(access: Access) -> &'static str {
    match access {
        Access::BackupsOnly => "Files.ReadWrite offline_access",
        Access::AllFiles => "Files.Read Files.ReadWrite Files.Read.All Files.ReadWrite.All offline_access",
    }
}

fn provider(kind: DestinationKind) -> Provider {
    match kind {
        DestinationKind::Onedrive => Provider::MICROSOFT,
        _ => Provider::GOOGLE,
    }
}

fn credentials(destination: &BackupDestination) -> laravel::Result<Credentials> {
    let settings = rclone::sections(&destination.decrypted()?);
    let read = |key: &str| settings.values().find_map(|section| section.get(key).cloned());
    let callback = match destination.kind {
        DestinationKind::Onedrive => MICROSOFT_CALLBACK,
        _ => GOOGLE_CALLBACK,
    };

    Ok(Credentials {
        client_id: read("client_id").unwrap_or_default(),
        client_secret: read("client_secret").unwrap_or_default(),
        redirect: Some(callback.to_owned()),
    })
}

/// The settings with the login, in the way that `rclone` keeps it, for the access that it was given for.
async fn logged_in(
    destination: &BackupDestination,
    token: &Token,
    access: Access,
) -> laravel::Result<Result<String, String>> {
    let config = destination.decrypted()?;
    let login = json!({
        "access_token": token.access,
        "token_type": "Bearer",
        "refresh_token": token.refresh,
        "expiry": token.expires_at,
    })
    .to_string();

    if destination.kind != DestinationKind::Onedrive {
        return Ok(Ok(with_settings(
            &config,
            &[("scope", drive_scope(access)), ("token", &login)],
        )));
    }

    let Some(drive) = drive_of(&token.access).await else {
        return Ok(Err(lang::get!(
            "This Microsoft account has no OneDrive that Layer8 can find."
        )));
    };

    Ok(Ok(with_settings(
        &config,
        &[
            ("access_scopes", onedrive_scopes(access)),
            ("drive_id", &drive.id),
            ("drive_type", &drive.kind),
            ("token", &login),
        ],
    )))
}

async fn drive_of(token: &str) -> Option<Drive> {
    let answer = client::get("https://graph.microsoft.com/v1.0/me/drive")
        .query([("$select", "id,driveType")])
        .token(token)
        .timeout(30.seconds())
        .ensure_successful()
        .await;

    match answer {
        Ok(answer) => answer.json().ok(),
        Err(error) => {
            tracing::warn!(%error, "Microsoft didn't tell which drive an account has");
            None
        }
    }
}

/// Replaces settings of the only place in them, or adds them.
fn with_settings(config: &str, settings: &[(&str, &str)]) -> String {
    let is_replaced = |line: &&str| settings.iter().any(|(key, _)| line.starts_with(&format!("{key} = ")));
    let kept: Vec<&str> = config.lines().filter(|line| !is_replaced(line)).collect();
    let added: Vec<String> = settings.iter().map(|(key, value)| format!("{key} = {value}")).collect();

    format!("{}\n{}\n", kept.join("\n").trim_end(), added.join("\n"))
}
