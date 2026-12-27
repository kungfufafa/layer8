use std::collections::BTreeMap;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{cache, db, lang};

use crate::models::{
    BackupDestination, Change, ChangeAction, Clearance, Client, Conversation, Project, Role, StorageAbility,
    StoragePermission, User,
};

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
/// client and storage by being one, so whoever stops being one has none until an admin chooses.
pub async fn change_role(user: &User, role: Role) -> laravel::Result<()> {
    keeping_an_admin(user, role == Role::Admin, async |user| {
        narrowing(&user, async |mut user| {
            let is_demoted = user.role == Role::Admin && role != Role::Admin;
            let sees_all_clients = user.sees_all_clients && !is_demoted;
            update!(user { role, sees_all_clients }).await?;
            if is_demoted {
                user.clients().sync(&Vec::<u64>::new()).await?;
                user.projects().sync(&Vec::<u64>::new()).await?;
                StoragePermission::query()
                    .filter(StoragePermission::user_id.eq(user.id))
                    .delete()
                    .await?;
            }

            Ok(())
        })
        .await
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
        record_storages(&user, &given(&user).await?, &BTreeMap::new()).await?;

        user.delete().await
    })
    .await
}

/// Gives someone exactly these clients, projects, and storages. Admins see every client anyway.
pub async fn set_access(user: &User, access: &AccessInput, field: &str) -> laravel::Result<()> {
    let storages: BTreeMap<u64, StorageAbility> =
        access.storages.iter().map(|grant| (grant.id, grant.ability)).collect();

    narrowing(user, async |mut user| {
        let sees_all_clients = match access.sees_all_clients {
            Some(sees_all_clients) => sees_all_clients || user.role == Role::Admin,
            None if user.role == Role::Admin => true,
            None => invalid!(field.to_owned() => lang::get!("Choose which clients :name may see.", name = user.name)),
        };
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

/// Gives someone one storage to look through or to manage, or takes it from them, and leaves the rest of what they
/// may do as it was.
pub async fn set_storage_ability(
    user: &User,
    storage: &BackupDestination,
    ability: Option<StorageAbility>,
) -> laravel::Result<()> {
    narrowing(user, async |user| {
        if user.role == Role::Admin {
            invalid!(ability => lang::get!(":name is an admin, who opens every storage.", name = user.name));
        }
        if user.role == Role::Viewer && ability == Some(StorageAbility::Manage) {
            invalid!(ability => lang::get!("A viewer may only look at a storage."));
        }

        StoragePermission::query()
            .filter(StoragePermission::user_id.eq(user.id))
            .filter(StoragePermission::backup_destination_id.eq(storage.id))
            .delete()
            .await?;
        if let Some(ability) = ability {
            create!(StoragePermission {
                user_id: user.id,
                backup_destination_id: storage.id,
                ability,
            })
            .await?;
        }

        Ok(())
    })
    .await
}

/// Changes what someone may do with their row locked, so that a role and an access saved at the same
/// time are decided one after the other, each from what the other left. When it takes something away,
/// that moment is kept...
async fn narrowing(user: &User, change: impl AsyncFnOnce(User) -> laravel::Result<()>) -> laravel::Result<()> {
    db::transaction(async |_| {
        let locked = || {
            User::query()
                .filter(User::id.eq(user.id))
                .lock_for_update()
                .first_or_fail()
        };
        let was = locked().await?;
        let before = Clearance::of(&was).await?;
        let storages = given(&was).await?;
        change(locked().await?).await?;
        let mut user = locked().await?;
        // An admin opens every storage without being given one...
        if user.role != Role::Admin {
            record_storages(&user, &storages, &given(&user).await?).await?;
        }

        if Clearance::of(&user).await?.takes_away_from(&before) {
            update!(user {
                access_narrowed_at: laravel::now().timestamp()
            })
            .await?;
        }

        Ok(())
    })
    .await
}

/// What someone may do with each storage they were given, by its id. A viewer only ever looks.
async fn given(user: &User) -> laravel::Result<BTreeMap<u64, StorageAbility>> {
    let may = |ability| match user.role {
        Role::Viewer => StorageAbility::View,
        _ => ability,
    };

    Ok(StoragePermission::query()
        .filter(StoragePermission::user_id.eq(user.id))
        .get()
        .await?
        .into_iter()
        .map(|permission| (permission.backup_destination_id, may(permission.ability)))
        .collect())
}

/// Writes down at each storage what someone was given of it, or that they lost it, by their name.
async fn record_storages(
    user: &User,
    before: &BTreeMap<u64, StorageAbility>,
    after: &BTreeMap<u64, StorageAbility>,
) -> laravel::Result<()> {
    let changed: Vec<u64> = before
        .keys()
        .chain(after.keys())
        .copied()
        .filter(|id| before.get(id) != after.get(id))
        .collect();
    if changed.is_empty() {
        return Ok(());
    }

    let storages = BackupDestination::query()
        .filter(BackupDestination::id.is_in(changed))
        .order_by(BackupDestination::id)
        .get()
        .await?;
    for storage in &storages {
        let (person, name) = (user.name.clone(), storage.name.clone());
        let (action, summary) = match after.get(&storage.id) {
            Some(StorageAbility::View) => (
                ChangeAction::Grant,
                lang::get!(":person may look through :storage.", person = person, storage = name),
            ),
            Some(StorageAbility::Manage) => (
                ChangeAction::Grant,
                lang::get!(":person may manage :storage.", person = person, storage = name),
            ),
            None => (
                ChangeAction::Revoke,
                lang::get!(":person may no longer open :storage.", person = person, storage = name),
            ),
        };
        Change::record_about(storage, action, summary).await?;
    }

    Ok(())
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
