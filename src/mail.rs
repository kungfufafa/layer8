//! The email that Layer8 sends to the people who log in.

use laravel::lang;
use laravel::mail::{Address, Mailable};
use serde::Serialize;

use crate::models::User;

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email).with_name(&user.name)
    }
}

/// A link that an admin made for someone to choose a new password.
#[derive(Mailable, Serialize)]
#[mail(subject = Self::subject)]
pub struct PasswordResetLink {
    pub name: String,
    pub url: String,
    pub minutes: i64,
}

impl PasswordResetLink {
    fn subject(&self) -> String {
        lang::get!("Choose a new password")
    }
}
