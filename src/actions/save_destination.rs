use laravel::cache::{self, Lock};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{crypt, lang};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::backup_plans::describe_plan;
use crate::models::{Access, BackupDestination, BackupPlan, DestinationKind, SelfBackupPlan};
use crate::support::rclone::{Storage, Usage, Visit};

/// A place for backups, with settings for `rclone` in its own format.
#[derive(Serialize, Deserialize)]
pub struct NewDestination {
    pub name: String,
    pub kind: DestinationKind,
    pub access: Access,
    pub settings: Value,
    pub config: String,
    pub folder: String,
}

/// How a check of a place ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    /// What it found is written down.
    Recorded,
    /// Another check of the place was running, and that one tells.
    Busy,
    /// The place was changed or removed while it was checked, so what was found is about nothing that's there.
    Superseded,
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
    let now = laravel::now().timestamp();
    let checked_at = usage.is_some().then_some(now);
    let usage_read_at = usage.flatten().is_some().then_some(now);
    let usage = usage.flatten().unwrap_or_default();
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
            usage_read_at,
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
        usage_read_at,
    })
    .await?;
    describe_plans(&destination).await?;

    Ok(destination)
}

/// Finishes logging in with the settings that the login completed. Until they work, the place keeps the
/// settings, the login, and the access that it had.
pub async fn authorize_destination(destination: &mut BackupDestination, new: NewDestination) -> laravel::Result<()> {
    let (config, usage) = match checked(&new.config, &new.folder).await? {
        Ok(checked) => checked,
        Err(failure) => return update!(destination { failure }).await,
    };

    update!(destination {
        kind: new.kind,
        access: new.access,
        settings: new.settings,
        config: crypt::encrypt_string(&config)?,
        folder: new.folder,
    })
    .await?;
    destination.remember_check(Ok(usage), &config).await?;

    describe_plans(destination).await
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

/// Held by the one check of a place that runs, so that two checks don't trip over each other's file.
pub fn check_lock(destination: &BackupDestination) -> laravel::Result<Lock> {
    cache::lock(&format!("check-storage:{}", destination.id), 2.minutes())
}

/// Tries a place again, and writes down how that went, unless another check of it is running.
pub async fn check_destination(destination: &mut BackupDestination) -> laravel::Result<Checked> {
    let checked = check_lock(destination)?.get(|| check_once(destination)).await?;

    Ok(checked.unwrap_or(Checked::Busy))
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

/// A check whose settings were replaced while it ran, such as by a new login, is forgotten, and the settings
/// that replaced them are checked instead.
async fn check_once(destination: &mut BackupDestination) -> laravel::Result<Checked> {
    for _ in 0..2 {
        let storage = Storage::open(&destination.decrypted()?, &destination.folder)?;
        let checked = storage.inspect(Visit::Again).await;

        if destination.remember_check(checked, &storage.config()?).await? {
            return Ok(Checked::Recorded);
        }

        match BackupDestination::find(destination.id).await? {
            Some(current) => *destination = current,
            None => break,
        }
    }

    Ok(Checked::Superseded)
}

/// Returns the settings as `rclone` left them after trying them for the first time.
async fn checked(config: &str, folder: &str) -> laravel::Result<Result<(String, Option<Usage>), String>> {
    let storage = Storage::open(config, folder)?;

    match storage.inspect(Visit::First).await {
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
