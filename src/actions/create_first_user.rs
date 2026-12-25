use laravel::cache;
use laravel::hash::Password;
use laravel::model::create;
use laravel::prelude::*;

use crate::models::{Role, User};

/// Creates the first account, and refuses if anyone already exists.
pub async fn create_first_user(name: &str, email: &str, password: &Password) -> laravel::Result<User> {
    // Two setup forms submitted together must not both see an empty users table...
    cache::lock("setup", 10.seconds())?
        .block(5.seconds())
        .get(async || {
            if User::query().exists().await? {
                return Err(laravel::abort(404));
            }

            create!(User {
                name,
                email,
                password,
                role: Role::Admin,
            })
            .await
        })
        .await
}
