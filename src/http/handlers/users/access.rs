use laravel::lang;
use laravel::prelude::*;

use crate::actions::{AccessInput, set_access};
use crate::http::inventory::toast;
use crate::models::User;

pub async fn update(user: User, Valid(input): Valid<AccessInput>) -> laravel::Result<Redirect> {
    set_access(&user, &input, "sees_all_clients").await?;

    toast(&lang::get!("What :name sees was changed.", name = user.name))
}
