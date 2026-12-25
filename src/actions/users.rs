use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{cache, lang};

use crate::models::{Conversation, Role, User};

/// Changes what someone may do, unless nobody would be left to manage Layer8.
pub async fn change_role(user: &User, role: Role) -> laravel::Result<()> {
    keeping_an_admin(user, role == Role::Admin, async |mut user| {
        update!(user { role }).await?;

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
