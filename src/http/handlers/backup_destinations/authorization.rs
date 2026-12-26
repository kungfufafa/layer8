use laravel::auth::social::{self, Provider, Token};
use laravel::config::social::Credentials;
use laravel::http::client;
use laravel::model::update;
use laravel::prelude::*;
use laravel::{crypt, lang};
use serde::Deserialize;
use serde_json::json;

use crate::actions::{NewDestination, authorize_destination};
use crate::http::handlers::backups;
use crate::http::inventory::notify;
use crate::models::{Access, BackupDestination, DestinationKind};
use crate::support::rclone;

pub const GOOGLE_CALLBACK: &str = "/auth/google/callback";

pub const MICROSOFT_CALLBACK: &str = "/auth/microsoft/callback";

const PENDING: &str = "authorizing_destination";

/// The settings that the place gets once the login works, encrypted, because they can hold a client secret.
const PENDING_SETTINGS: &str = "authorizing_settings";

/// The drive that a Microsoft account keeps its files at.
#[derive(Deserialize)]
struct Drive {
    id: String,
    #[serde(rename = "driveType")]
    kind: String,
}

/// Sends someone to Google or Microsoft, to let Layer8 keep files there.
pub async fn create(backup_destination: BackupDestination, session: Session) -> laravel::Result<Redirect> {
    let settings = as_saved(&backup_destination, backup_destination.access)?;

    redirect(&backup_destination, &settings, &session)
}

/// Where Google or Microsoft sends them back to.
pub async fn store(session: Session) -> laravel::Result<Redirect> {
    let Some(id) = session.pull::<u64>(PENDING) else {
        return Ok(redirect!(backups::index));
    };
    let pending = session.pull::<String>(PENDING_SETTINGS);
    let Some(mut destination) = BackupDestination::find(id).await? else {
        return Ok(redirect!(backups::index));
    };
    let settings = match pending {
        Some(sealed) => serde_json::from_str(&crypt::decrypt_string(&sealed)?)?,
        None => as_saved(&destination, destination.access)?,
    };
    let login = social::provider(provider(settings.kind))
        .client(credentials(&settings))
        .user()
        .await;

    match login {
        Ok(user) => match logged_in(settings, &user.token).await? {
            Ok(settings) => authorize_destination(&mut destination, settings).await?,
            Err(failure) => update!(destination { failure }).await?,
        },
        Err(social::Error::Denied) => {}
        Err(social::Error::Provider(error)) => {
            tracing::warn!(%error, kind = ?settings.kind, "a login was refused");
            let failure = match settings.kind {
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

/// Sends someone to log in with the settings that the place should have from then on.
pub fn redirect(
    destination: &BackupDestination,
    settings: &NewDestination,
    session: &Session,
) -> laravel::Result<Redirect> {
    session.put(PENDING, destination.id);
    session.put(
        PENDING_SETTINGS,
        crypt::encrypt_string(&serde_json::to_string(settings)?)?,
    );
    let access = settings.access;
    let login = social::provider(provider(settings.kind)).client(credentials(settings));

    match settings.kind {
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

/// The settings that a place has now, with another access.
pub fn as_saved(destination: &BackupDestination, access: Access) -> laravel::Result<NewDestination> {
    Ok(NewDestination {
        name: destination.name.clone(),
        kind: destination.kind,
        access,
        settings: destination.settings.clone(),
        config: destination.decrypted()?,
        folder: destination.folder.clone(),
    })
}

fn credentials(settings: &NewDestination) -> Credentials {
    let sections = rclone::sections(&settings.config);
    let read = |key: &str| sections.values().find_map(|section| section.get(key).cloned());
    let callback = match settings.kind {
        DestinationKind::Onedrive => MICROSOFT_CALLBACK,
        _ => GOOGLE_CALLBACK,
    };

    Credentials {
        client_id: read("client_id").unwrap_or_default(),
        client_secret: read("client_secret").unwrap_or_default(),
        redirect: Some(callback.to_owned()),
    }
}

/// The settings with the login, in the way that `rclone` keeps it, for the access that it was given for.
async fn logged_in(mut settings: NewDestination, token: &Token) -> laravel::Result<Result<NewDestination, String>> {
    let access = settings.access;
    let login = json!({
        "access_token": token.access,
        "token_type": "Bearer",
        "refresh_token": token.refresh,
        "expiry": token.expires_at,
    })
    .to_string();

    if settings.kind != DestinationKind::Onedrive {
        settings.config = with_settings(&settings.config, &[("scope", drive_scope(access)), ("token", &login)]);

        return Ok(Ok(settings));
    }

    let Some(drive) = drive_of(&token.access).await else {
        return Ok(Err(lang::get!(
            "This Microsoft account has no OneDrive that Layer8 can find."
        )));
    };

    settings.config = with_settings(
        &settings.config,
        &[
            ("access_scopes", onedrive_scopes(access)),
            ("drive_id", &drive.id),
            ("drive_type", &drive.kind),
            ("token", &login),
        ],
    );

    Ok(Ok(settings))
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
