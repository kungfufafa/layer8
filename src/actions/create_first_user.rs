use laravel::db;
use laravel::hash::Password;
use laravel::model::create;

use crate::models::User;

/// Creates the first account, and refuses if anyone already exists.
pub async fn create_first_user(name: &str, email: &str, password: &Password) -> laravel::Result<User> {
    db::transaction(async |_| {
        // Two setup forms submitted together must not both see an empty users table...
        db::query!("LOCK TABLE users IN EXCLUSIVE MODE").statement().await?;

        if User::query().exists().await? {
            return Err(laravel::abort(404));
        }

        create!(User { name, email, password }).await
    })
    .await
}
