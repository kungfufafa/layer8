pub mod access;
pub mod calendar_feed;
pub mod password_reset;
pub mod two_factor;

use std::collections::BTreeMap;

use laravel::db;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::{AccessInput, change_role, remove_user, set_access};
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{BackupDestination, Clearance, Role, User};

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
    access: AccessInput,
}

#[laravel::input]
#[validate(authenticated)]
pub struct RoleInput {
    role: Role,
}

pub async fn index(Authenticated(me): Authenticated<User>) -> laravel::Result<Page> {
    let users = User::query().order_by(User::name).get().await?;
    let graph = Graph::visible().await?;
    let clients: BTreeMap<u64, Vec<u64>> = grants("client_user", "client_id").await?;
    let projects: BTreeMap<u64, Vec<u64>> = grants("project_user", "project_id").await?;
    let mut people = Vec::new();
    for user in &users {
        let access = Clearance::of(user).await?;
        people.push(json!({
            "id": user.id,
            "name": user.name,
            "email": user.email,
            "role": user.role,
            "is_me": user.id == me.id,
            "has_two_factor": user.has_two_factor(),
            "sees_all_clients": user.sees_all_clients,
            "client_ids": clients.get(&user.id).cloned().unwrap_or_default(),
            "project_ids": projects.get(&user.id).cloned().unwrap_or_default(),
            "storages": access
                .storages
                .iter()
                .map(|(id, ability)| json!({ "id": id, "ability": ability }))
                .collect::<Vec<_>>(),
        }));
    }
    let storages = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;

    Ok(inertia::render(
        "Users/Index",
        props! {
            "users" => people,
            "clients" => graph
                .clients
                .iter()
                .map(|client| json!({
                    "id": client.id,
                    "name": client.name,
                    "projects": graph
                        .projects
                        .iter()
                        .filter(|project| project.client_id == client.id)
                        .map(|project| json!({ "id": project.id, "name": project.name }))
                        .collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>(),
            "storages" => storages
                .iter()
                .map(|storage| json!({ "id": storage.id, "name": storage.name }))
                .collect::<Vec<_>>(),
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(Valid(input): Valid<NewUser>) -> laravel::Result<Redirect> {
    let user = db::transaction(async |_| {
        let user = create!(User {
            name: &input.name,
            email: &input.email,
            password: &input.password,
            role: input.role,
        })
        .await?;
        set_access(&user, &input.access, "access.sees_all_clients").await?;

        Ok(user)
    })
    .await?;

    toast(&lang::get!(":name can log in now.", name = user.name))
}

pub async fn update(user: User, Valid(input): Valid<RoleInput>) -> laravel::Result<Redirect> {
    change_role(&user, input.role).await?;

    toast(&lang::get!("What :name may do was changed.", name = user.name))
}

async fn grants(table: &str, column: &str) -> laravel::Result<BTreeMap<u64, Vec<u64>>> {
    let rows: Vec<(u64, u64)> = db::table(table).select(["user_id", column]).get().await?;
    let mut grants: BTreeMap<u64, Vec<u64>> = BTreeMap::new();

    for (user_id, id) in rows {
        grants.entry(user_id).or_default().push(id);
    }

    Ok(grants)
}

pub async fn destroy(user: User) -> laravel::Result<Redirect> {
    remove_user(&user).await?;

    toast(&lang::get!(":name was removed.", name = user.name))
}
