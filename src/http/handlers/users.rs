pub mod password_reset;
pub mod two_factor;

use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{change_role, remove_user};
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{Role, User};

/// Someone new, who logs in with this password until they change it.
#[laravel::input]
#[validate(authenticated)]
pub struct NewUser {
    #[validate(required, max_length(255))]
    name: String,
    #[transform(lowercase)]
    #[validate(required, email, max_length(255), unique(User::email))]
    email: String,
    role: Role,
    #[validate(required, password)]
    password: Password,
}

#[laravel::input]
#[validate(authenticated)]
pub struct RoleInput {
    role: Role,
}

pub async fn index(Authenticated(me): Authenticated<User>) -> laravel::Result<Page> {
    let users = User::query().order_by(User::name).get().await?;
    let graph = Graph::load().await?;

    Ok(inertia::render(
        "Users/Index",
        props! {
            "users" => users
                .iter()
                .map(|user| json!({
                    "id": user.id,
                    "name": user.name,
                    "email": user.email,
                    "role": user.role,
                    "is_me": user.id == me.id,
                    "has_two_factor": user.has_two_factor(),
                }))
                .collect::<Vec<_>>(),
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(Valid(input): Valid<NewUser>) -> laravel::Result<Redirect> {
    let user = create!(User {
        name: &input.name,
        email: &input.email,
        password: &input.password,
        role: input.role,
    })
    .await?;

    toast(&lang::get!(":name can log in now.", name = user.name))
}

pub async fn update(user: User, Valid(input): Valid<RoleInput>) -> laravel::Result<Redirect> {
    change_role(&user, input.role).await?;

    toast(&lang::get!("What :name may do was changed.", name = user.name))
}

pub async fn destroy(user: User) -> laravel::Result<Redirect> {
    remove_user(&user).await?;

    toast(&lang::get!(":name was removed.", name = user.name))
}
