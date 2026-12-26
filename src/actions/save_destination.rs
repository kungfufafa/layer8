use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{crypt, lang};
use serde_json::Value;

use crate::actions::backup_plans::describe_plan;
use crate::models::{Access, BackupDestination, BackupPlan, DestinationKind};
use crate::support::rclone::{Storage, Usage};

/// A place for backups, with settings for `rclone` in its own format.
pub struct NewDestination {
    pub name: String,
    pub kind: DestinationKind,
    pub access: Access,
    pub settings: Value,
    pub config: String,
    pub folder: String,
}

/// Adds or changes a destination, after keeping something there to see that it works. A place that
/// someone logs in at is only tried once they have.
pub async fn save_destination(
    current: Option<BackupDestination>,
    new: NewDestination,
) -> laravel::Result<BackupDestination> {
    let (config, usage) = if new.kind.needs_login() {
        (new.config, None)
    } else {
        match checked(&new.config, &new.folder).await? {
            Ok((config, usage)) => (config, Some(usage)),
            Err(failure) => invalid!(destination => failure),
        }
    };
    let checked_at = usage.is_some().then(|| laravel::now().timestamp());
    let usage = usage.unwrap_or_default();
    let config = crypt::encrypt_string(&config)?;

    let Some(mut destination) = current else {
        return create!(BackupDestination {
            name: new.name,
            kind: new.kind,
            access: new.access,
            settings: new.settings,
            config,
            folder: new.folder,
            checked_at,
            used_bytes: usage.used,
            free_bytes: usage.free,
            total_bytes: usage.total,
        })
        .await;
    };

    update!(destination {
        name: new.name,
        kind: new.kind,
        access: new.access,
        settings: new.settings,
        config,
        folder: new.folder,
        checked_at,
        failure: None,
        failing_since: None,
        used_bytes: usage.used,
        free_bytes: usage.free,
        total_bytes: usage.total,
    })
    .await?;
    describe_plans(&destination).await?;

    Ok(destination)
}

/// Finishes logging in with the token that the place gave, for the access that it was given for. Until
/// that works, the place keeps the login and the access that it had.
pub async fn authorize_destination(
    destination: &mut BackupDestination,
    access: Access,
    config: &str,
) -> laravel::Result<()> {
    match checked(config, &destination.folder).await? {
        Ok((config, usage)) => {
            update!(destination {
                access,
                config: crypt::encrypt_string(&config)?,
            })
            .await?;

            destination.remember_check(Ok(usage)).await
        }
        Err(failure) => update!(destination { failure }).await,
    }
}

/// Changes what doesn't need the place to be tried again.
pub async fn relabel_destination(
    destination: &mut BackupDestination,
    name: &str,
    access: Access,
) -> laravel::Result<()> {
    update!(destination { name, access }).await?;

    describe_plans(destination).await
}

/// Tries a place again, and writes down how that went.
pub async fn check_destination(destination: &mut BackupDestination) -> laravel::Result<()> {
    let storage = Storage::open(&destination.decrypted()?, &destination.folder)?;
    let checked = storage.inspect().await;
    destination.keep_config(&storage).await?;

    destination.remember_check(checked).await
}

pub async fn delete_destination(destination: BackupDestination) -> laravel::Result<()> {
    let is_used = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(destination.id))
        .exists()
        .await?;

    if is_used {
        invalid!(destination => lang::get!("Databases are still backed up here. Move or remove those first."));
    }

    destination.delete().await?;

    Ok(())
}

/// Returns the settings as `rclone` left them after trying them.
async fn checked(config: &str, folder: &str) -> laravel::Result<Result<(String, Usage), String>> {
    let storage = Storage::open(config, folder)?;

    match storage.inspect().await {
        Ok(usage) => Ok(Ok((storage.config()?, usage))),
        Err(failure) => Ok(Err(failure)),
    }
}

async fn describe_plans(destination: &BackupDestination) -> laravel::Result<()> {
    let plans = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(destination.id))
        .get()
        .await?;

    for plan in &plans {
        describe_plan(plan).await?;
    }

    Ok(())
}
