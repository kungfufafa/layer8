use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{BelongsToMany, Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{Client, Project};

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub role: Role,
    /// Admins always do. Everyone else sees only the clients and projects below when this is off.
    #[default]
    pub sees_all_clients: bool,
    /// When they last lost a role, a client, a project, or a storage. Chats from before then hold what
    /// the AI's tools told them with more access, and stay closed.
    #[serde(skip)]
    pub access_narrowed_at: Option<Timestamp>,
    /// Encrypted, and only decrypted to check a code, so that a changed APP_KEY doesn't break pages.
    #[serde(skip)]
    pub two_factor_secret: Option<String>,
    pub two_factor_confirmed_at: Option<Timestamp>,
    /// The hashes of the recovery codes that are left, as a JSON list.
    #[serde(skip)]
    pub two_factor_recovery_codes: Option<String>,
    /// The step of the last code that was used, so that no code works twice.
    #[serde(skip)]
    pub two_factor_used_step: Option<u64>,
    /// When they were walked through the first steps, or skipped that. Until then the first page is that.
    pub onboarded_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to_many]
    pub clients: BelongsToMany<Client>,
    #[belongs_to_many]
    pub projects: BelongsToMany<Project>,
}

impl User {
    pub fn has_two_factor(&self) -> bool {
        self.two_factor_confirmed_at.is_some()
    }
}

/// What someone may do. What each role may change is decided in `authorize_role`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything, also the logins that Layer8 keeps and what it changes elsewhere.
    Admin,
    /// Keeps the inventory up to date.
    Editor,
    /// Only looks.
    Viewer,
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
            // Tests that don't name a role mean someone who may do everything, as everyone could before roles.
            role: Role::Admin,
            onboarded_at: laravel::now(),
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }

    /// Someone who never logged in before.
    pub fn newcomer(self) -> Self {
        self.state(|user, _| user.onboarded_at(None::<Timestamp>))
    }

    pub fn editor(self) -> Self {
        self.state(|user, _| user.role(Role::Editor))
    }

    pub fn viewer(self) -> Self {
        self.state(|user, _| user.role(Role::Viewer))
    }

    /// Someone who only sees the clients and projects that are given to them.
    pub fn limited(self) -> Self {
        self.state(|user, _| user.sees_all_clients(false))
    }
}
