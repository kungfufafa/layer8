use laravel::prelude::*;

use crate::http::inventory;
use crate::models::EntityType;

#[laravel::input]
#[validate(authenticated)]
pub struct DeletionInput {
    entity_type: EntityType,
    #[validate(min_items(1), max_items(500), distinct, label = "item")]
    ids: Vec<u64>,
    #[serde(default)]
    force: bool,
}

pub async fn store(Valid(input): Valid<DeletionInput>) -> laravel::Result<Redirect> {
    inventory::deleted_all(input.entity_type, &input.ids, input.force).await
}
