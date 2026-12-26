use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::mark_checked;
use crate::http::inventory::{toast, toast_of};
use crate::models::EntityKey;

/// What someone made sure is still recorded right: items, and links between them.
#[laravel::input]
#[validate(authenticated)]
pub struct VerificationInput {
    #[serde(default)]
    #[validate(max_items(500), label = "entities")]
    items: Vec<EntityKey>,
    #[serde(default)]
    #[validate(max_items(200), label = "relation")]
    relations: Vec<u64>,
}

pub async fn store(Valid(input): Valid<VerificationInput>) -> laravel::Result<Redirect> {
    if input.items.is_empty() && input.relations.is_empty() {
        invalid!(items => lang::get!("Choose what was checked."));
    }

    let checks = mark_checked(&input.items, &input.relations).await?;

    match checks.as_slice() {
        [check] => toast_of(check.clone()).await,
        _ => toast(&lang::get!(
            ":count items were marked as checked.",
            count = checks.len().to_string()
        )),
    }
}
