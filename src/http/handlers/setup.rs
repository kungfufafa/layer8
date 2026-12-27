use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::actions::create_first_user;
use crate::http::handlers::home;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct FirstAccount {
    #[validate(required, max_length(255))]
    name: String,
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required, password)]
    password: Password,
    #[validate(required, same(password), label = "password confirmation")]
    password_confirmation: Password,
}

pub async fn create() -> laravel::Result<Page> {
    if User::query().exists().await? {
        laravel::abort!(404);
    }

    Ok(inertia::render("Setup", props! {}))
}

pub async fn store(auth: Auth<User>, Valid(input): Valid<FirstAccount>) -> laravel::Result<Redirect> {
    let user = create_first_user(&input.name, &input.email, &input.password).await?;

    auth.login(&user).await?;

    Ok(redirect!(home::index))
}
