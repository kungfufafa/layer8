use std::collections::BTreeMap;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{cache, db, lang};

use crate::models::{BackupDestination, Client, Conversation, Project, Role, StorageAbility, StoragePermission, User};

/// Which clients and storages someone besides the admins may use.
#[laravel::input]
#[validate(authenticated)]
pub struct AccessInput {
    /// Left out when the admin didn't choose yet.
    pub sees_all_clients: Option<bool>,
    #[serde(default)]
    #[validate(bail, max_items(500), each(exists(Client::id)), label = "client")]
    pub client_ids: Vec<u64>,
    #[serde(default)]
    #[validate(bail, max_items(500), each(exists(Project::id)), label = "project")]
    pub project_ids: Vec<u64>,
    #[serde(default)]
    #[validate(max_items(100))]
    pub storages: Vec<StorageGrant>,
}

#[laravel::input]
pub struct StorageGrant {
    #[validate(exists(BackupDestination::id), label = "storage")]
    pub id: u64,
    pub ability: StorageAbility,
}

/// Changes what someone may do, unless nobody would be left to manage Layer8. An admin sees every
/// client by being one, so whoever stops being one sees none until an admin chooses.
pub async fn change_role(user: &User, role: Role) -> laravel::Result<()> {
    keeping_an_admin(user, role == Role::Admin, async |mut user| {
        let is_demoted = user.role == Role::Admin && role != Role::Admin;
        let sees_all_clients = user.sees_all_clients && !is_demoted;
        update!(user { role, sees_all_clients }).await?;
        if is_demoted {
            user.clients().sync(&Vec::<u64>::new()).await?;
            user.projects().sync(&Vec::<u64>::new()).await?;
        }

        Ok(())
    })
    .await
}

/// Removes someone with their chats, unless nobody would be left to manage Layer8. They're logged
/// out on their next request, because their sessions find nobody anymore.
pub async fn remove_user(user: &User) -> laravel::Result<()> {
    keeping_an_admin(user, false, async |user| {
        let conversations = Conversation::query().filter(Conversation::is_of(&user)).get().await?;

        for conversation in conversations {
            conversation.delete_with_messages().await?;
        }

        user.delete().await
    })
    .await
}

/// Gives someone exactly these clients, projects, and storages. Admins see every client anyway.
pub async fn set_access(user: &User, access: &AccessInput, field: &str) -> laravel::Result<()> {
    let sees_all_clients = match access.sees_all_clients {
        Some(sees_all_clients) => sees_all_clients || user.role == Role::Admin,
        None if user.role == Role::Admin => true,
        None => invalid!(field.to_owned() => lang::get!("Choose which clients :name may see.", name = user.name)),
    };
    let storages: BTreeMap<u64, StorageAbility> =
        access.storages.iter().map(|grant| (grant.id, grant.ability)).collect();
    if user.role == Role::Viewer
        && let Some(index) = access
            .storages
            .iter()
            .position(|grant| grant.ability == StorageAbility::Manage)
    {
        let prefix = field.strip_suffix("sees_all_clients").unwrap_or_default();
        invalid!(format!("{prefix}storages.{index}.ability") => lang::get!("A viewer may only look at a storage."));
    }
    let (clients, projects) = match sees_all_clients {
        true => (Vec::new(), Vec::new()),
        false => (access.client_ids.clone(), access.project_ids.clone()),
    };

    db::transaction(async |_| {
        // Two admins who save at once leave one of their choices, never a mix of both...
        let mut user = User::query()
            .filter(User::id.eq(user.id))
            .lock_for_update()
            .first_or_fail()
            .await?;
        update!(user { sees_all_clients }).await?;
        user.clients().sync(&clients).await?;
        user.projects().sync(&projects).await?;

        StoragePermission::query()
            .filter(StoragePermission::user_id.eq(user.id))
            .delete()
            .await?;
        for (&backup_destination_id, &ability) in &storages {
            create!(StoragePermission {
                user_id: user.id,
                backup_destination_id,
                ability,
            })
            .await?;
        }

        Ok(())
    })
    .await
}

async fn keeping_an_admin(
    user: &User,
    stays_admin: bool,
    change: impl AsyncFnOnce(User) -> laravel::Result<()>,
) -> laravel::Result<()> {
    // Two admins who demote each other at the same time must not both see the other one stay...
    cache::lock("admins", 10.seconds())?
        .block(5.seconds())
        .get(async || {
            let user = User::find_or_fail(user.id).await?;
            let admins = User::query().filter(User::role.eq(Role::Admin)).count().await?;

            if user.role == Role::Admin && !stays_admin && admins <= 1 {
                invalid!(role => lang::get!("Layer8 needs at least one admin."));
            }

            change(user).await
        })
        .await
}
