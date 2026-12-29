mod access;
mod handle_inertia_requests;
mod requests;
mod roles;
mod secret_urls;
mod setup;
mod tokens;

use std::collections::HashMap;

use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{context, lang};
use serde_json::Value;

use crate::models::User;
use crate::support::secrets;

pub use access::{authorize_access, authorize_storage, check_input, ensure_changeable};
pub use handle_inertia_requests::HandleInertiaRequests;
pub use requests::{answers_by_class, count_requests};
pub use roles::authorize_role;
pub use secret_urls::{hide_secret_query, show_held_query};
pub use setup::require_setup;
pub use tokens::{ApiTokens, read_with_token};

/// Lets the change history tell who made a change.
#[middleware]
pub async fn remember_author(request: Request, next: Next) -> laravel::Result<Response> {
    if let Some(user) = request.user::<User>().await? {
        context::add_hidden("author", user.name.clone());
    }

    Ok(next.run(request).await)
}

/// Keeps passwords, tokens, and keys out of the inventory, whichever field they're typed in.
#[middleware]
pub async fn reject_secrets(mut request: Request, next: Next) -> laravel::Result<Response> {
    request.load_input().await?;

    let input: HashMap<String, Value> = request.parse()?;
    refuse_secrets(&Value::Object(input.into_iter().collect()))?;

    Ok(next.run(request).await)
}

/// Refuses input with a password, token, or key in any of its fields.
pub fn refuse_secrets(input: &Value) -> laravel::Result<()> {
    if let Some(field) = secrets::find(input) {
        invalid!(field.to_string() => lang::get!("This looks like a secret. Only write its name or where it's kept."));
    }

    Ok(())
}
