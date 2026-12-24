use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;

use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct PasswordInput {
    #[validate(required, current_password)]
    current_password: Password,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn edit() -> laravel::Result<Page> {
    let graph = Graph::load().await?;

    Ok(inertia::render(
        "Password/Edit",
        props! { "directory" => graph.directory() },
    ))
}

pub async fn update(auth: Auth<User>, Valid(input): Valid<PasswordInput>) -> laravel::Result<Redirect> {
    auth.update_password(&input.password).await?;

    toast(&lang::get!("Your password was changed."))
}
