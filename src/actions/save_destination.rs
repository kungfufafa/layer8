use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{crypt, lang};
use serde_json::Value;

use crate::actions::backup_plans::describe_plan;
use crate::models::{BackupDestination, BackupPlan, DestinationKind, SelfBackupPlan};
use crate::support::rclone::Storage;

/// A place for backups, with settings for `rclone` in its own format.
pub struct NewDestination {
    pub name: String,
    pub kind: DestinationKind,
    pub settings: Value,
    pub config: String,
    pub folder: String,
}

/// Adds or changes a destination, after keeping something there to see that it works. Google Drive is
/// only tried once someone has logged in there.
pub async fn save_destination(
    current: Option<BackupDestination>,
    new: NewDestination,
) -> laravel::Result<BackupDestination> {
    let is_checked = new.kind != DestinationKind::Drive;
    let config = if is_checked {
        match checked(&new.config, &new.folder).await? {
            Ok(config) => config,
            Err(failure) => invalid!(destination => failure),
        }
    } else {
        new.config
    };
    let checked_at = is_checked.then(|| laravel::now().timestamp());
    let config = crypt::encrypt_string(&config)?;

    let Some(mut destination) = current else {
        return create!(BackupDestination {
            name: new.name,
            kind: new.kind,
            settings: new.settings,
            config,
            folder: new.folder,
            checked_at,
        })
        .await;
    };

    update!(destination {
        name: new.name,
        kind: new.kind,
        settings: new.settings,
        config,
        folder: new.folder,
        checked_at,
        failure: None,
    })
    .await?;
    describe_plans(&destination).await?;

    Ok(destination)
}

/// Finishes logging in at Google Drive with the token that it gave.
pub async fn authorize_destination(destination: &mut BackupDestination, config: &str) -> laravel::Result<()> {
    match checked(config, &destination.folder).await? {
        Ok(config) => {
            update!(destination {
                config: crypt::encrypt_string(&config)?,
                checked_at: laravel::now().timestamp(),
                failure: None,
            })
            .await
        }
        Err(failure) => update!(destination { failure }).await,
    }
}

pub async fn rename_destination(destination: &mut BackupDestination, name: &str) -> laravel::Result<()> {
    update!(destination { name }).await?;

    describe_plans(destination).await
}

pub async fn delete_destination(destination: BackupDestination) -> laravel::Result<()> {
    let is_used = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(destination.id))
        .exists()
        .await?;

    if is_used {
        invalid!(destination => lang::get!("Databases are still backed up here. Move or remove those first."));
    }

    if SelfBackupPlan::current()
        .await?
        .is_some_and(|plan| plan.backup_destination_id == destination.id)
    {
        invalid!(destination => lang::get!("Layer8 itself is backed up here. Choose another storage for it first."));
    }

    destination.delete().await?;

    Ok(())
}

/// Returns the settings as `rclone` left them after trying them.
async fn checked(config: &str, folder: &str) -> laravel::Result<Result<String, String>> {
    let storage = Storage::open(config, folder)?;

    match storage.check().await {
        Ok(()) => Ok(Ok(storage.config()?)),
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
