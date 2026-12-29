use laravel::lang;
use laravel::prelude::*;

use crate::actions::set_storage_ability;
use crate::http::inventory::toast;
use crate::models::{BackupDestination, StorageAbility, User};

/// What one person besides the admins may do at a storage, or nothing to take it from them.
#[laravel::input]
#[validate(authenticated)]
pub struct StorageAccessInput {
    #[validate(exists(User::id), label = "person")]
    user_id: u64,
    ability: Option<StorageAbility>,
}

pub async fn update(
    backup_destination: BackupDestination,
    Valid(input): Valid<StorageAccessInput>,
) -> laravel::Result<Redirect> {
    let user = User::find_or_fail(input.user_id).await?;
    set_storage_ability(&user, &backup_destination, input.ability).await?;

    toast(&lang::get!("What :name sees was changed.", name = user.name))
}
